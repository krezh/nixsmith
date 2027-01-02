use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures::{Stream, TryStreamExt};
use nixsmith_store::{Database, KeptPackage, NewPackage, ObjectStorage};
use tokio::sync::Semaphore;
use tokio::time::sleep;
use tracing::warn;
use uuid::Uuid;

use super::KeepError;
use super::follow::follow;
use super::news::News;
use super::source::{can_decompress, file_url};
use crate::{Upstream, UpstreamClient, UpstreamError};

/// How many files one server downloads at the same time. Each needs up to 32 MiB of memory.
const PARALLEL_DOWNLOADS: usize = 32;
/// How many chunks are fetched ahead of the client.
const CHUNKS_AHEAD: usize = 4;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an upstream cache may send nothing.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
const RECONNECT: Duration = Duration::from_secs(1);

/// Gets packages from upstream caches, each only once, and keeps them in S3. Several servers share
/// their downloads.
#[derive(Clone, Debug)]
pub struct Keeper {
    pub(super) database: Database,
    pub(super) storage: ObjectStorage,
    pub(super) http: reqwest::Client,
    pub(super) news: News,
    pub(super) slots: Arc<Semaphore>,
    upstream_client: UpstreamClient,
}

impl Keeper {
    pub fn new(
        database: Database,
        storage: ObjectStorage,
        upstream_client: UpstreamClient,
    ) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()?;
        Ok(Self {
            database,
            storage,
            http,
            news: News::default(),
            slots: Arc::new(Semaphore::new(PARALLEL_DOWNLOADS)),
            upstream_client,
        })
    }

    /// Passes on what happens to downloads, also those of other servers. Has to run for `read` to
    /// work, and never ends.
    pub async fn listen(&self) {
        loop {
            if let Err(error) = self.follow_changes().await {
                warn!(%error, "cannot follow downloads in the database, retrying");
            }
            sleep(RECONNECT).await;
        }
    }

    async fn follow_changes(&self) -> Result<(), nixsmith_store::Error> {
        let mut changes = self.database.download_changes().await?;
        // Whatever happened before this was missed.
        self.news.tell(None);
        loop {
            self.news.tell(changes.next().await?);
        }
    }

    /// Finds the package with this hash in the first of the upstream caches that has it. Nothing
    /// if none of them does, or if its file cannot be kept.
    pub async fn find(
        &self,
        upstreams: &[Upstream],
        hash: &str,
    ) -> Result<Option<KeptPackage>, UpstreamError> {
        let ids: Vec<String> = upstreams.iter().map(Upstream::id).collect();
        let mut known = self.database.find_kept_packages(&ids, hash).await?;
        let place = |found: &KeptPackage| ids.iter().position(|id| *id == found.package.upstream);
        known.sort_by_key(|found| (found.file.is_none(), place(found)));
        if let Some(found) = known.into_iter().next() {
            return Ok(Some(found));
        }
        for (upstream, id) in upstreams.iter().zip(ids) {
            let Some(answer) = self.upstream_client.nar_info(upstream, hash).await? else {
                continue;
            };
            let compression = answer.compression().to_owned();
            let Some(url) = file_url(upstream, &answer) else {
                return Ok(None);
            };
            if !can_decompress(&compression) {
                return Ok(None);
            }
            let package = NewPackage {
                upstream: id,
                info: answer.info,
                signatures: answer.signatures,
                file_url: url.into(),
                compression,
            };
            let id = self.database.add_kept_package(&package).await?;
            return Ok(Some(KeptPackage {
                id,
                package,
                file: None,
            }));
        }
        Ok(None)
    }

    /// Nothing if it is from another upstream cache than these.
    pub async fn package(
        &self,
        upstreams: &[Upstream],
        id: Uuid,
    ) -> Result<Option<KeptPackage>, nixsmith_store::Error> {
        let ids: Vec<String> = upstreams.iter().map(Upstream::id).collect();
        self.database.kept_package(&ids, id).await
    }

    /// The NAR as one valid zstd file. Downloads it if nobody has yet, and then returns each part
    /// once it is stored. Fails at the end if the contents are not the signed ones.
    pub fn read(
        &self,
        package: KeptPackage,
    ) -> impl Stream<Item = Result<Bytes, KeepError>> + Send + 'static {
        let storage = self.storage.clone();
        follow(self.clone(), package)
            .map_ok(move |chunk| {
                let storage = storage.clone();
                async move { Ok(storage.read_chunk(chunk).await?) }
            })
            .try_buffered(CHUNKS_AHEAD)
    }
}
