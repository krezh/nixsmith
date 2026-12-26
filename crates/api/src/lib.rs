//! Nixsmith's HTTP API.

mod cache;
mod cookie_key;
mod cookies;
mod credentials;
mod downloads;
mod error;
mod evaluation;
mod git;
mod login;
mod pull_requests;
mod pusher;
mod served_repo;
mod session_token;
mod state;
mod step;
mod uploads;
mod v1;
mod web_ui;
mod webhooks;
mod worker;

use std::path::Path;

use axum::Router;
use tokio::net::TcpListener;

use error::ApiError;

pub use cookie_key::CookieKey;
pub use pull_requests::{PullRequestError, sync_pull_requests};
pub use served_repo::ServedRepo;
pub use state::{ApiState, CacheNote, CacheNotes, MemoryRequest, ServedCaches, ServedRepos};
pub use v1::pass_on_changes;

/// Without the directory of the web UI, only the API is served. After `stopped`, no new requests
/// are accepted, and this ends once the last one is answered.
pub async fn serve(
    listener: TcpListener,
    state: ApiState,
    web_ui: Option<&Path>,
    stopped: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let workers = worker::routes()
        .merge(evaluation::routes())
        .merge(step::routes());
    // Without this, unknown addresses in the API would be pages of the web UI.
    let unknown = || async { ApiError::NotFound };
    let router = Router::new()
        .nest("/cache/{cache}", cache::routes().fallback(unknown))
        .nest("/api/v1", v1::routes().fallback(unknown))
        .nest("/auth", login::routes().fallback(unknown))
        .nest("/worker/v1", workers.fallback(unknown))
        .nest("/webhooks", webhooks::routes().fallback(unknown));
    let mut router = router.with_state(state);
    if let Some(directory) = web_ui {
        router = router.merge(web_ui::routes(directory));
    }
    axum::serve(listener, router)
        .with_graceful_shutdown(stopped)
        .await
}
