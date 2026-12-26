use async_compression::tokio::write::ZstdEncoder;
use nixsmith_store::{Database, LogId, LogKey, ObjectStorage};
use tokio::io::AsyncWriteExt;

use crate::LogError;

/// Moves every finished log from the database to S3. Safe to repeat, and to stop at any point.
pub async fn archive(database: &Database, storage: &ObjectStorage) -> Result<(), LogError> {
    loop {
        let logs = database.finished_logs().await?;
        if logs.is_empty() {
            return Ok(());
        }
        for id in logs {
            let key = database.begin_log_file(&id).await?;
            let size = write(database, storage, &id, &key).await?;
            if !database.move_log(&id, &key, size).await? {
                return Ok(());
            }
        }
    }
}

/// Returns the size before compression.
async fn write(
    database: &Database,
    storage: &ObjectStorage,
    id: &LogId,
    key: &LogKey,
) -> Result<u64, LogError> {
    let mut file = ZstdEncoder::new(storage.write_log(key));
    let result = async {
        let mut size = 0;
        loop {
            let text = database.log_text(id, size).await?;
            if text.is_empty() {
                break;
            }
            file.write_all(text.as_bytes()).await?;
            size += text.len() as u64;
        }
        file.shutdown().await?;
        Ok(size)
    }
    .await;
    if result.is_err() {
        file.get_mut().abort().await.ok();
    }
    result
}
