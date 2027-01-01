use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post};

use super::{actions, build_events, builds, caches, logs, pushes, repos, running_logs, viewer};
use crate::evaluation::MAX_LIST;
use crate::state::ApiState;

pub fn routes() -> Router<ApiState> {
    Router::new()
        .route("/me", get(viewer::me))
        .route("/repos", get(repos::list))
        .route("/repos/events", get(repos::follow))
        .route("/caches", get(caches::list))
        .route(
            "/caches/{cache}/pushes",
            post(pushes::start).layer(DefaultBodyLimit::max(MAX_LIST)),
        )
        .route(
            "/caches/{cache}/pushes/{id}/complete",
            post(pushes::complete),
        )
        .route("/caches/{cache}/names/{name}", delete(pushes::forget))
        .route("/builds", get(builds::list).post(actions::start))
        .route("/builds/events", get(build_events::follow_list))
        .route("/builds/{id}", get(builds::details))
        .route("/builds/{id}/derivations", get(builds::derivations))
        .route(
            "/builds/{id}/derivations/events",
            get(build_events::follow_derivations),
        )
        .route("/builds/{id}/events", get(build_events::follow))
        .route("/builds/{id}/logs/events", get(running_logs::follow))
        .route("/builds/{id}/logs/{derivation}", get(logs::read))
        .route("/builds/{id}/cancel", post(actions::cancel))
        .route("/builds/{id}/retry", post(actions::retry))
}
