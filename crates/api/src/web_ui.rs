use std::path::Path;

use axum::Router;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use tower_http::services::{ServeDir, ServeFile};

/// The page itself. It names the newest version of everything else, so it is never kept. The time
/// of the file says nothing either, because it is always the same in the Nix store.
const PAGE: HeaderValue = HeaderValue::from_static("no-store");
/// The other files have a hash in their name, except for the fonts, which stay the same.
const FILES: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");

/// Every address that is not a file is a page of the web UI, which runs in the browser.
pub fn routes(directory: &Path) -> Router {
    let page = ServeFile::new(directory.join("index.html"));
    let files = ServeDir::new(directory)
        .precompressed_br()
        .precompressed_gzip()
        .fallback(page);
    Router::new()
        .fallback_service(files)
        .layer(axum::middleware::map_response(keep_files))
}

async fn keep_files(mut response: Response) -> Response {
    if response.status() != StatusCode::OK {
        return response;
    }
    let headers = response.headers_mut();
    let kind = headers.get(header::CONTENT_TYPE);
    let is_page = kind.is_none_or(|kind| kind.as_bytes().starts_with(b"text/html"));
    headers.insert(header::CACHE_CONTROL, if is_page { PAGE } else { FILES });
    let nosniff = HeaderValue::from_static("nosniff");
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, nosniff);
    let no_frames = HeaderValue::from_static("frame-ancestors 'none'");
    headers.insert(header::CONTENT_SECURITY_POLICY, no_frames);
    response
}
