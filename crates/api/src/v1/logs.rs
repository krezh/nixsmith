use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use futures::{StreamExt, stream};
use nixsmith_core::StorePath;
use nixsmith_logs::{LogError, LogReader};
use serde::Deserialize;

use super::log_events;
use super::viewer::Viewer;
use crate::error::ApiError;
use crate::state::ApiState;

/// The name of the evaluator's log.
pub const EVALUATION: &str = "evaluation";
/// The most lines of the end of a log. More is only sent as the whole log.
const MOST_LINES: usize = 1000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    #[serde(default)]
    follow: bool,
    /// Only this many lines, from the end.
    last: Option<usize>,
}

/// The log of a derivation, for whoever may see a build that needs it.
pub async fn read(
    State(state): State<ApiState>,
    viewer: Viewer,
    Path((build, name)): Path<(i64, String)>,
    Query(Options { follow, last }): Query<Options>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    viewer.build(&state, build).await?;
    let derivation: Option<StorePath> = match name.as_str() {
        EVALUATION => None,
        name => Some(name.parse().map_err(|_| ApiError::NotFound)?),
    };
    let found = state.database.find_log(build, derivation.as_ref()).await?;
    let found = found.ok_or(ApiError::NotFound)?;
    if follow {
        return Ok(log_events::follow(state, build, derivation, &headers));
    }
    let body = match found.id {
        Some(id) => {
            let reader = LogReader::new(state.database, state.storage, id, 0);
            match last {
                Some(lines) => end(reader, lines.min(MOST_LINES)).await?.into(),
                None => whole(reader).await?,
            }
        }
        None => Body::empty(),
    };
    // Builds decide what is in it, so no browser may take it for a page.
    let headers = [
        (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "no-cache"),
    ];
    Ok((headers, body).into_response())
}

/// Reads the whole log, but keeps only its last lines.
async fn end(mut reader: LogReader, lines: usize) -> Result<String, LogError> {
    let mut end = String::new();
    if lines == 0 {
        return Ok(end);
    }
    while let Some(text) = reader.read().await? {
        end.push_str(&text);
        let starts = end.trim_end_matches('\n').rmatch_indices('\n');
        if let Some((before, _)) = starts.take(lines).nth(lines.saturating_sub(1)) {
            end.drain(..=before);
        }
    }
    Ok(end)
}

async fn whole(mut reader: LogReader) -> Result<Body, LogError> {
    // Read before the answer starts, so that a problem with S3 is still an error.
    let first = reader.read().await?.unwrap_or_default();
    let rest = stream::try_unfold(reader, |mut reader| async move {
        let text = reader.read().await?;
        Ok::<_, LogError>(text.map(|text| (text, reader)))
    });
    Ok(Body::from_stream(
        stream::once(async { Ok(first) }).chain(rest),
    ))
}
