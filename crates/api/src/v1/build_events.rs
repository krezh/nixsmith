use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use nixsmith_store::Change;

use super::builds::{self, Filter, OfOutput};
use super::live::events;
use super::page_events::{self, Page};
use super::viewer::Viewer;
use crate::error::ApiError;
use crate::state::ApiState;

/// The builds of a filter.
pub async fn follow_list(
    State(state): State<ApiState>,
    viewer: Viewer,
    Query(filter): Query<Filter>,
) -> Result<Response, ApiError> {
    let changes = state.changes.clone();
    let (filter, limit) = filter.read(&viewer)?;
    let shared = Arc::new((state, filter));
    let page = Page {
        matters: |change| change == Change::Builds,
        together: Duration::from_secs(2),
        load: move || {
            let shared = shared.clone();
            async move { Ok(shared.0.database.list_builds(&shared.1, limit).await?) }
        },
    };
    Ok(events(page_events::follow(&changes, page)))
}

/// A whole build.
pub async fn follow(
    State(state): State<ApiState>,
    viewer: Viewer,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    viewer.build(&state, id).await?;
    let changes = state.changes.clone();
    let shared = Arc::new((state, viewer));
    let page = Page {
        matters: |change| matches!(change, Change::Builds | Change::Memory),
        together: Duration::from_secs(1),
        load: move || {
            let shared = shared.clone();
            async move { builds::load(&shared.0, &shared.1, id).await }
        },
    };
    Ok(events(page_events::follow(&changes, page)))
}

/// What is built for an output, or for the whole build.
pub async fn follow_derivations(
    State(state): State<ApiState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Query(OfOutput { output }): Query<OfOutput>,
) -> Result<Response, ApiError> {
    viewer.build(&state, id).await?;
    let changes = state.changes.clone();
    let shared = Arc::new((state, viewer, output));
    let page = Page {
        matters: |change| change == Change::Builds,
        together: Duration::from_secs(1),
        load: move || {
            let shared = shared.clone();
            async move {
                let (state, viewer, output) = &*shared;
                builds::load_derivations(state, viewer, id, output.as_deref()).await
            }
        },
    };
    Ok(events(page_events::follow(&changes, page)))
}
