use std::io;
use std::pin::Pin;

use async_compression::tokio::bufread::ZstdDecoder;
use futures::TryStreamExt;
use nixsmith_store::{Database, LogId, ObjectStorage};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio_util::io::StreamReader;

use crate::LogError;

/// About how much is read from a file at once.
const PIECE: usize = 64 * 1024;

/// Reads one log from start to end, wherever it is. It may move to S3 meanwhile.
pub struct LogReader {
    database: Database,
    storage: ObjectStorage,
    id: LogId,
    /// How many bytes were read.
    position: u64,
    file: Option<Pin<Box<dyn AsyncBufRead + Send>>>,
}

impl LogReader {
    pub fn new(database: Database, storage: ObjectStorage, id: LogId, position: u64) -> Self {
        Self {
            database,
            storage,
            id,
            position,
            file: None,
        }
    }

    pub fn id(&self) -> &LogId {
        &self.id
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    /// The next piece, or nothing if there is no more for now.
    pub async fn read(&mut self) -> Result<Option<String>, LogError> {
        let text = match &mut self.file {
            Some(file) => lines(file).await?,
            None => match self.database.log_text(&self.id, self.position).await? {
                text if text.is_empty() => match self.open().await? {
                    Some(mut file) => {
                        let text = lines(&mut file).await?;
                        self.file = Some(file);
                        text
                    }
                    None => text,
                },
                text => text,
            },
        };
        self.position += text.len() as u64;
        Ok((!text.is_empty()).then_some(text))
    }

    async fn open(&mut self) -> Result<Option<Pin<Box<dyn AsyncBufRead + Send>>>, LogError> {
        let Some(key) = self.database.stored_log(&self.id).await? else {
            return Ok(None);
        };
        let file = self.storage.read_log(&key).await?;
        let file = StreamReader::new(file.map_err(io::Error::other));
        let mut file = BufReader::new(ZstdDecoder::new(file));
        let mut known = (&mut file).take(self.position);
        tokio::io::copy(&mut known, &mut tokio::io::sink()).await?;
        Ok(Some(Box::pin(file)))
    }
}

/// Whole lines, so that no letter is cut in half.
async fn lines(file: &mut Pin<Box<dyn AsyncBufRead + Send>>) -> io::Result<String> {
    let mut bytes = Vec::new();
    while bytes.len() < PIECE && file.read_until(b'\n', &mut bytes).await? > 0 {}
    String::from_utf8(bytes).map_err(io::Error::other)
}
