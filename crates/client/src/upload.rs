use std::io;
use std::path::Path;
use std::process::Stdio;

use async_compression::tokio::bufread::ZstdEncoder;
use futures::{StreamExt, TryStreamExt, stream};
use nixsmith_core::{NewPath, StorePath, UploadedNar, percent_encode};
use reqwest::{Body, Method};
use tokio::io::BufReader;
use tokio::process::Command;
use tokio_util::io::ReaderStream;

use crate::{Connection, LocalPath, ServerError};

const PARALLEL_UPLOADS: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error(transparent)]
    Server(#[from] ServerError),
    #[error("{0} changed while it was being uploaded")]
    Changed(StorePath),
}

/// Uploads paths of this machine's Nix store. Each one has to come after what it refers to. Calls
/// the function after each path that has arrived.
pub async fn upload_closure(
    connection: &Connection,
    paths: Vec<(StorePath, LocalPath)>,
    mut arrived: impl FnMut(&StorePath),
) -> Result<(), UploadError> {
    // Files can arrive in any order, but a path only after what it refers to.
    let mut uploads = stream::iter(paths)
        .map(|(path, info)| async {
            let uploaded = upload_nar(connection, &path, &info).await?;
            Ok::<_, UploadError>((path, info, uploaded))
        })
        .buffered(PARALLEL_UPLOADS);
    while let Some((path, info, uploaded)) = uploads.try_next().await? {
        let new = NewPath {
            object: uploaded.object,
            nar_hash: uploaded.nar_hash,
            nar_size: uploaded.nar_size,
            references: info.references,
            ca: info.ca,
        };
        connection
            .tell(Method::PUT, &endpoint(&path), Some(&new))
            .await?;
        arrived(&path);
    }
    Ok(())
}

/// Names in the Nix store can have a question mark, which would end the path of the address.
fn endpoint(path: &StorePath) -> String {
    format!("upload/paths/{}", percent_encode(path.as_str()))
}

async fn upload_nar(
    connection: &Connection,
    path: &StorePath,
    info: &LocalPath,
) -> Result<UploadedNar, UploadError> {
    let full = path.full();
    let request = || {
        let request = connection.request(Method::PUT, "upload/nar");
        Ok(request.body(nar(Path::new(&full))?))
    };
    let answer = connection.send(request).await?;
    let uploaded: UploadedNar = serde_json::from_slice(&answer).map_err(ServerError::from)?;
    if uploaded.nar_hash != info.nar_hash {
        return Err(UploadError::Changed(path.clone()));
    }
    Ok(uploaded)
}

/// If the program fails, the NAR is cut off and has another hash.
fn nar(path: &Path) -> io::Result<Body> {
    let mut dump = Command::new("nix-store")
        .arg("--dump")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = dump.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    // Collects the exit code, so that no dead process is left behind.
    tokio::spawn(async move { dump.wait().await });
    let compressed = ZstdEncoder::new(BufReader::new(stdout));
    Ok(Body::wrap_stream(ReaderStream::new(compressed)))
}

#[cfg(test)]
#[path = "upload_test.rs"]
mod tests;
