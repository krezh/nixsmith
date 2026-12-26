use axum::http::header::COOKIE;
use serde_json::{Value, json};

use super::*;

const HTTPS: &str = "https://nixsmith.example";

fn pending() -> Pending {
    let login = json!({"state": "my-state", "nonce": "nonce", "verifier": "verifier"});
    Pending {
        login: serde_json::from_value(login).unwrap(),
        next: Next::page(HTTPS, Some("/builds/5")),
    }
}

/// The state of the login that the server finds in a cookie.
fn read(name: &str, value: &str, key: &CookieKey) -> Option<String> {
    let cookie = format!("{name}={value}").parse().unwrap();
    let headers = HeaderMap::from_iter([(COOKIE, cookie)]);
    Some(Pending::read(&headers, key, HTTPS)?.login.state)
}

#[test]
fn only_a_cookie_of_this_server_counts() {
    let key = CookieKey::new("our secret");
    let (_, cookie) = pending().cookie(&key, HTTPS).unwrap();
    assert!(cookie.contains("; Path=/; ") && cookie.ends_with("; Secure"));
    assert!(!cookie.contains("Domain"));
    let (name, value) = cookie.split(';').next().unwrap().split_once('=').unwrap();
    assert_eq!(name, "__Host-nixsmith_login");
    assert_eq!(read(name, value, &key).as_deref(), Some("my-state"));
    // Any site on the same domain can set one with this name.
    assert_eq!(read("nixsmith_login", value, &key), None);
    assert_eq!(read(name, value, &CookieKey::new("another")), None);

    let mut changed: Value = serde_json::from_slice(&key.open(value).unwrap()).unwrap();
    changed["pending"]["next"]["Browser"]["page"] = "https://evil.example/".into();
    let changed = changed.to_string();
    let (_, signature) = value.split_once('.').unwrap();
    let forged = CookieKey::new("another").seal(changed.as_bytes());
    let (contents, _) = forged.split_once('.').unwrap();
    for bad in [&forged, contents, &format!("{contents}.{signature}"), ""] {
        assert_eq!(read(name, bad, &key), None, "{bad}");
    }
    // It is the signature that makes the difference.
    assert!(read(name, &key.seal(changed.as_bytes()), &key).is_some());
}

#[test]
fn an_old_cookie_does_not_count() {
    let key = CookieKey::new("our secret");
    let sealed = |ends| {
        let pending = pending();
        key.seal(&serde_json::to_vec(&Kept { pending, ends }).unwrap())
    };
    let second = Duration::from_secs(1);
    let name = cookie_name(HTTPS);
    assert!(read(name, &sealed(since_epoch() + 60 * second), &key).is_some());
    assert!(read(name, &sealed(since_epoch() - second), &key).is_none());
}

fn page(page: &str) -> String {
    match Next::page("https://nixsmith.example", Some(page)) {
        Next::Browser { page } => page,
        Next::Program { .. } => unreachable!(),
    }
}

#[test]
fn a_login_only_goes_on_to_our_own_pages() {
    assert_eq!(
        page("/builds/5?tab=logs"),
        "https://nixsmith.example/builds/5?tab=logs"
    );
    for other in [
        "https://evil.example/",
        "//evil.example/",
        "/\\evil.example/",
        "/\t/evil.example/",
        "javascript:alert(1)",
        "",
    ] {
        assert_eq!(page(other), "https://nixsmith.example/", "{other}");
    }
}
