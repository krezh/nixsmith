use axum::Json;
use axum::extract::{Path, State};
use nixsmith_core::views::{BuildSummary, StartBuild};
use nixsmith_forge::{Commit, HostError};
use nixsmith_store::{RunningPods, WantedBranch, WantedBuild};
use tracing::info;

use super::viewer::Actor;
use crate::error::ApiError;
use crate::served_repo::ServedRepo;
use crate::state::ApiState;

/// Builds a branch or a commit, also if that failed before.
pub async fn start(
    State(state): State<ApiState>,
    actor: Actor,
    Json(StartBuild { repo, reference }): Json<StartBuild>,
) -> Result<Json<BuildSummary>, ApiError> {
    let served = state.repos.borrow().get(&repo).cloned();
    let served = served.ok_or(ApiError::NotFound)?;
    let known = state.database.branch_heads(served.id).await?;
    let found = find(&served, &reference).await;
    let (commit, default_branch, is_branch) = found.map_err(|error| match error {
        ApiError::GitAccess(error @ HostError::NotFound(_)) => {
            ApiError::BadRequest(error.to_string())
        }
        error => error,
    })?;
    let is_built = is_branch && served.wants(&default_branch, &reference);
    let wanted = WantedBuild {
        repo: served.id,
        commit: &commit.id,
        message: Some(&commit.message),
        branch: is_built.then(|| WantedBranch {
            name: &reference,
            known: known.get(&reference).map(String::as_str),
        }),
        started_by: &actor.name,
    };
    let build = state.database.start_build(&wanted).await?;
    let build = build.ok_or(ApiError::NotFound)?;
    info!(build, repo, reference, by = actor.name, "started by hand");
    summary(&state, build).await
}

/// Finds a branch, or a commit that is on one. The build will be trusted, and git hosts also find
/// commits that only exist in a fork. Returns the default branch too, and whether it is a branch.
async fn find(served: &ServedRepo, reference: &str) -> Result<(Commit, String, bool), ApiError> {
    let (host, repo) = (&served.host, &served.repo);
    let heads = host.heads(repo).await?;
    let branch = heads.branches.iter().find(|b| b.name == reference);
    if let Some(branch) = branch {
        let commit = host.resolve(repo, &branch.commit).await?;
        return Ok((commit, heads.default_branch, true));
    }
    let commit = host.resolve(repo, reference).await?;
    if !commit.id.starts_with(reference) {
        return Err(HostError::NotFound(format!("the branch or commit \"{reference}\"")).into());
    }
    let is_newest = heads.branches.iter().any(|b| b.commit == commit.id);
    let default_branch = heads.default_branch;
    if !is_newest && !host.is_on_branch(repo, &default_branch, &commit.id).await? {
        return Err(ApiError::BadRequest(format!(
            "the commit is not on {default_branch}, and not the newest one of another branch"
        )));
    }
    Ok((commit, default_branch, false))
}

pub async fn cancel(
    State(state): State<ApiState>,
    actor: Actor,
    Path(id): Path<i64>,
) -> Result<Json<BuildSummary>, ApiError> {
    let before = summary(&state, id).await?;
    if before.finished_at.is_some() {
        return Err(ApiError::Conflict("the build has already ended"));
    }
    let reason = format!("Cancelled by {}", actor.name);
    let database = &state.database;
    database
        .cancel_build(id, &reason, RunningPods::Stop)
        .await?;
    info!(build = id, by = actor.name, "cancelled by hand");
    summary(&state, id).await
}

pub async fn retry(
    State(state): State<ApiState>,
    actor: Actor,
    Path(id): Path<i64>,
) -> Result<Json<BuildSummary>, ApiError> {
    drop(summary(&state, id).await?);
    if !state.database.retry_build(id, &actor.name).await? {
        let problem = "only builds that failed or were cancelled can be tried again";
        return Err(ApiError::Conflict(problem));
    }
    info!(build = id, by = actor.name, "tried again by hand");
    summary(&state, id).await
}

async fn summary(state: &ApiState, id: i64) -> Result<Json<BuildSummary>, ApiError> {
    let build = state.database.build_summary(id, false).await?;
    build.map(Json).ok_or(ApiError::NotFound)
}
