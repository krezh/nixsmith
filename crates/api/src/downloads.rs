use std::sync::Arc;

use axum::body::Body;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use nixsmith_cache::{NarInfo, ServedCache, read_nar};
use nixsmith_core::{ObjectId, TrustLevel};
use nixsmith_store::ScopeId;

use crate::error::ApiError;
use crate::state::ApiState;

/// Lower numbers go first. cache.nixos.org has 40.
pub const CACHE_INFO: &str = "StoreDir: /nix/store\nWantMassQuery: 1\nPriority: 30\n";

/// The part of a cache that a request may read.
pub struct Readable {
    pub cache: Arc<ServedCache>,
    /// In the order they are searched.
    pub scopes: Vec<(ScopeId, TrustLevel)>,
}

impl Readable {
    pub fn scope_ids(&self) -> Vec<ScopeId> {
        self.scopes.iter().map(|(scope, _)| *scope).collect()
    }
}

/// Answers a request for `<hash>.narinfo`.
pub async fn nar_info(
    state: &ApiState,
    readable: &Readable,
    file: &str,
) -> Result<Response, ApiError> {
    let hash = file.strip_suffix(".narinfo").ok_or(ApiError::NotFound)?;
    for (scope, trust) in &readable.scopes {
        if let Some(cached) = state.database.find_path(*scope, hash).await? {
            let keys = readable.cache.signing_keys(*trust);
            let body = NarInfo::new(&cached, keys).to_string();
            return Ok(([(header::CONTENT_TYPE, "text/x-nix-narinfo")], body).into_response());
        }
    }
    Err(ApiError::NotFound)
}

/// Answers a request for `<object id>.nar.zst`.
pub async fn nar(state: &ApiState, readable: &Readable, file: &str) -> Result<Response, ApiError> {
    let id = file
        .strip_suffix(".nar.zst")
        .and_then(|id| id.parse().ok())
        .map(ObjectId)
        .ok_or(ApiError::NotFound)?;
    for (scope, _) in &readable.scopes {
        if let Some(size) = state.database.find_file(*scope, id).await? {
            let chunks = state.database.object_chunks(id).await?;
            let body = Body::from_stream(read_nar(state.storage.clone(), chunks));
            let headers = [
                (header::CONTENT_TYPE, "application/zstd".to_string()),
                (header::CONTENT_LENGTH, size.to_string()),
            ];
            return Ok((headers, body).into_response());
        }
    }
    Err(ApiError::NotFound)
}
