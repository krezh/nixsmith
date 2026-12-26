//! What pods and the command line program share: requests to the server, and sending paths from
//! this machine's Nix store.

mod connection;
mod local_store;
mod upload;

pub use connection::{Connection, Patience, ServerError};
pub use local_store::{LocalPath, LocalStoreError, closure};
pub use upload::{UploadError, upload_closure};
