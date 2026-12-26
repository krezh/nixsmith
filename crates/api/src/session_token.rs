use axum::http::{HeaderMap, header};
use reqwest::Url;

use crate::cookies::read_cookie;

pub const SESSION_COOKIE: &str = "nixsmith_session";

/// What a request shows to prove who sends it.
#[derive(Clone, Copy)]
pub enum SessionToken<'a> {
    Bearer(&'a str),
    /// Browsers send cookies along with requests that other pages make.
    Cookie(&'a str),
}

impl<'a> SessionToken<'a> {
    pub fn find(headers: &'a HeaderMap) -> Option<Self> {
        let cookie = || read_cookie(headers, SESSION_COOKIE).map(Self::Cookie);
        bearer(headers).map(Self::Bearer).or_else(cookie)
    }

    pub fn expose(self) -> &'a str {
        match self {
            Self::Bearer(token) | Self::Cookie(token) => token,
        }
    }

    /// Whether the request may change something, because no other page can have made it.
    pub fn is_safe(self, headers: &HeaderMap, public_url: &str) -> bool {
        matches!(self, Self::Bearer(_)) || is_same_origin(headers, public_url)
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token)
}

fn is_same_origin(headers: &HeaderMap, public_url: &str) -> bool {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    let own = Url::parse(public_url).map(|url| url.origin().ascii_serialization());
    own.is_ok_and(|own| origin == Some(own.as_str()))
}
