use std::collections::{BTreeSet, HashSet};

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use nixsmith_cache::{receive_bundle, receive_derivations};
use nixsmith_core::{EventBatch, Needed, StorePath, WorkerEvent};
use nixsmith_forge::GitAccess;
use nixsmith_store::{DerivationId, Work};
use serde::Deserialize;

use crate::error::ApiError;
use crate::git::{self, SERVICE};
use crate::state::ApiState;
use crate::worker::Pod;

/// Enough for the names of a few hundred thousand derivations.
pub const MAX_LIST: usize = 32 * 1024 * 1024;

/// What only evaluators use.
pub fn routes() -> Router<ApiState> {
    let no_limit = DefaultBodyLimit::disable();
    let list_limit = DefaultBodyLimit::max(MAX_LIST);
    Router::new()
        .route(
            "/derivations/missing",
            post(missing_derivations).layer(list_limit),
        )
        .route("/derivations", put(upload_derivations).layer(no_limit))
        .route(
            "/derivations/files",
            put(upload_derivation_files).layer(no_limit),
        )
        .route("/needed", get(needed))
        .route("/events", post(events))
        .route("/git/repo.git/info/refs", get(git_refs))
        .route(
            "/git/repo.git/git-upload-pack",
            post(git_upload_pack).layer(no_limit),
        )
}

/// A pod that evaluates a build.
struct Evaluator {
    pod: Pod,
    build: i64,
}

impl FromRequestParts<ApiState> for Evaluator {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &ApiState) -> Result<Self, ApiError> {
        let pod = Pod::from_request_parts(parts, state).await?;
        match pod.attempt.work {
            Work::Evaluation(build) => Ok(Self { pod, build }),
            Work::Step(_) => Err(ApiError::NotFound),
        }
    }
}

async fn missing_derivations(
    State(state): State<ApiState>,
    evaluator: Evaluator,
    Json(paths): Json<Vec<StorePath>>,
) -> Result<Json<Vec<StorePath>>, ApiError> {
    let scopes = evaluator.pod.readable.scope_ids();
    let missing = state.database.missing_derivations(&scopes, &paths).await?;
    Ok(Json(missing))
}

async fn upload_derivations(
    State(state): State<ApiState>,
    evaluator: Evaluator,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let Pod { attempt, readable } = evaluator.pod;
    let body = body.into_data_stream();
    receive_derivations(&state.database, attempt.scope, &readable.scope_ids(), body).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn upload_derivation_files(
    State(state): State<ApiState>,
    evaluator: Evaluator,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let Pod { attempt, readable } = evaluator.pod;
    receive_bundle(
        &state.database,
        &state.storage,
        attempt.scope,
        &readable.scope_ids(),
        body.into_data_stream(),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What building this build's outputs takes. Nothing is needed for what is in a cache already.
async fn needed(
    State(state): State<ApiState>,
    evaluator: Evaluator,
) -> Result<Json<Needed>, ApiError> {
    let scopes = evaluator.pod.readable.scope_ids();
    let cache = &evaluator.pod.readable.cache;
    let upstreams = &cache.all_upstreams(&state.database).await?;
    let wanted = state.database.wanted_derivations(evaluator.build).await?;
    let missing = state.finder.find(&scopes, upstreams, &wanted).await?;
    let ids: Vec<DerivationId> = missing.keys().copied().collect();
    let without_bundle = state.database.without_bundle(&scopes, &ids).await?;
    let without_bundle: HashSet<DerivationId> = without_bundle.into_iter().collect();

    let (mut derivations, mut sources) = (Vec::new(), BTreeSet::new());
    for (id, node) in missing {
        if without_bundle.contains(&id) {
            derivations.push(node.path);
        }
        sources.extend(node.sources);
    }
    let sources = sources.into_iter().collect();
    let absent = state.finder.absent(&scopes, upstreams, sources).await?;
    let mut sources: Vec<StorePath> = absent.into_iter().collect();
    derivations.sort_unstable();
    sources.sort_unstable();
    Ok(Json(Needed {
        derivations,
        sources,
    }))
}

async fn events(
    State(state): State<ApiState>,
    evaluator: Evaluator,
    Json(mut batch): Json<EventBatch>,
) -> Result<StatusCode, ApiError> {
    let Evaluator { pod, build } = evaluator;
    // Its own caches are no upstreams, since clean-up would not know that they are relied on.
    let own = format!("{}/cache/", state.public_url);
    for event in &mut batch.events {
        if let WorkerEvent::CachesNamed { urls, .. } = event {
            urls.retain(|url| !url.starts_with(&own));
        }
    }
    let scopes = pod.readable.scope_ids();
    let database = &state.database;
    database
        .record_evaluation(pod.attempt.id, build, &scopes, &batch)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Service {
    service: String,
}

async fn git_refs(
    State(state): State<ApiState>,
    evaluator: Evaluator,
    Query(Service { service }): Query<Service>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if service != SERVICE {
        return Err(ApiError::NotFound);
    }
    let source = git_access(&state, &evaluator).await?;
    git::refs(&state, &source, &headers).await
}

async fn git_upload_pack(
    State(state): State<ApiState>,
    evaluator: Evaluator,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let source = git_access(&state, &evaluator).await?;
    git::upload_pack(&state, &source, &headers, body).await
}

async fn git_access(state: &ApiState, evaluator: &Evaluator) -> Result<GitAccess, ApiError> {
    let repo = evaluator.pod.attempt.repo.ok_or(ApiError::NotFound)?;
    // The name of a resource can stand for another repo by now.
    let served = state
        .repos
        .borrow()
        .values()
        .find(|r| r.id == repo)
        .cloned();
    let served = served.ok_or(ApiError::NotFound)?;
    Ok(served.host.git_access(&served.repo).await?)
}
