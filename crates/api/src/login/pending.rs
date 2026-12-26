use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::{HeaderMap, HeaderName};
use nixsmith_login::StartedLogin;
use reqwest::Url;
use serde::{Deserialize, Serialize};

use super::problem::Problem;
use crate::cookie_key::CookieKey;
use crate::cookies::{NewCookie, read_cookie};

/// Enough to look for a password or a second factor.
const LIFETIME: Duration = Duration::from_secs(15 * 60);

/// A login that was started. The browser keeps it, so any replica can finish it.
#[derive(Deserialize, Serialize)]
pub struct Pending {
    pub login: StartedLogin,
    pub next: Next,
}

/// Who gets the result of a login.
#[derive(Clone, Deserialize, Serialize)]
pub enum Next {
    /// The browser itself, which goes on to a page.
    Browser { page: String },
    /// A program on the user's machine that listens on a port.
    Program {
        port: u16,
        /// Handed back, so that the program knows its own login.
        state: String,
        challenge: [u8; 32],
    },
}

/// What the cookie contains. Browsers can keep it for too long, so the server checks its age.
#[derive(Deserialize, Serialize)]
struct Kept<T> {
    pending: T,
    ends: Duration,
}

impl Pending {
    /// Nothing if this server did not write the cookie, or too long ago.
    pub fn read(headers: &HeaderMap, key: &CookieKey, public_url: &str) -> Option<Self> {
        let json = key.open(read_cookie(headers, cookie_name(public_url))?)?;
        let Kept { pending, ends } = serde_json::from_slice(&json).ok()?;
        (since_epoch() < ends).then_some(pending)
    }

    pub fn cookie(
        &self,
        key: &CookieKey,
        public_url: &str,
    ) -> Result<(HeaderName, String), serde_json::Error> {
        let kept = Kept {
            pending: self,
            ends: since_epoch() + LIFETIME,
        };
        let value = key.seal(&serde_json::to_vec(&kept)?);
        Ok(cookie(&value, LIFETIME, public_url))
    }

    pub fn no_cookie(public_url: &str) -> (HeaderName, String) {
        cookie("", Duration::ZERO, public_url)
    }
}

fn since_epoch() -> Duration {
    // With a clock before 1970, cookies of other replicas count as too old.
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or(Duration::MAX.saturating_sub(LIFETIME))
}

/// Browsers take a cookie with this prefix only from this very host, so another site on the same
/// domain cannot plant one. That needs HTTPS, and the path `/`.
fn cookie_name(public_url: &str) -> &'static str {
    match public_url.starts_with("https://") {
        true => "__Host-nixsmith_login",
        false => "nixsmith_login",
    }
}

fn cookie(value: &str, lifetime: Duration, public_url: &str) -> (HeaderName, String) {
    let cookie = NewCookie {
        name: cookie_name(public_url),
        value,
        path: "/",
        lifetime,
    };
    cookie.header(public_url)
}

impl Next {
    /// Any page of this server, but not of another one.
    pub fn page(public_url: &str, page: Option<&str>) -> Self {
        let own = Url::parse(public_url).ok();
        let page = page.filter(|page| page.starts_with('/'));
        let page = own.zip(page).and_then(|(own, page)| {
            let url = own.join(page).ok()?;
            (url.origin() == own.origin()).then(|| url.into())
        });
        Self::Browser {
            page: page.unwrap_or_else(|| format!("{public_url}/")),
        }
    }

    /// Where the browser goes when the login did not work.
    pub fn after_problem(&self, public_url: &str, problem: Problem) -> String {
        let problem = problem.name();
        match self {
            Self::Browser { .. } => format!("{public_url}/login?problem={problem}"),
            Self::Program { port, state, .. } => program_url(*port, state, "error", problem),
        }
    }
}

/// Programs listen on this address only, so nothing is sent over the network.
pub fn program_url(port: u16, state: &str, name: &str, value: &str) -> String {
    // The state was checked to need no escaping.
    format!("http://127.0.0.1:{port}/?state={state}&{name}={value}")
}

#[cfg(test)]
#[path = "pending_test.rs"]
mod tests;
