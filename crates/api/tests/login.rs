mod support;

use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use nixsmith_core::views::{Me, ProgramSession};
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, redirect};
use serde_json::{Value, json};
use sqlx::{PgPool, query, query_scalar};
use support::oidc::{FakeProvider, GROUP};
use support::{PUBLIC_URL, Server};

/// A browser that shows where it is sent, and keeps its cookies.
struct Browser {
    server: Server,
    provider: FakeProvider,
    http: Client,
    cookies: Vec<(String, String)>,
}

impl Browser {
    async fn new(pool: PgPool) -> Self {
        let provider = FakeProvider::start().await;
        let server = Server::with_login(pool, Some(provider.login_provider())).await;
        let http = Client::builder().redirect(redirect::Policy::none());
        Self {
            server,
            provider,
            http: http.build().unwrap(),
            cookies: vec![],
        }
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let root = self.server.url.strip_suffix("/cache").unwrap();
        let cookies = self.cookies.iter();
        let cookies: Vec<_> = cookies.map(|(k, v)| format!("{k}={v}")).collect();
        self.http
            .request(method, format!("{root}/{path}"))
            .header("cookie", cookies.join("; "))
    }

    async fn send(&mut self, request: RequestBuilder) -> Response {
        let response = request.send().await.unwrap();
        for cookie in response.headers().get_all("set-cookie") {
            let cookie = cookie.to_str().unwrap();
            for part in ["HttpOnly", "SameSite=Lax", "Secure"] {
                assert!(cookie.contains(part), "{cookie}");
            }
            let (name, value) = cookie.split(';').next().unwrap().split_once('=').unwrap();
            self.cookies.retain(|(known, _)| known != name);
            if !cookie.contains("Max-Age=0") {
                self.cookies.push((name.into(), value.into()));
            }
        }
        response
    }

    /// Opens a page, and returns where it sends the browser.
    async fn open(&mut self, path: &str) -> String {
        let request = self.request(Method::GET, path);
        let response = self.send(request).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()["cache-control"], "no-store");
        response.headers()["location"].to_str().unwrap().into()
    }

    async fn log_in(&mut self, start: &str, claims: Value) -> String {
        let page = self.open(start).await;
        let query = self.provider.log_in(&page, claims);
        self.open(&format!("auth/callback?{query}")).await
    }

    async fn me(&mut self) -> (Option<String>, bool) {
        let response = self.request(Method::GET, "api/v1/me").send().await.unwrap();
        let me: Me = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
        (me.name, me.may_act)
    }
}

fn alex(groups: &[&str]) -> Value {
    json!({"preferred_username": "alex", "name": "Alex Smith", "groups": groups})
}

fn problem(name: &str) -> String {
    format!("{PUBLIC_URL}/login?problem={name}")
}

#[sqlx::test(migrations = false)]
async fn the_group_may_act_and_others_may_look(pool: PgPool) {
    let mut browser = Browser::new(pool).await;
    assert_eq!(browser.me().await, (None, false));
    let page = browser
        .log_in("auth/login?to=/builds/5", alex(&["other", GROUP]))
        .await;
    assert_eq!(page, format!("{PUBLIC_URL}/builds/5"));
    assert_eq!(browser.me().await, (Some("alex".into()), true));

    // The groups are read again at each login.
    let page = browser.log_in("auth/login", alex(&["other"])).await;
    assert_eq!(page, format!("{PUBLIC_URL}/"));
    assert_eq!(browser.me().await, (Some("alex".into()), false));
    let lifetime = "SELECT count(*) FROM sessions
        WHERE expires_at BETWEEN now() + interval '11 hours' AND now() + interval '12 hours'";
    let sessions: i64 = query_scalar(lifetime)
        .fetch_one(&browser.server.pool)
        .await
        .unwrap();
    assert_eq!(sessions, 2);
}

#[sqlx::test(migrations = false)]
async fn what_the_token_lacks_is_asked_for(pool: PgPool) {
    let mut browser = Browser::new(pool).await;
    // The keys are not remembered either.
    browser.log_in("auth/login", json!({})).await;
    assert_eq!(browser.me().await, (Some("alex-id".into()), false));
    browser.provider.change_key();
    let more = json!({"sub": "alex-id", "name": "Alex Smith", "groups": GROUP});
    browser.provider.set_user_info(more);
    browser.log_in("auth/login", json!({})).await;
    assert_eq!(browser.me().await, (Some("Alex Smith".into()), true));

    let someone_else = json!({"sub": "robin-id", "name": "Robin", "groups": GROUP});
    browser.provider.set_user_info(someone_else);
    let page = browser.log_in("auth/login", json!({})).await;
    assert_eq!(page, problem("unavailable"));
}

