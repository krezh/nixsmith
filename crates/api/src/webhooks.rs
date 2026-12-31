use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use nixsmith_forge::{
    Delivery, PullRequestEvent, Push, delivery_id, has_signature, is_signed, read_delivery,
};
use nixsmith_store::{BranchPush, PushResult};

use crate::error::ApiError;
use crate::pull_requests::sync_pull_request;
use crate::served_repo::ServedRepo;
use crate::state::ApiState;

/// The most that GitHub sends.
const MAX_BODY: usize = 25 * 1024 * 1024;
/// By then, a push that is still on its way has arrived, and git hosts show the newest commit.
const UNCLEAR_WAIT: Duration = Duration::from_secs(70);

/// Where git hosts send their events. Every repo has its own address and secret.
pub fn routes() -> Router<ApiState> {
    Router::new().route("/{git_host}/{repo}", post(receive))
}

async fn receive(
    State(state): State<ApiState>,
    Path((git_host, repo)): Path<(String, i64)>,
    headers: HeaderMap,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let (state, git_host, headers) = (&state, git_host.as_str(), &headers);
    let served = {
        let repos = state.repos.borrow();
        let mut repos = repos.values();
        let served = repos.find(|served| served.git_host == git_host && served.id == repo);
        served.cloned().ok_or(ApiError::NotFound)?
    };
    if !has_signature(headers) {
        return Err(ApiError::BadSignature);
    }
    // While it is rotated, the host may use the old secret or already the new one.
    let mut rotations = vec![served.webhook_rotation];
    if let Some(webhook) = state.database.webhook(git_host, repo).await? {
        rotations.push(webhook.rotation);
        rotations.extend(webhook.previous_rotation);
    }
    let secrets: Vec<_> = rotations
        .into_iter()
        .map(|rotation| {
            let host_url = served.host.url();
            state.webhook_key.secret(git_host, host_url, repo, rotation)
        })
        .collect();
    let body = to_bytes(body, MAX_BODY).await;
    let body = body.map_err(|error| ApiError::BadRequest(error.to_string()))?;
    if !is_signed(&secrets, headers, &body) {
        return Err(ApiError::BadSignature);
    }

    let delivery = read_delivery(headers, &body);
    let delivery = delivery.map_err(|error| ApiError::BadRequest(error.to_string()))?;
    let (about, default_branch) = match &delivery {
        Delivery::Push(push) => (&push.repo, &push.default_branch),
        Delivery::PullRequest(event) => (&event.repo, &event.default_branch),
        Delivery::Other => return Ok(StatusCode::NO_CONTENT),
    };
    if !served.repo.is_same(about) {
        return Err(ApiError::BadRequest(format!(
            "this webhook is for {}, not for {about}",
            served.repo
        )));
    }
    let served = &served;
    let database = &state.database;
    database
        .save_default_branch(served.id, default_branch)
        .await?;
    match &delivery {
        Delivery::Push(push) => {
            receive_push(state, served, git_host, delivery_id(headers), push).await
        }
        Delivery::PullRequest(event) => receive_pull_request(state, served, event).await,
        Delivery::Other => Ok(StatusCode::NO_CONTENT),
    }
}

/// Safe to repeat, so it does not matter if the host sends the same event again.
async fn receive_pull_request(
    state: &ApiState,
    served: &ServedRepo,
    event: &PullRequestEvent,
) -> Result<StatusCode, ApiError> {
    if !served.pull_requests.enabled {
        return Ok(StatusCode::NO_CONTENT);
    }
    let result = sync_pull_request(&state.database, served, event).await;
    // Without an answer from the host, it is asked again as well.
    if !matches!(result, Ok(true)) {
        let database = &state.database;
        database.check_repo_in(served.id, UNCLEAR_WAIT).await?;
    }
    result?;
    Ok(StatusCode::ACCEPTED)
}

async fn receive_push(
    state: &ApiState,
    served: &ServedRepo,
    git_host: &str,
    delivery: Option<&str>,
    push: &Push,
) -> Result<StatusCode, ApiError> {
    if !served.wants(&push.default_branch, &push.branch) {
        return Ok(StatusCode::NO_CONTENT);
    }
    let push = BranchPush {
        git_host,
        delivery,
        repo: served.id,
        branch: &push.branch,
        before: push.before.as_deref(),
        commit: push.commit.as_deref(),
        message: push.message.as_deref(),
        author: push.author.as_deref(),
    };
    match state.database.record_push(&push).await? {
        PushResult::Known => Ok(StatusCode::NO_CONTENT),
        PushResult::Recorded => Ok(StatusCode::ACCEPTED),
        PushResult::Unclear => {
            state
                .database
                .check_repo_in(served.id, UNCLEAR_WAIT)
                .await?;
            Ok(StatusCode::ACCEPTED)
        }
    }
}
