use nixsmith_client::{Connection, Patience, ServerError};
use nixsmith_core::views::Me;
use reqwest::Method;

use crate::access::read_address;
use crate::browser_login::log_in;
use crate::output::{now, print};
use crate::problem::Problem;
use crate::session::{Login, Session};

pub async fn login(address: Option<&str>, open_browser: bool) -> Result<(), Problem> {
    let server = match address {
        Some(address) => read_address(address)?,
        None => Session::load()?.ok_or(Problem::NoServer)?.server,
    };
    let new = log_in(&server, open_browser).await?;
    let session = Session {
        server: server.clone(),
        login: Some(Login {
            token: new.token.clone(),
            expires_at: now() + new.expires_in.cast_signed(),
        }),
    };
    session.save()?;
    let api = Connection::new(
        &format!("{server}/api/v1"),
        Some(&new.token),
        Patience::None,
    )?;
    let me: Me = api.get("me").await?;
    let name = me.name.unwrap_or_default();
    let may = match me.may_act {
        true => "You may start builds and push.",
        false => "You may only look.",
    };
    print(&format!("Logged in as {name} on {server}. {may}\n"))
}

/// Ends the session on the server too. The address is kept for what is public, and for the next
/// login.
pub async fn logout() -> Result<(), Problem> {
    let Some(session) = Session::load()? else {
        return print("You are not logged in.\n");
    };
    let Some(login) = session.login else {
        return print("You are not logged in.\n");
    };
    let server = session.server;
    let connection = Connection::new(&server, Some(&login.token), Patience::None)?;
    let request = connection.request(Method::POST, "auth/logout");
    let ended = connection.open(request).await;
    let session = Session {
        server: server.clone(),
        login: None,
    };
    session.save()?;
    match ended {
        // It has ended already.
        Ok(_) | Err(ServerError::Unauthorized) => print(&format!("Logged out of {server}.\n")),
        Err(error) => Err(error.into()),
    }
}