#[sqlx::test(migrations = false)]
async fn only_the_browser_that_started_a_login_can_finish_it(pool: PgPool) {
    let mut browser = Browser::new(pool).await;
    let page = browser.open("auth/login").await;
    let query = browser.provider.log_in(&page, alex(&[GROUP]));
    let callback = format!("auth/callback?{query}");
    let own = std::mem::take(&mut browser.cookies);
    assert_eq!(browser.open(&callback).await, problem("expired"));

    // A login that was started later replaces this one.
    browser.open("auth/login").await;
    assert_eq!(browser.open(&callback).await, problem("expired"));

    browser.cookies = own.clone();
    assert_eq!(browser.open(&callback).await, format!("{PUBLIC_URL}/"));
    assert_eq!(browser.cookies.len(), 1);
    // The provider takes each code once.
    browser.cookies = own;
    assert_eq!(browser.open(&callback).await, problem("refused"));
    assert!(browser.cookies.is_empty());
}

#[sqlx::test(migrations = false)]
async fn answers_for_others_are_not_accepted(pool: PgPool) {
    let mut browser = Browser::new(pool).await;
    for wrong in [
        json!({"aud": "another-client"}),
        json!({"iss": "https://evil.example"}),
        json!({"nonce": "of another login"}),
        json!({"exp": 1}),
    ] {
        let page = browser.log_in("auth/login", wrong.clone()).await;
        assert_eq!(page, problem("unavailable"), "{wrong}");
    }
    let page = browser.open("auth/login").await;
    let query = browser.provider.log_in(&page, json!({}));
    let state = query.split_once("&state=").unwrap().1;
    let refused = format!("auth/callback?error=access_denied&state={state}");
    assert_eq!(browser.open(&refused).await, problem("refused"));
    assert_eq!(browser.me().await, (None, false));
}

#[sqlx::test(migrations = false)]
async fn logging_out_ends_the_session(pool: PgPool) {
    let mut browser = Browser::new(pool).await;
    browser.log_in("auth/login", alex(&[GROUP])).await;
    let before = browser.cookies.clone();
    let other_page = browser.request(Method::POST, "auth/logout");
    let response = browser.send(other_page).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(browser.me().await.1);

    let own_page = browser.request(Method::POST, "auth/logout");
    let response = browser.send(own_page.header("origin", PUBLIC_URL)).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert!(browser.cookies.is_empty());
    // Also for whoever kept a copy of the cookie.
    browser.cookies = before;
    assert_eq!(browser.me().await, (None, false));
}

#[sqlx::test(migrations = false)]
async fn a_program_logs_in_through_the_browser(pool: PgPool) {
    let mut browser = Browser::new(pool).await;
    let secret = "only the program knows this";
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(digest(&SHA256, secret.as_bytes()));
    let start = format!("auth/cli?port=4321&state=my-state&challenge={challenge}");
    let code_of = |page: String| {
        let code = page.strip_prefix("http://127.0.0.1:4321/?state=my-state&code=");
        code.unwrap().to_owned()
    };
    let swap = async |browser: &Browser, code: &str, secret: &str| {
        let request = browser
            .request(Method::POST, "auth/cli")
            .header("content-type", "application/json")
            .body(json!({"code": code, "secret": secret}).to_string());
        let response = request.send().await.unwrap();
        let status = response.status();
        let body = response.bytes().await.unwrap();
        (status, serde_json::from_slice::<ProgramSession>(&body).ok())
    };

    let code = code_of(browser.log_in(&start, alex(&[GROUP])).await);
    // The browser itself is not logged in by this.
    assert!(browser.cookies.is_empty());
    let (status, session) = swap(&browser, &code, secret).await;
    let session = session.unwrap();
    assert_eq!((status, session.expires_in), (StatusCode::OK, 12 * 60 * 60));
    let me = browser.request(Method::GET, "api/v1/me");
    let me = me.bearer_auth(&session.token).send().await.unwrap();
    let me: Me = serde_json::from_slice(&me.bytes().await.unwrap()).unwrap();
    assert_eq!((me.name.as_deref(), me.may_act), (Some("alex"), true));
    let again = swap(&browser, &code, secret).await.0;
    assert_eq!(again, StatusCode::UNAUTHORIZED);

    // Whoever sees the code cannot use it, and then nobody can.
    let code = code_of(browser.log_in(&start, alex(&[GROUP])).await);
    for secret in ["a guess", secret] {
        let status = swap(&browser, &code, secret).await.0;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let code = code_of(browser.log_in(&start, alex(&[GROUP])).await);
    query("UPDATE login_codes SET expires_at = now()")
        .execute(&browser.server.pool)
        .await
        .unwrap();
    let late = swap(&browser, &code, secret).await.0;
    assert_eq!(late, StatusCode::UNAUTHORIZED);

    // The program hears about problems too.
    let page = browser.log_in(&start, json!({"exp": 1})).await;
    let expected = "http://127.0.0.1:4321/?state=my-state&error=unavailable";
    assert_eq!(page, expected);
    for bad in [
        "auth/cli?port=4321&state=a%26code=b&challenge=".to_owned() + &challenge,
        "auth/cli?port=4321&state=a&challenge=short".into(),
    ] {
        let response = browser.request(Method::GET, &bad).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}

#[sqlx::test(migrations = false)]
async fn without_a_provider_the_login_page_says_so(pool: PgPool) {
    let mut browser = Browser::new(pool.clone()).await;
    browser.server = Server::start(pool).await;
    assert_eq!(browser.open("auth/login").await, problem("not-set-up"));
}
