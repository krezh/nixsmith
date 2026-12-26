use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderName};
use axum::response::{AppendHeaders, IntoResponse, Redirect, Response};
use nixsmith_login::Person;
use nixsmith_store::NewSession;
use serde::Deserialize;
use tracing::{info, warn};

use super::pending::{Next, Pending, program_url};
use super::problem::Problem;
use crate::cookies::NewCookie;
use crate::error::ApiError;
use crate::session_token::SESSION_COOKIE;
use crate::state::ApiState;

/// The group is only read at login, so someone who left it can still act for this long.
pub const SESSION_LIFETIME: Duration = Duration::from_secs(12 * 60 * 60);

/// What the provider adds to the address.
#[derive(Deserialize)]
pub struct Answer {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

pub async fn finish(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Query(answer): Query<Answer>,
) -> Result<Response, ApiError> {
    let public_url = &state.public_url;
    let done = Pending::no_cookie(public_url);
    // Without its cookie, the login was started by someone else, and may be theirs.
    let pending = Pending::read(&headers, &state.cookie_key, public_url)
        .filter(|pending| answer.state.as_deref() == Some(pending.login.state.as_str()));
    let Some(Pending { login, next }) = pending else {
        let page = Next::page(public_url, None).after_problem(public_url, Problem::Expired);
        return Ok(Redirect::to(&page).into_response());
    };
    let person = match (answer.code, &state.login) {
        (_, None) => Err(Problem::NotSetUp),
        (Some(code), Some(provider)) => provider.finish(code, login).await.map_err(Into::into),
        (None, _) => {
            let error = answer.error.unwrap_or_default();
            warn!(error, "the OIDC provider refused a login");
            Err(Problem::Refused)
        }
    };
    let person = match person {
        Ok(person) => person,
        Err(problem) => {
            let page = next.after_problem(public_url, problem);
            return Ok((AppendHeaders([done]), Redirect::to(&page)).into_response());
        }
    };
    let Person {
        subject,
        name: display_name,
        may_act,
    } = person;
    info!(subject, display_name, may_act, "logged in");
    let new = NewSession {
        subject,
        display_name,
        may_act,
    };
    let database = &state.database;
    Ok(match next {
        Next::Browser { page } => {
            let token = database.start_session(&new, SESSION_LIFETIME).await?;
            let session = session_cookie(&token, SESSION_LIFETIME, public_url);
            (AppendHeaders([done, session]), Redirect::to(&page)).into_response()
        }
        Next::Program {
            port,
            state,
            challenge,
        } => {
            let code = database.new_login_code(&new, challenge).await?;
            let page = program_url(port, &state, "code", &code);
            (AppendHeaders([done]), Redirect::to(&page)).into_response()
        }
    })
}

pub fn session_cookie(value: &str, lifetime: Duration, public_url: &str) -> (HeaderName, String) {
    let cookie = NewCookie {
        name: SESSION_COOKIE,
        value,
        path: "/",
        lifetime,
    };
    cookie.header(public_url)
}
