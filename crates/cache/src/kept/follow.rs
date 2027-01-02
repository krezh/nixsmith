use std::collections::VecDeque;

use futures::{Stream, stream};
use nixsmith_store::{ChunkId, DownloadProgress, KeptPackage};
use tokio::sync::watch;
use tokio::time::sleep;

use super::{KeepError, Keeper, download};

/// Someone who wants a package.
struct Follower {
    keeper: Keeper,
    package: KeptPackage,
    news: watch::Receiver<()>,
    /// Chunks that are stored and were not passed on.
    ready: VecDeque<ChunkId>,
    /// How many chunks were found so far. The same contents always have the same chunks, so this
    /// also holds if another server starts again.
    position: usize,
    is_complete: bool,
}

/// The chunks of a package in their order, each once it is stored.
pub fn follow(
    keeper: Keeper,
    package: KeptPackage,
) -> impl Stream<Item = Result<ChunkId, KeepError>> + Send + 'static {
    let follower = Follower {
        news: keeper.news.follow(package.id),
        keeper,
        package,
        ready: VecDeque::new(),
        position: 0,
        is_complete: false,
    };
    stream::try_unfold(follower, |mut follower| async move {
        let chunk = follower.next().await?;
        Ok(chunk.map(|chunk| (chunk, follower)))
    })
}

impl Follower {
    async fn next(&mut self) -> Result<Option<ChunkId>, KeepError> {
        while self.ready.is_empty() && !self.is_complete {
            self.look().await?;
        }
        Ok(self.ready.pop_front())
    }

    async fn look(&mut self) -> Result<(), KeepError> {
        // Everything that happens after this is noticed.
        self.news.borrow_and_update();
        let database = &self.keeper.database;
        let progress = database.download_progress(self.package.id, self.position);
        match progress.await? {
            DownloadProgress::Kept(object) => {
                let chunks = database.object_chunks(object).await?;
                self.ready.extend(chunks.into_iter().skip(self.position));
                self.is_complete = true;
            }
            DownloadProgress::Running { chunks, .. } if !chunks.is_empty() => {
                self.position += chunks.len();
                self.ready.extend(chunks);
            }
            DownloadProgress::Running { ends_in, .. } if !ends_in.is_zero() => {
                tokio::select! {
                    _ = self.news.changed() => {}
                    () = sleep(ends_in) => {}
                }
            }
            DownloadProgress::Running { .. } | DownloadProgress::Waiting => self.start().await?,
            DownloadProgress::Forgotten => return Err(KeepError::Failed),
        }
        Ok(())
    }

    /// Starts the download, unless someone else does so first.
    async fn start(&mut self) -> Result<(), KeepError> {
        let slots = self.keeper.slots.clone();
        let slot = tokio::select! {
            slot = slots.acquire_owned() => slot,
            _ = self.news.changed() => return Ok(()),
        };
        let started = self.keeper.database.begin_download(self.package.id).await?;
        if let Some(id) = started {
            let (keeper, package) = (self.keeper.clone(), self.package.package.clone());
            // Goes on without this follower, because others may want it too.
            tokio::spawn(async move {
                download::run(&keeper, &package, id).await;
                drop(slot);
            });
        }
        Ok(())
    }
}
