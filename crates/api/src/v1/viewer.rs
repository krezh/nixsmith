use axum::Json;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use nixsmith_core::views::{BuildSummary, Me};
use nixsmith_store::Session;

use crate::error::ApiError;
use crate::session_token::SessionToken;
use crate::state::ApiState;

/// Who sends a request.
pub struct Viewer {
    session: Option<Session>,
    may_change: bool,
}

impl FromRequestParts<ApiState> for Viewer {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &ApiState) -> Result<Self, ApiError> {
        let Some(token) = SessionToken::find(&parts.headers) else {
            return Ok(Self {
                session: None,
                may_change: false,
            });
        };
        let session = state.database.session(token.expose()).await?;
        // Public pages still work in a browser after its session has expired.
        if session.is_none() && matches!(token, SessionToken::Bearer(_)) {
            return Err(ApiError::LoginNeeded);
        }
        Ok(Self {
            session,
            may_change: token.is_safe(&parts.headers, &state.public_url),
        })
    }
}

impl Viewer {
    /// Whether they may only see what is visible without login.
    pub fn only_public(&self) -> bool {
        self.session.is_none()
    }

    /// What the viewer may not see looks as if it did not exist.
    pub async fn build(&self, state: &ApiState, id: i64) -> Result<BuildSummary, ApiError> {
        let build = state.database.build_summary(id, self.only_public()).await?;
        build.ok_or(ApiError::NotFound)
    }
}

/// Someone who may start, cancel and retry builds. Checked on every request.
pub struct Actor {
    pub name: String,
}

impl FromRequestParts<ApiState> for Actor {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &ApiState) -> Result<Self, ApiError> {
        let viewer = Viewer::from_request_parts(parts, state).await?;
        let session = viewer.session.ok_or(ApiError::LoginNeeded)?;
        if !viewer.may_change {
            return Err(ApiError::Forbidden("this request came from another page"));
        }
        if !session.may_act {
            return Err(ApiError::Forbidden("you may only look"));
        }
        Ok(Self {
            name: session.display_name,
        })
    }
}

pub async fn me(viewer: Viewer) -> Json<Me> {
    let session = viewer.session;
    Json(Me {
        may_act: session.as_ref().is_some_and(|session| session.may_act),
        name: session.map(|session| session.display_name),
    })
}
