use std::collections::{HashMap, HashSet};
use std::time::Duration;

use futures::{StreamExt, TryStreamExt, stream};
use nixsmith_core::{PathInfo, StorePath};
use nixsmith_store::{Database, UpstreamAnswer};
use reqwest::StatusCode;

use crate::{InvalidNarInfo, NarInfo, PublicKey};

const PARALLEL_REQUESTS: usize = 32;
const TIMEOUT: Duration = Duration::from_secs(30);

/// A cache whose contents are used and not stored again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    pub url: String,
    pub public_keys: Vec<PublicKey>,
}

impl Upstream {
    /// What its answers are remembered under. They depend on the keys, because a path that none
    /// of them signed counts as missing.
    pub(crate) fn id(&self) -> String {
        let mut keys: Vec<String> = self.public_keys.iter().map(ToString::to_string).collect();
        keys.sort_unstable();
        keys.dedup();
        format!("{} {}", self.url, keys.join(" "))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UpstreamError {
    #[error("the upstream cache {upstream} did not answer")]
    Request {
        upstream: String,
        source: reqwest::Error,
    },
    #[error("the upstream cache {upstream} gave an unusable answer for {hash}")]
    Answer {
        upstream: String,
        hash: String,
        source: InvalidNarInfo,
    },
    #[error(transparent)]
    Database(#[from] nixsmith_store::Error),
}

/// Earlier answers about some paths. Those in neither set have to be looked up.
struct Answers {
    /// At least one of the upstream caches has them.
    present: HashSet<StorePath>,
    /// None of them has these.
    absent: HashSet<StorePath>,
}

/// Asks upstream caches for paths, and remembers their answers.
#[derive(Clone, Debug)]
pub struct UpstreamClient {
    http: reqwest::Client,
    database: Database,
}

impl UpstreamClient {
    pub fn new(database: Database) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder().timeout(TIMEOUT).build()?;
        Ok(Self { http, database })
    }

    /// Returns the paths that no upstream cache has. For the others, stores the size and
    /// references of everything they need, which comparing revisions relies on.
    pub async fn record_closure(
        &self,
        upstreams: &[Upstream],
        paths: Vec<StorePath>,
    ) -> Result<Vec<StorePath>, UpstreamError> {
        if upstreams.is_empty() || paths.is_empty() {
            return Ok(paths);
        }
        let mut found: Vec<PathInfo> = Vec::new();
        let mut answers: Vec<UpstreamAnswer> = Vec::new();
        let mut missing: Vec<StorePath> = Vec::new();
        let mut seen: HashSet<StorePath> = paths.iter().cloned().collect();

        let mut wanted = self.unanswered(upstreams, paths, &mut missing).await?;
        while !wanted.is_empty() {
            let looked_up: Vec<(StorePath, Option<PathInfo>, Vec<UpstreamAnswer>)> =
                stream::iter(wanted)
                    .map(|path| self.look_up(upstreams, path))
                    .buffer_unordered(PARALLEL_REQUESTS)
                    .try_collect()
                    .await?;
            let mut next = Vec::new();
            for (path, info, new_answers) in looked_up {
                answers.extend(new_answers);
                match info {
                    Some(info) => {
                        next.extend(info.references.iter().cloned());
                        found.push(info);
                    }
                    None => missing.push(path),
                }
            }
            next.retain(|path| seen.insert(path.clone()));
            wanted = self.unanswered(upstreams, next, &mut missing).await?;
        }

        if !missing.is_empty() {
            // Without everything it needs, nothing found may count as known.
            found.clear();
            answers.retain(|answer| !answer.is_present);
        }
        self.database.save_upstream(&answers, &found).await?;
        Ok(missing)
    }

    /// Returns the paths that no upstream cache has, without looking at what the others need.
    pub async fn missing(
        &self,
        upstreams: &[Upstream],
        mut paths: Vec<StorePath>,
    ) -> Result<Vec<StorePath>, UpstreamError> {
        if upstreams.is_empty() || paths.is_empty() {
            return Ok(paths);
        }
        let Answers { present, absent } = self.answers(upstreams, &paths).await?;
        paths.retain(|path| !present.contains(path));
        let (mut missing, unknown): (Vec<_>, Vec<_>) =
            paths.into_iter().partition(|path| absent.contains(path));

        let looked_up: Vec<(StorePath, Option<PathInfo>, Vec<UpstreamAnswer>)> =
            stream::iter(unknown)
                .map(|path| self.look_up(upstreams, path))
                .buffer_unordered(PARALLEL_REQUESTS)
                .try_collect()
                .await?;
        let mut answers = Vec::new();
        for (path, info, new_answers) in looked_up {
            answers.extend(new_answers);
            if info.is_none() {
                missing.push(path);
            }
        }
        self.database.save_upstream(&answers, &[]).await?;
        Ok(missing)
    }

    /// Leaves out what earlier answers settle.
    async fn unanswered(
        &self,
        upstreams: &[Upstream],
        mut paths: Vec<StorePath>,
        missing: &mut Vec<StorePath>,
    ) -> Result<Vec<StorePath>, UpstreamError> {
        let Answers { present, absent } = self.answers(upstreams, &paths).await?;
        let known = self.database.known_upstream_paths(&paths).await?;
        paths.retain(|path| {
            if absent.contains(path) {
                missing.push(path.clone());
                return false;
            }
            !(known.contains(path) && present.contains(path))
        });
        Ok(paths)
    }

    /// What these upstream caches said earlier.
    async fn answers(
        &self,
        upstreams: &[Upstream],
        paths: &[StorePath],
    ) -> Result<Answers, UpstreamError> {
        let ids: HashSet<String> = upstreams.iter().map(Upstream::id).collect();
        let wanted: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut present = HashSet::new();
        let mut counts: HashMap<StorePath, usize> = HashMap::new();
        for answer in self.database.upstream_answers(&wanted, paths).await? {
            if answer.is_present {
                present.insert(answer.path);
            } else {
                *counts.entry(answer.path).or_default() += 1;
            }
        }
        let absent = counts.into_iter().filter(|(_, count)| *count == ids.len());
        Ok(Answers {
            present,
            absent: absent.map(|(path, _)| path).collect(),
        })
    }

    /// Asks the upstream caches in order, until one has the path.
    async fn look_up(
        &self,
        upstreams: &[Upstream],
        path: StorePath,
    ) -> Result<(StorePath, Option<PathInfo>, Vec<UpstreamAnswer>), UpstreamError> {
        let mut answers = Vec::new();
        for upstream in upstreams {
            let info = self.ask(upstream, &path).await?;
            answers.push(UpstreamAnswer {
                upstream: upstream.id(),
                path: path.clone(),
                is_present: info.is_some(),
            });
            if info.is_some() {
                return Ok((path, info, answers));
            }
        }
        Ok((path, None, answers))
    }

    async fn ask(
        &self,
        upstream: &Upstream,
        path: &StorePath,
    ) -> Result<Option<PathInfo>, UpstreamError> {
        let answer = self.nar_info(upstream, path.hash()).await?;
        Ok(answer
            .map(|answer| answer.info)
            .filter(|info| info.path == *path))
    }

    /// A path without a signature by one of the upstream's keys counts as missing, since
    /// machines would refuse it.
    pub(crate) async fn nar_info(
        &self,
        upstream: &Upstream,
        hash: &str,
    ) -> Result<Option<NarInfo>, UpstreamError> {
        let request_error = |source| UpstreamError::Request {
            upstream: upstream.url.clone(),
            source,
        };
        let url = format!("{}/{hash}.narinfo", upstream.url.trim_end_matches('/'));
        let response = self.http.get(url).send().await.map_err(request_error)?;
        // Caches in S3 answer 403 for missing files if they may not be listed.
        if matches!(
            response.status(),
            StatusCode::NOT_FOUND | StatusCode::FORBIDDEN
        ) {
            return Ok(None);
        }
        let response = response.error_for_status().map_err(request_error)?;
        let text = response.text().await.map_err(request_error)?;
        let answer: NarInfo = text.parse().map_err(|source| UpstreamError::Answer {
            upstream: upstream.url.clone(),
            hash: hash.into(),
            source,
        })?;
        let trusted = answer.info.path.hash() == hash
            && upstream.public_keys.iter().any(|key| {
                let mut signatures = answer.signatures.iter();
                signatures.any(|signature| key.verifies(&answer.info, signature))
            });
        Ok(trusted.then_some(answer))
    }
}
