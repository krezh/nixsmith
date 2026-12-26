use super::*;
use crate::session::Login;

const SERVER: &str = "https://ci.example.org";

fn session() -> Option<Session> {
    Some(Session {
        server: SERVER.into(),
        login: Some(Login {
            token: "login".into(),
            expires_at: 100,
        }),
    })
}

fn choose(server: Option<&str>, token: Option<&str>, now: i64) -> Result<Access, Problem> {
    Access::choose(server, token.map(Into::into), session(), now)
}

#[test]
fn a_login_is_only_shown_to_its_own_server() {
    let own = choose(None, None, 50).unwrap();
    assert_eq!(
        (own.server.as_str(), own.token.as_deref()),
        (SERVER, Some("login"))
    );
    let same = choose(Some("ci.example.org/"), None, 50).unwrap();
    assert_eq!(same.token.as_deref(), Some("login"));
    for other in ["other.example.org", "http://ci.example.org"] {
        assert_eq!(choose(Some(other), None, 50).unwrap().token, None);
    }
}

#[test]
fn a_login_that_has_ended_is_a_problem_unless_there_is_a_token() {
    assert!(matches!(choose(None, None, 100), Err(Problem::LoginEnded)));
    let access = choose(None, Some("push"), 100).unwrap();
    assert_eq!(access.token.as_deref(), Some("push"));
    let nothing = Access::choose(None, None, None, 0);
    assert!(matches!(nothing, Err(Problem::NoServer)));
}

#[test]
fn addresses_are_completed() {
    for (address, expected) in [
        ("ci.example.org", SERVER),
        ("https://ci.example.org/", SERVER),
        ("http://localhost:8080", "http://localhost:8080"),
        ("https://example.org/ci/", "https://example.org/ci"),
    ] {
        assert_eq!(read_address(address).unwrap(), expected);
    }
    for address in ["", "ftp://x", "https://x/?a", "https://me@x", "two words"] {
        assert!(read_address(address).is_err(), "{address}");
    }
}
