use std::time::Duration;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{AppendHeaders, IntoResponse, Redirect};

use super::callback::session_cookie;
use crate::error::ApiError;
use crate::session_token::SessionToken;
use crate::state::ApiState;

/// Ends this session only. The user stays logged in at the OIDC provider.
pub async fn logout(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let public_url = &state.public_url;
    if let Some(token) = SessionToken::find(&headers) {
        if !token.is_safe(&headers, public_url) {
            return Err(ApiError::Forbidden("this request came from another page"));
        }
        state.database.end_session(token.expose()).await?;
    }
    let cookie = session_cookie("", Duration::ZERO, public_url);
    let page = Redirect::to(&format!("{public_url}/"));
    Ok((AppendHeaders([cookie]), page))
}
