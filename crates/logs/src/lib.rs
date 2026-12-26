//! Logs of builds and evaluations. New lines are in the database, and finished logs in S3.

mod archive;
mod error;
mod reader;

pub use archive::archive;
pub use error::LogError;
pub use reader::LogReader;
