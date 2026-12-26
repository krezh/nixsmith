#[derive(Debug, thiserror::Error)]
pub enum DeleteError {
    #[error("the database did not answer")]
    Database(#[from] sqlx::Error),
    #[error("could not delete files from S3")]
    Storage(#[from] object_store::Error),
}
