use axum::Json;
use axum::body::Body;
use axum::http::StatusCode;
use nixsmith_cache::{Destination, Uploader, receive_nar};
use nixsmith_core::{NewPath, UploadedNar};
use nixsmith_store::ScopeId;

use crate::downloads::Readable;
use crate::error::ApiError;
use crate::state::ApiState;

/// The first step of an upload, which makes nothing visible.
pub async fn upload_nar(state: &ApiState, body: Body) -> Result<Json<UploadedNar>, ApiError> {
    let stream = body.into_data_stream();
    let uploaded = receive_nar(&state.database, &state.storage, stream).await?;
    Ok(Json(uploaded))
}

/// The second step, which makes a path visible.
pub async fn upload_path(
    state: &ApiState,
    readable: &Readable,
    scope: ScopeId,
    uploader: &Uploader,
    path: &str,
    new: &NewPath,
) -> Result<StatusCode, ApiError> {
    let path = path
        .parse()
        .map_err(|error| ApiError::BadRequest(format!("{error}")))?;
    let destination = Destination {
        scope,
        readable: &readable.scope_ids(),
        upstreams: &readable.cache.all_upstreams(&state.database).await?,
    };
    state
        .publisher
        .publish(destination, uploader, &path, new)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
