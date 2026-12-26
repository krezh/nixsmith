use axum::Json;
use axum::extract::{Path, Query, State};
use nixsmith_core::views::{BuildDetails, BuildPage, BuildState, DerivationDetails};
use nixsmith_store::BuildFilter;
use serde::Deserialize;
use serde::de::value::{Error, StrDeserializer};

use super::viewer::Viewer;
use crate::error::ApiError;
use crate::state::ApiState;

const DEFAULT_PAGE: u16 = 30;
const MAX_PAGE: u16 = 100;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    repo: Option<String>,
    branch: Option<String>,
    pull_request: Option<i64>,
    /// One or several, with commas between them.
    state: Option<String>,
    search: Option<String>,
    before: Option<i64>,
    limit: Option<u16>,
}

pub async fn list(
    State(state): State<ApiState>,
    viewer: Viewer,
    Query(filter): Query<Filter>,
) -> Result<Json<BuildPage>, ApiError> {
    let (filter, limit) = filter.read(&viewer)?;
    Ok(Json(state.database.list_builds(&filter, limit).await?))
}

impl Filter {
    /// Also returns how many builds to list.
    pub fn read(self, viewer: &Viewer) -> Result<(BuildFilter, u16), ApiError> {
        let states = self.state.unwrap_or_default();
        let states = states.split(',').filter(|state| !state.is_empty());
        let filter = BuildFilter {
            only_public: viewer.only_public(),
            repo: self.repo,
            branch: self.branch,
            pull_request: self.pull_request,
            states: states.map(build_state).collect::<Result<_, _>>()?,
            search: self.search.filter(|search| !search.is_empty()),
            before: self.before,
        };
        let limit = self.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
        Ok((filter, limit))
    }
}

fn build_state(name: &str) -> Result<BuildState, ApiError> {
    let name: StrDeserializer<'_, Error> = StrDeserializer::new(name);
    BuildState::deserialize(name).map_err(|error| ApiError::BadRequest(error.to_string()))
}

pub async fn details(
    State(state): State<ApiState>,
    viewer: Viewer,
    Path(id): Path<i64>,
) -> Result<Json<BuildDetails>, ApiError> {
    load(&state, &viewer, id).await.map(Json)
}

pub async fn load(state: &ApiState, viewer: &Viewer, id: i64) -> Result<BuildDetails, ApiError> {
    let build = viewer.build(state, id).await?;
    let work = state.database.build_work(id).await?;
    Ok(work.details(build)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfOutput {
    pub output: Option<String>,
}

/// What is built for an output, or for the whole build. Each has its own log.
pub async fn derivations(
    State(state): State<ApiState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Query(OfOutput { output }): Query<OfOutput>,
) -> Result<Json<Vec<DerivationDetails>>, ApiError> {
    let derivations = load_derivations(&state, &viewer, id, output.as_deref());
    derivations.await.map(Json)
}

pub async fn load_derivations(
    state: &ApiState,
    viewer: &Viewer,
    id: i64,
    output: Option<&str>,
) -> Result<Vec<DerivationDetails>, ApiError> {
    viewer.build(state, id).await?;
    let work = state.database.build_work(id).await?;
    work.derivations(output)?.ok_or(ApiError::NotFound)
}
