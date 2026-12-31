use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use nixsmith_core::PushName;
use nixsmith_core::views::{StartPush, StartedPush};
use nixsmith_store::NewPush;
use tracing::info;

use crate::error::ApiError;
use crate::pusher::Pusher;
use crate::state::ApiState;

/// The first step of a push. The paths then go to the cache itself.
pub async fn start(
    State(state): State<ApiState>,
    Path(cache): Path<String>,
    headers: HeaderMap,
    Json(StartPush { name, roots, paths }): Json<StartPush>,
) -> Result<Json<StartedPush>, ApiError> {
    let pusher = Pusher::check(&state, &cache, &headers).await?;
    if roots.is_empty() || !roots.iter().all(|root| paths.contains(root)) {
        let problem = "a push needs roots, which are also in its paths";
        return Err(ApiError::BadRequest(problem.into()));
    }
    // Recorded first, so that clean-up leaves alone what counts as present after this.
    let push = NewPush {
        cache: &pusher.cache.name,
        scope: pusher.scope,
        name: name.as_ref(),
        pushed_by: &pusher.uploader.added_by(),
        roots: &roots,
        paths: &paths,
    };
    let id = state.database.start_push(&push).await?;
    let id = id.ok_or(ApiError::NotFound)?;
    let upstreams = &pusher.cache.all_upstreams(&state.database).await?;
    let missing = state
        .finder
        .absent(&[pusher.scope], upstreams, paths)
        .await?;
    Ok(Json(StartedPush {
        id,
        missing: missing.into_iter().collect(),
    }))
}

/// The last step, which only works once everything has arrived.
pub async fn complete(
    State(state): State<ApiState>,
    Path((cache, id)): Path<(String, i64)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let pusher = Pusher::check(&state, &cache, &headers).await?;
    let paths = state.database.push_paths(&pusher.cache.name, id).await?;
    let paths = paths.ok_or(ApiError::NotFound)?;
    let upstreams = &pusher.cache.all_upstreams(&state.database).await?;
    state
        .publisher
        .check_present(&[pusher.scope], upstreams, &paths)
        .await?;
    state.database.complete_push(id).await?;
    let (cache, by) = (&pusher.cache.name.0, &pusher.uploader.added_by());
    info!(cache, push = id, paths = paths.len(), ?by, "pushed");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn forget(
    State(state): State<ApiState>,
    Path((cache, name)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let pusher = Pusher::check(&state, &cache, &headers).await?;
    let name: PushName = name.parse().map_err(|_| ApiError::NotFound)?;
    let cache = &pusher.cache.name;
    if !state.database.forget_push_name(cache, &name).await? {
        return Err(ApiError::NotFound);
    }
    let by = &pusher.uploader.added_by();
    info!(cache = cache.0, %name, ?by, "forgot a push");
    Ok(StatusCode::NO_CONTENT)
}
