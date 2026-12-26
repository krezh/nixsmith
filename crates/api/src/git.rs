use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, header};
use axum::response::{IntoResponse, Response};
use nixsmith_forge::GitAccess;
use reqwest::RequestBuilder;

use crate::error::ApiError;
use crate::state::ApiState;

/// Only this service is offered, so nothing can be pushed.
pub const SERVICE: &str = "git-upload-pack";

const REQUEST_HEADERS: [HeaderName; 4] = [
    header::ACCEPT,
    header::CONTENT_TYPE,
    header::CONTENT_ENCODING,
    HeaderName::from_static("git-protocol"),
];

/// The first request of a fetch.
pub async fn refs(
    state: &ApiState,
    source: &GitAccess,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let url = format!("{}/info/refs?service={SERVICE}", source.url);
    forward(state.http.get(url), source, headers).await
}

/// The second request, answered with the contents.
pub async fn upload_pack(
    state: &ApiState,
    source: &GitAccess,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let url = format!("{}/{SERVICE}", source.url);
    let body = reqwest::Body::wrap_stream(body.into_data_stream());
    forward(state.http.post(url).body(body), source, headers).await
}

async fn forward(
    mut request: RequestBuilder,
    source: &GitAccess,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    for name in REQUEST_HEADERS {
        if let Some(value) = headers.get(&name) {
            request = request.header(name, value);
        }
    }
    if let Some((user, password)) = &source.credentials {
        request = request.basic_auth(user, Some(password));
    }
    let answer = request.send().await.map_err(ApiError::GitHost)?;
    // An error page of the git host could mislead, or ask the pod for a password.
    let answer = answer.error_for_status().map_err(ApiError::GitHost)?;
    let content_type = answer.headers().get(header::CONTENT_TYPE).cloned();
    let mut response = Body::from_stream(answer.bytes_stream()).into_response();
    if let Some(content_type) = content_type {
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, content_type);
    }
    Ok(response)
}
