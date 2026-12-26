use std::sync::Arc;

use axum::http::HeaderMap;
use nixsmith_cache::{ServedCache, Uploader};
use nixsmith_store::ScopeId;

use crate::credentials::password;
use crate::error::ApiError;
use crate::state::ApiState;

/// Someone who may add results to a cache, and where those go.
pub struct Pusher {
    pub cache: Arc<ServedCache>,
    pub scope: ScopeId,
    pub uploader: Uploader,
}

impl Pusher {
    /// Accepts the cache's push tokens and sessions of people who may act. Checked on every
    /// request. Cookies are not accepted, because other pages could make a browser send them.
    pub async fn check(
        state: &ApiState,
        cache: &str,
        headers: &HeaderMap,
    ) -> Result<Self, ApiError> {
        let cache = state.cache(cache).ok_or(ApiError::NotFound)?;
        let token = password(headers).ok_or(ApiError::Unauthorized)?;
        let uploader = match cache.pusher(&token) {
            Some(name) => Uploader::PushToken(name.into()),
            None => {
                let session = state.database.session(&token).await?;
                let session = session.ok_or(ApiError::Unauthorized)?;
                if !session.may_act {
                    return Err(ApiError::Forbidden("you may only look"));
                }
                Uploader::User(session.display_name)
            }
        };
        let scope = trusted_scope(state, &cache).await?;
        Ok(Self {
            cache,
            scope,
            uploader,
        })
    }
}

pub async fn trusted_scope(state: &ApiState, cache: &ServedCache) -> Result<ScopeId, ApiError> {
    let scope = state.database.trusted_scope(&cache.name).await?;
    scope.ok_or(ApiError::NotFound)
}
