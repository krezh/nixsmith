use axum::extract::{FromRequestParts, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::routing::{get, post};
use axum::{Json, Router};
use nixsmith_cache::read_recipes;
use nixsmith_core::{BuilderEvent, EventBatch, MemoryReport, StepDerivation};
use nixsmith_store::Work;

use crate::error::ApiError;
use crate::state::{ApiState, MemoryRequest};
use crate::worker::Pod;

/// What only builders use.
pub fn routes() -> Router<ApiState> {
    Router::new()
        .route("/step", get(derivations))
        .route("/step/recipes", get(recipes))
        .route("/step/events", post(events))
        .route("/step/memory", post(memory))
}

/// A pod that builds a step.
struct Builder {
    pod: Pod,
    step: i64,
}

impl FromRequestParts<ApiState> for Builder {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &ApiState) -> Result<Self, ApiError> {
        let pod = Pod::from_request_parts(parts, state).await?;
        match pod.attempt.work {
            Work::Step(step) => Ok(Self { pod, step }),
            Work::Evaluation(_) => Err(ApiError::NotFound),
        }
    }
}

/// What is not finished yet.
async fn derivations(
    State(state): State<ApiState>,
    builder: Builder,
) -> Result<Json<Vec<StepDerivation>>, ApiError> {
    Ok(Json(state.database.step_derivations(builder.step).await?))
}

/// Their `.drv` files, in the same kind of stream in which evaluators upload them.
async fn recipes(State(state): State<ApiState>, builder: Builder) -> Result<Vec<u8>, ApiError> {
    let readable = builder.pod.readable.scope_ids();
    let recipes = read_recipes(&state.database, &state.storage, builder.step, &readable);
    Ok(recipes.await?)
}

async fn events(
    State(state): State<ApiState>,
    builder: Builder,
    Json(batch): Json<EventBatch<BuilderEvent>>,
) -> Result<StatusCode, ApiError> {
    let database = &state.database;
    database
        .record_step(builder.pod.attempt.id, builder.step, &batch)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn memory(
    State(state): State<ApiState>,
    builder: Builder,
    Json(report): Json<MemoryReport>,
) -> Result<StatusCode, ApiError> {
    let MemoryReport {
        limit,
        used,
        needs_more,
    } = report;
    let attempt = builder.pod.attempt.id;
    let database = &state.database;
    database
        .record_memory(attempt, builder.step, limit, used)
        .await?;
    if needs_more {
        // If too many wait, this one is left out, and the pod asks again.
        let _ = state
            .memory_requests
            .try_send(MemoryRequest { attempt, limit });
    }
    Ok(StatusCode::NO_CONTENT)
}
