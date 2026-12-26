use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, put};
use axum::{Json, Router};
use nixsmith_core::{NewPath, TrustLevel, UploadedNar};

use crate::credentials::password;
use crate::downloads::{self, CACHE_INFO, Readable};
use crate::error::ApiError;
use crate::pusher::{Pusher, trusted_scope};
use crate::state::ApiState;
use crate::uploads;

/// The caches as machines and people use them. They only show trusted results.
pub fn routes() -> Router<ApiState> {
    let no_limit = DefaultBodyLimit::disable();
    Router::new()
        .route("/nix-cache-info", get(cache_info))
        .route("/{file}", get(nar_info))
        .route("/nar/{file}", get(nar))
        .route("/upload/nar", put(upload_nar).layer(no_limit))
        .route("/upload/paths/{path}", put(upload_path))
}

async fn cache_info(
    State(state): State<ApiState>,
    Path(cache): Path<String>,
    headers: HeaderMap,
) -> Result<&'static str, ApiError> {
    reader(&state, &cache, &headers).await?;
    Ok(CACHE_INFO)
}

async fn nar_info(
    State(state): State<ApiState>,
    Path((cache, file)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let readable = reader(&state, &cache, &headers).await?;
    downloads::nar_info(&state, &readable, &file).await
}

async fn nar(
    State(state): State<ApiState>,
    Path((cache, file)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let readable = reader(&state, &cache, &headers).await?;
    downloads::nar(&state, &readable, &file).await
}

async fn upload_nar(
    State(state): State<ApiState>,
    Path(cache): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<UploadedNar>, ApiError> {
    Pusher::check(&state, &cache, &headers).await?;
    uploads::upload_nar(&state, body).await
}

async fn upload_path(
    State(state): State<ApiState>,
    Path((cache, path)): Path<(String, String)>,
    headers: HeaderMap,
    Json(new): Json<NewPath>,
) -> Result<StatusCode, ApiError> {
    let Pusher {
        cache,
        scope,
        uploader,
    } = Pusher::check(&state, &cache, &headers).await?;
    let readable = Readable {
        cache,
        scopes: vec![(scope, TrustLevel::Trusted)],
    };
    uploads::upload_path(&state, &readable, scope, &uploader, &path, &new).await
}

async fn reader(state: &ApiState, name: &str, headers: &HeaderMap) -> Result<Readable, ApiError> {
    let cache = state.cache(name).ok_or(ApiError::NotFound)?;
    if !cache.may_read(password(headers).as_deref()) {
        return Err(ApiError::Unauthorized);
    }
    let scope = trusted_scope(state, &cache).await?;
    Ok(Readable {
        cache,
        scopes: vec![(scope, TrustLevel::Trusted)],
    })
}
