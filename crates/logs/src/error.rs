#[derive(Debug, thiserror::Error)]
pub enum LogError {
    #[error("the database did not answer")]
    Database(#[from] nixsmith_store::Error),
    #[error("S3 did not answer")]
    Storage(#[from] nixsmith_store::StorageError),
    #[error("could not read or write a log in S3")]
    File(#[from] std::io::Error),
}
