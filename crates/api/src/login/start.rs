use axum::extract::{Query, State};
use axum::response::{AppendHeaders, IntoResponse, Redirect, Response};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use serde::Deserialize;
use tracing::error;

use super::pending::{Next, Pending};
use super::problem::Problem;
use crate::error::ApiError;
use crate::state::ApiState;

/// Browsers refuse cookies of more than 4096 bytes, and the rest needs some room too.
const LONGEST: usize = 1024;

#[derive(Deserialize)]
pub struct ForBrowser {
    /// The page to go on to.
    to: Option<String>,
}

pub async fn for_browser(
    State(state): State<ApiState>,
    Query(ForBrowser { to }): Query<ForBrowser>,
) -> Response {
    let page = to.filter(|page| page.len() <= LONGEST);
    let next = Next::page(&state.public_url, page.as_deref());
    start(&state, next).await
}

#[derive(Deserialize)]
pub struct ForProgram {
    port: u16,
    state: String,
    /// The SHA-256 of a secret, as in PKCE.
    challenge: String,
}

pub async fn for_program(
    State(state): State<ApiState>,
    Query(program): Query<ForProgram>,
) -> Result<Response, ApiError> {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if program.state.len() > LONGEST || !program.state.chars().all(is_plain) {
        return Err(ApiError::BadRequest("the state is not valid".into()));
    }
    let challenge = BASE64_URL_SAFE_NO_PAD.decode(&program.challenge).ok();
    let challenge = challenge.and_then(|challenge| challenge.try_into().ok());
    let next = Next::Program {
        port: program.port,
        state: program.state,
        challenge: challenge
            .ok_or_else(|| ApiError::BadRequest("the challenge is not valid".into()))?,
    };
    Ok(start(&state, next).await)
}

/// Sends the browser to the provider.
async fn start(state: &ApiState, next: Next) -> Response {
    let public_url = &state.public_url;
    let after = next.clone();
    match redirect(state, next).await {
        Ok(response) => response,
        Err(problem) => Redirect::to(&after.after_problem(public_url, problem)).into_response(),
    }
}

async fn redirect(state: &ApiState, next: Next) -> Result<Response, Problem> {
    let provider = state.login.as_ref().ok_or(Problem::NotSetUp)?;
    let (url, login) = provider.start().await?;
    let pending = Pending { login, next };
    let cookie = pending.cookie(&state.cookie_key, &state.public_url);
    let cookie = cookie.map_err(|error| {
        error!(%error, "could not write the cookie of a login");
        Problem::Unavailable
    })?;
    Ok((AppendHeaders([cookie]), Redirect::to(&url)).into_response())
}
