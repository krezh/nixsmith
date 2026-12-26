use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::digest::{SHA256, digest};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use ed25519_dalek::{Signer, SigningKey};
use nixsmith_login::{LoginProvider, LoginSettings};
use reqwest::Url;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use super::PUBLIC_URL;

const CLIENT: &str = "nixsmith";
const SECRET: &str = "client-secret";
pub const GROUP: &str = "ci";

/// An OIDC provider that checks what a real one checks.
#[derive(Clone)]
pub struct FakeProvider {
    pub url: String,
    inner: Arc<Mutex<Inner>>,
}

struct Inner {
    key: SigningKey,
    /// What was asked for with each code that was not used yet.
    codes: HashMap<String, Login>,
    user_info: Value,
}

struct Login {
    nonce: String,
    challenge: String,
    claims: Value,
}

impl FakeProvider {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let provider = Self {
            url: format!("http://{}", listener.local_addr().unwrap()),
            inner: Arc::new(Mutex::new(Inner {
                key: SigningKey::from_bytes(&[1; 32]),
                codes: HashMap::new(),
                user_info: json!({"sub": "alex-id"}),
            })),
        };
        let router = Router::new()
            .route("/.well-known/openid-configuration", get(metadata))
            .route("/keys", get(keys))
            .route("/token", post(token))
            .route("/userinfo", get(user_info))
            .with_state(provider.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        provider
    }

    pub fn login_provider(&self) -> LoginProvider {
        LoginProvider::new(LoginSettings {
            issuer: self.url.clone(),
            client_id: CLIENT.into(),
            client_secret: SECRET.into(),
            callback: format!("{PUBLIC_URL}/auth/callback"),
            group: Some(GROUP.into()),
            groups_claim: "groups".into(),
            scopes: None,
        })
        .unwrap()
    }

    /// What someone does on the provider's page. Returns the query of the way back.
    pub fn log_in(&self, page: &str, claims: Value) -> String {
        let page = Url::parse(page).unwrap();
        let asked: HashMap<_, _> = page.query_pairs().into_owned().collect();
        assert_eq!(asked["client_id"], CLIENT);
        assert_eq!(asked["redirect_uri"], format!("{PUBLIC_URL}/auth/callback"));
        assert_eq!(asked["code_challenge_method"], "S256");
        assert_eq!(asked["scope"], "openid profile groups");
        let mut inner = self.inner.lock().unwrap();
        let code = format!("code-{}", asked["state"]);
        let login = Login {
            nonce: asked["nonce"].clone(),
            challenge: asked["code_challenge"].clone(),
            claims,
        };
        inner.codes.insert(code.clone(), login);
        format!("code={code}&state={}", asked["state"])
    }

    /// As providers do from time to time.
    pub fn change_key(&self) {
        self.inner.lock().unwrap().key = SigningKey::from_bytes(&[2; 32]);
    }

    pub fn set_user_info(&self, claims: Value) {
        self.inner.lock().unwrap().user_info = claims;
    }
}

async fn metadata(State(provider): State<FakeProvider>) -> Json<Value> {
    let url = &provider.url;
    Json(json!({
        "issuer": url,
        "authorization_endpoint": format!("{url}/authorize"),
        "token_endpoint": format!("{url}/token"),
        "userinfo_endpoint": format!("{url}/userinfo"),
        "jwks_uri": format!("{url}/keys"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["EdDSA"],
        "scopes_supported": ["openid", "profile", "groups"],
    }))
}

async fn keys(State(provider): State<FakeProvider>) -> Json<Value> {
    let inner = provider.inner.lock().unwrap();
    let key = BASE64_URL_SAFE_NO_PAD.encode(inner.key.verifying_key().to_bytes());
    Json(json!({"keys": [{"kty": "OKP", "crv": "Ed25519", "use": "sig", "x": key}]}))
}

async fn token(
    State(provider): State<FakeProvider>,
    headers: HeaderMap,
    body: String,
) -> (StatusCode, Json<Value>) {
    let client = BASE64_STANDARD.encode(format!("{CLIENT}:{SECRET}"));
    assert_eq!(headers["authorization"], format!("Basic {client}"));
    let form = Url::parse(&format!("http://form/?{body}")).unwrap();
    let form: HashMap<_, _> = form.query_pairs().into_owned().collect();
    let mut inner = provider.inner.lock().unwrap();
    let login = inner.codes.remove(&form["code"]);
    let hash = digest(&SHA256, form["code_verifier"].as_bytes());
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(hash);
    let Some(login) = login.filter(|login| login.challenge == challenge) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_grant"})),
        );
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let mut claims = json!({
        "iss": provider.url,
        "aud": CLIENT,
        "sub": "alex-id",
        "nonce": login.nonce,
        "iat": now.as_secs(),
        "exp": now.as_secs() + 60,
    });
    let own = claims.as_object_mut().unwrap();
    own.extend(login.claims.as_object().unwrap().clone());
    let encode = |part: Value| BASE64_URL_SAFE_NO_PAD.encode(part.to_string());
    let signed = format!("{}.{}", encode(json!({"alg": "EdDSA"})), encode(claims));
    let signature = inner.key.sign(signed.as_bytes()).to_bytes();
    let signature = BASE64_URL_SAFE_NO_PAD.encode(signature);
    let answer = json!({
        "access_token": "access",
        "token_type": "Bearer",
        "id_token": format!("{signed}.{signature}"),
    });
    (StatusCode::OK, Json(answer))
}

async fn user_info(State(provider): State<FakeProvider>, headers: HeaderMap) -> Json<Value> {
    assert_eq!(headers["authorization"], "Bearer access");
    Json(provider.inner.lock().unwrap().user_info.clone())
}
