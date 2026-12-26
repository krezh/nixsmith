use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use nixsmith_api::ServedCaches;
use nixsmith_k8s::Resources;
use nixsmith_store::Database;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tracing::warn;

use crate::metrics;
use crate::metrics_text::MetricsText;

/// Answers Kubernetes and Prometheus, on a port that is not public.
#[derive(Clone)]
pub struct Monitoring {
    pub database: Database,
    pub caches: watch::Receiver<ServedCaches>,
    /// Only the replica that leads has them.
    pub settings: watch::Receiver<Option<Resources>>,
    pub max_pods: usize,
}

impl Monitoring {
    pub async fn serve(self, listener: TcpListener) -> std::io::Result<()> {
        let router = Router::new()
            // Restarting would not bring the database back, so this does not look at it.
            .route("/healthz", get(async || StatusCode::OK))
            .route("/readyz", get(ready))
            .route("/metrics", get(show_metrics));
        axum::serve(listener, router.with_state(self)).await
    }
}

/// Before the first listing of the caches, all of them would seem to be missing, and Nix
/// remembers that.
async fn ready(State(state): State<Monitoring>) -> StatusCode {
    let knows_caches = state.caches.has_changed().unwrap_or(false);
    if knows_caches && state.database.answers().await {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

async fn show_metrics(State(state): State<Monitoring>) -> Response {
    let leads = state.settings.borrow().is_some();
    match metrics::collect(&state.database, state.max_pods, leads).await {
        Ok(text) => ([(CONTENT_TYPE, MetricsText::CONTENT_TYPE)], text).into_response(),
        Err(error) => {
            warn!(%error, "could not collect the metrics");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}

#[cfg(test)]
#[path = "monitoring_test.rs"]
mod tests;
