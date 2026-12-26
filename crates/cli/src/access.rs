use std::env;

use nixsmith_client::{Connection, Patience};
use reqwest::Url;

use crate::output::now;
use crate::problem::Problem;
use crate::session::Session;

/// Which server to talk to, and as who.
pub struct Access {
    pub server: String,
    token: Option<String>,
}

impl Access {
    /// Uses the token in the environment before the login. Without both, only what is public is
    /// visible.
    pub fn find(server: Option<&str>) -> Result<Self, Problem> {
        let token = env::var("NIXSMITH_TOKEN").ok();
        let token = token.filter(|token| !token.is_empty());
        Self::choose(server, token, Session::load()?, now())
    }

    fn choose(
        server: Option<&str>,
        token: Option<String>,
        session: Option<Session>,
        now: i64,
    ) -> Result<Self, Problem> {
        let server = match (server, &session) {
            (Some(server), _) => read_address(server)?,
            (None, Some(session)) => session.server.clone(),
            (None, None) => return Err(Problem::NoServer),
        };
        // No other server may see the token.
        let session = session.filter(|session| session.server == server);
        let login = session.and_then(|session| session.login);
        let token = match (token, login) {
            (Some(token), _) => Some(token),
            (None, Some(login)) if login.expires_at <= now => return Err(Problem::LoginEnded),
            (None, login) => login.map(|login| login.token),
        };
        Ok(Self { server, token })
    }

    pub fn api(&self) -> Result<Connection, Problem> {
        self.connect("api/v1", Patience::None)
    }

    pub fn connect(&self, part: &str, patience: Patience) -> Result<Connection, Problem> {
        let url = format!("{}/{part}", self.server);
        Ok(Connection::new(&url, self.token.as_deref(), patience)?)
    }
}

/// Without a slash at the end. Uses https if nothing else is asked for.
pub fn read_address(address: &str) -> Result<String, Problem> {
    let full = match address.contains("://") {
        true => address.to_owned(),
        false => format!("https://{address}"),
    };
    let url = Url::parse(&full).ok();
    let is_plain = |url: &Url| {
        matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.username().is_empty()
    };
    let url = url.filter(is_plain);
    let url = url.ok_or_else(|| Problem::Address(address.into()))?;
    Ok(url.as_str().trim_end_matches('/').into())
}

#[cfg(test)]
#[path = "access_test.rs"]
mod tests;
