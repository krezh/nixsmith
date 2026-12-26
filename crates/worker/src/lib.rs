//! What every pod does: read its job, talk to the server, and upload.

mod batches;
mod isolation;
mod log_buffer;
mod nix_settings;
mod pod;
mod recipes;
mod server;
mod upload;

pub use isolation::{IsolationError, wait_for_isolation};
pub use log_buffer::LogBuffer;
pub use nix_settings::NixSettings;
pub use nixsmith_client::ServerError;
pub use pod::{JobError, WORK_FOLDER, read_job, stay_alive};
pub use recipes::{RecipesError, download_recipes};
pub use server::{Event, Server};
pub use upload::{
    UploadError, upload_derivation_files, upload_derivations, upload_outputs, upload_paths,
};
