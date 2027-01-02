use std::io;
use std::time::Duration;

use futures::{TryStreamExt, pin_mut};
use nixsmith_store::{ChunkId, DownloadId, NewPackage};
use tokio::io::{AsyncReadExt, BufReader};
use tokio::time::sleep;
use tokio_util::io::StreamReader;
use tracing::warn;

use super::source::decompress;
use super::{KeepError, Keeper};
use crate::UploadError;
use crate::upload::{NarMeter, chunker, store_chunks};

/// How often to say that the download still runs. Has to be well below the time after which
/// another server starts again.
const RENEWAL: Duration = Duration::from_secs(20);
/// How many chunks are recorded at once, if that many are ready.
const BATCH: usize = 16;
/// How every NAR starts.
const START: &[u8] = b"\x0d\0\0\0\0\0\0\0nix-archive-1\0\0\0";

/// Downloads a package. Whoever wants it reads the outcome from the database.
pub async fn run(keeper: &Keeper, package: &NewPackage, id: DownloadId) {
    let result = tokio::select! {
        result = download(keeper, package, id) => result,
        error = renew(keeper, id) => Err(error),
    };
    let Err(error) = result else { return };
    let (path, upstream) = (package.info.path.as_str(), &package.upstream);
    {
        let error = &error as &dyn std::error::Error;
        warn!(error, path, upstream, "could not keep a package");
    }
    if let Err(error) = keeper.database.fail_download(id).await {
        // Others start again when this was silent for long enough.
        warn!(%error, path, "could not note that a download failed");
    }
}

/// Ends only when the download may not go on.
async fn renew(keeper: &Keeper, id: DownloadId) -> KeepError {
    loop {
        sleep(RENEWAL).await;
        match keeper.database.renew_download(id).await {
            Ok(true) => {}
            Ok(false) => return KeepError::TakenOver,
            Err(error) => return error.into(),
        }
    }
}

async fn download(keeper: &Keeper, package: &NewPackage, id: DownloadId) -> Result<(), KeepError> {
    let (database, storage) = (&keeper.database, &keeper.storage);
    let response = keeper.http.get(&package.file_url).send().await?;
    let body = response.error_for_status()?.bytes_stream();
    let body = StreamReader::new(body.map_err(io::Error::other));
    let nar = decompress(&package.compression, body).ok_or(KeepError::NotANar)?;
    // Whoever follows sees the contents before they are checked, and an address can lead to
    // something else than a cache.
    let mut nar = BufReader::new(nar);
    let mut start = [0; START.len()];
    nar.read_exact(&mut start)
        .await
        .map_err(UploadError::Read)?;
    if start != *START {
        return Err(KeepError::NotANar);
    }
    // One byte more, to notice if there are too many.
    let rest = (package.info.nar_size + 1).saturating_sub(START.len() as u64);
    let nar = START.chain(nar.take(rest));

    let mut meter = NarMeter::default();
    let mut chunks: Vec<ChunkId> = Vec::new();
    {
        let mut chunker = chunker(nar);
        let stored = store_chunks(database, storage, &mut chunker, &mut meter);
        let stored = stored.map_err(KeepError::from).try_ready_chunks(BATCH);
        pin_mut!(stored);
        while let Some(new) = stored.try_next().await.map_err(|error| error.1)? {
            if !database.add_download_chunks(id, chunks.len(), &new).await? {
                return Err(KeepError::TakenOver);
            }
            chunks.extend(new);
        }
    }
    let measured = meter.finish();
    if (measured.nar_hash, measured.nar_size) != (package.info.nar_hash, package.info.nar_size) {
        return Err(KeepError::WrongContents);
    }
    let object = database.add_object(&measured, &chunks).await?;
    match database.finish_download(id, object).await? {
        true => Ok(()),
        false => Err(KeepError::TakenOver),
    }
}
