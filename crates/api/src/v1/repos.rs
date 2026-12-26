use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::response::Response;
use nixsmith_core::views::RepoList;
use nixsmith_store::Change;

use super::live::events;
use super::page_events::{self, Page};
use super::viewer::Viewer;
use crate::error::ApiError;
use crate::state::ApiState;

pub async fn list(
    State(state): State<ApiState>,
    viewer: Viewer,
) -> Result<Json<RepoList>, ApiError> {
    load(&state, &viewer).await.map(Json)
}

pub async fn follow(State(state): State<ApiState>, viewer: Viewer) -> Response {
    let changes = state.changes.clone();
    let shared = Arc::new((state, viewer));
    let page = Page {
        matters: |change| matches!(change, Change::Builds | Change::Settings | Change::Checks),
        together: Duration::from_secs(2),
        load: move || {
            let shared = shared.clone();
            async move { load(&shared.0, &shared.1).await }
        },
    };
    events(page_events::follow(&changes, page))
}

async fn load(state: &ApiState, viewer: &Viewer) -> Result<RepoList, ApiError> {
    let database = &state.database;
    let mut repos = database.list_repos(viewer.only_public()).await?;
    let activity = match viewer.only_public() {
        true => None,
        false => Some(database.activity(state.max_pods).await?),
    };
    let served = state.repos.borrow();
    for repo in &mut repos {
        if let Some(served) = served.get(&repo.name) {
            repo.host = Some(served.host.product().into());
            repo.url = Some(format!("{}/{}", served.host.url(), served.repo));
            repo.branches.clone_from(&served.branches);
        }
    }
    Ok(RepoList { repos, activity })
}
