use axum::Router;
use axum::http::{HeaderValue, header};
use axum::middleware::map_response;
use axum::response::Response;
use axum::routing::{get, post};

use super::{callback, logout, program, start};
use crate::state::ApiState;

pub fn routes() -> Router<ApiState> {
    Router::new()
        .route("/login", get(start::for_browser))
        .route("/cli", get(start::for_program).post(program::use_code))
        .route("/callback", get(callback::finish))
        .route("/logout", post(logout::logout))
        .layer(map_response(never_stored))
}

/// The answers have secrets in them.
async fn never_stored(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
