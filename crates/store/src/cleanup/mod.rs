//! What clean-up reads and deletes. It may run at any time, also twice at once.

mod closed;
mod contents;
mod derivations;
mod error;
mod files;
mod history;
mod latest;
mod paths;

pub use contents::{PathHash, ScopeOwner, StoredContents, StoredFile, StoredPath};
pub use error::DeleteError;
pub use paths::UnneededPath;
