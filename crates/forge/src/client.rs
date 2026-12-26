use std::time::{Duration, UNIX_EPOCH};

use nixsmith_core::{CommitStatus, shorten_reason};
use reqwest::header::HeaderMap;
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::HostError;

/// For one request, so that a host that hangs does not hold up the others for long.
const TIMEOUT: Duration = Duration::from_secs(30);
/// For a host that wants fewer requests but does not say until when.
const DEFAULT_WAIT: Duration = Duration::from_secs(60);
const MIN_WAIT: Duration = Duration::from_secs(1);
/// GitHub counts per hour.
const MAX_WAIT: Duration = Duration::from_secs(60 * 60);

/// GitHub refuses requests without a name.
pub fn client() -> Result<Client, reqwest::Error> {
    Client::builder()
        .user_agent("nixsmith")
        .timeout(TIMEOUT)
        .build()
}

/// Sends a request and reads its answer. `what` is for the message if it is not found.
pub async fn read<T: DeserializeOwned>(
    request: RequestBuilder,
    what: impl Into<String>,
) -> Result<T, HostError> {
    Ok(send(request, what).await?.json().await?)
}

/// How every git host wants a status.
pub fn status_body(status: &CommitStatus) -> Value {
    json!({
        "context": status.context(),
        "state": status.state,
        "description": status.description,
        "target_url": status.url,
    })
}

pub fn or_nothing<T>(answer: Result<T, HostError>) -> Result<Option<T>, HostError> {
    match answer {
        Err(HostError::NotFound(_)) => Ok(None),
        answer => answer.map(Some),
    }
}

pub async fn send(
    request: RequestBuilder,
    what: impl Into<String>,
) -> Result<reqwest::Response, HostError> {
    let answer = request.send().await?;
    let status = answer.status();
    if status.is_success() {
        return Ok(answer);
    }
    if let Some(wait) = requested_wait(status, answer.headers()) {
        return Err(HostError::Busy(wait));
    }
    Err(match status {
        StatusCode::UNAUTHORIZED => HostError::BadCredentials,
        StatusCode::NOT_FOUND => HostError::NotFound(what.into()),
        status => HostError::Refused {
            status,
            message: message(&answer.text().await.unwrap_or_default()),
        },
    })
}

/// GitHub also uses 403 for this, and then says in a header how long to wait, or that nothing is
/// left until some time.
fn requested_wait(status: StatusCode, headers: &HeaderMap) -> Option<Duration> {
    if ![StatusCode::TOO_MANY_REQUESTS, StatusCode::FORBIDDEN].contains(&status) {
        return None;
    }
    let number = |name| headers.get(name)?.to_str().ok()?.parse::<u64>().ok();
    let until_reset = || {
        let reset = Duration::from_secs(number("x-ratelimit-reset")?);
        let is_used_up = number("x-ratelimit-remaining") == Some(0);
        let now = UNIX_EPOCH.elapsed().ok()?;
        is_used_up.then(|| reset.saturating_sub(now))
    };
    let wait = number("retry-after").map(Duration::from_secs);
    let wait = wait.or_else(until_reset);
    let wait = wait.or((status == StatusCode::TOO_MANY_REQUESTS).then_some(DEFAULT_WAIT));
    wait.map(|wait| wait.clamp(MIN_WAIT, MAX_WAIT))
}

fn message(body: &str) -> String {
    #[derive(Deserialize)]
    struct Problem {
        message: String,
    }
    let problem: Result<Problem, _> = serde_json::from_str(body);
    shorten_reason(&problem.map_or_else(|_| body.into(), |problem| problem.message))
}
