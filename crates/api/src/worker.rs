use axum::body::Body;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use nixsmith_cache::Uploader;
use nixsmith_core::{LogPart, NewPath, StorePath, UploadedNar};
use nixsmith_store::Attempt;

use crate::credentials::password;
use crate::downloads::{self, CACHE_INFO, Readable};
use crate::error::ApiError;
use crate::evaluation::MAX_LIST;
use crate::state::ApiState;
use crate::uploads;

/// What every pod uses. The token alone decides which cache and scope a request is about, so a pod
/// cannot even name another one.
pub fn routes() -> Router<ApiState> {
    let no_limit = DefaultBodyLimit::disable();
    Router::new()
        .route("/cache/nix-cache-info", get(cache_info))
        .route("/cache/{file}", get(nar_info))
        .route("/cache/nar/{file}", get(nar))
        .route(
            "/paths/missing",
            post(missing_paths).layer(DefaultBodyLimit::max(MAX_LIST)),
        )
        .route("/upload/nar", put(upload_nar).layer(no_limit))
        .route("/upload/paths/{path}", put(upload_path))
        .route("/log", post(log))
}

/// A pod whose attempt has not ended.
pub struct Pod {
    pub attempt: Attempt,
    pub readable: Readable,
}

impl FromRequestParts<ApiState> for Pod {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &ApiState) -> Result<Self, ApiError> {
        let token = password(&parts.headers).ok_or(ApiError::Unauthorized)?;
        let attempt = state.database.find_attempt(&token).await?;
        let attempt = attempt.ok_or(ApiError::Unauthorized)?;
        let cache = state.cache(&attempt.cache.0).ok_or(ApiError::NotFound)?;

        let database = &state.database;
        let scopes = cache
            .readable_scopes(database, attempt.scope, attempt.trust)
            .await?;
        Ok(Self {
            attempt,
            readable: Readable { cache, scopes },
        })
    }
}

async fn cache_info(_: Pod) -> &'static str {
    CACHE_INFO
}

async fn nar_info(
    State(state): State<ApiState>,
    pod: Pod,
    Path(file): Path<String>,
) -> Result<Response, ApiError> {
    downloads::nar_info(&state, &pod.readable, &file).await
}

async fn nar(
    State(state): State<ApiState>,
    pod: Pod,
    Path(file): Path<String>,
) -> Result<Response, ApiError> {
    downloads::nar(&state, &pod.readable, &file).await
}

/// Those of the paths that the pod can get from no cache.
async fn missing_paths(
    State(state): State<ApiState>,
    pod: Pod,
    Json(paths): Json<Vec<StorePath>>,
) -> Result<Json<Vec<StorePath>>, ApiError> {
    let scopes = pod.readable.scope_ids();
    let upstreams = &pod.readable.cache.all_upstreams(&state.database).await?;
    let absent = state.finder.absent(&scopes, upstreams, paths).await?;
    Ok(Json(absent.into_iter().collect()))
}

async fn log(
    State(state): State<ApiState>,
    pod: Pod,
    Json(part): Json<LogPart>,
) -> Result<StatusCode, ApiError> {
    let Attempt { id, work, .. } = pod.attempt;
    state.database.add_log(id, work, &part).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn upload_nar(
    State(state): State<ApiState>,
    _: Pod,
    body: Body,
) -> Result<Json<UploadedNar>, ApiError> {
    uploads::upload_nar(&state, body).await
}

async fn upload_path(
    State(state): State<ApiState>,
    pod: Pod,
    Path(path): Path<String>,
    Json(new): Json<NewPath>,
) -> Result<StatusCode, ApiError> {
    let scope = pod.attempt.scope;
    let uploader = Uploader::Attempt(pod.attempt);
    uploads::upload_path(&state, &pod.readable, scope, &uploader, &path, &new).await
}
