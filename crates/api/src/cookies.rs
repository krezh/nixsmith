use std::time::Duration;

use axum::http::{HeaderMap, HeaderName, header};

pub fn read_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let cookies = headers.get_all(header::COOKIE).into_iter();
    let mut cookies = cookies
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='));
    cookies.find_map(|(found, value)| (found == name).then_some(value))
}

/// A cookie that scripts cannot read, and that other sites can only send by linking here.
pub struct NewCookie<'a> {
    pub name: &'a str,
    pub value: &'a str,
    pub path: &'a str,
    /// Zero removes it.
    pub lifetime: Duration,
}

impl NewCookie<'_> {
    pub fn header(&self, public_url: &str) -> (HeaderName, String) {
        let Self {
            name, value, path, ..
        } = self;
        let age = self.lifetime.as_secs();
        let secure = if public_url.starts_with("https://") {
            "; Secure"
        } else {
            ""
        };
        let cookie =
            format!("{name}={value}; Path={path}; Max-Age={age}; HttpOnly; SameSite=Lax{secure}");
        (header::SET_COOKIE, cookie)
    }
}
