//! Finds out who someone is by asking an OIDC provider.

mod claims;
mod error;
mod http;
mod provider;
mod settings;

pub use error::LoginError;
pub use provider::{LoginProvider, Person, StartedLogin};
pub use settings::{InvalidSettings, LoginSettings};
