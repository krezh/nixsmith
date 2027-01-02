use nixsmith_store::StorageError;

use crate::UploadError;

/// Why a package could not be downloaded or passed on.
#[derive(Debug, thiserror::Error)]
pub enum KeepError {
    #[error("the upstream cache did not send the file")]
    Request(#[from] reqwest::Error),
    #[error("the upstream cache sent something that is not a NAR")]
    NotANar,
    #[error("the upstream cache sent other contents than it signed")]
    WrongContents,
    #[error("another server downloads it now")]
    TakenOver,
    #[error("the download failed")]
    Failed,
    #[error(transparent)]
    Store(#[from] UploadError),
    #[error("could not read from S3")]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Database(#[from] nixsmith_store::Error),
}
