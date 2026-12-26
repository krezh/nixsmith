use axum::Json;
use axum::extract::State;
use nixsmith_core::views::{ProgramSession, UseLoginCode};

use super::callback::SESSION_LIFETIME;
use crate::error::ApiError;
use crate::state::ApiState;

/// Swaps the code that the browser brought to the program for a session.
pub async fn use_code(
    State(state): State<ApiState>,
    Json(UseLoginCode { code, secret }): Json<UseLoginCode>,
) -> Result<Json<ProgramSession>, ApiError> {
    let token = state
        .database
        .use_login_code(&code, &secret, SESSION_LIFETIME)
        .await?;
    Ok(Json(ProgramSession {
        token: token.ok_or(ApiError::LoginNeeded)?,
        expires_in: SESSION_LIFETIME.as_secs(),
    }))
}
