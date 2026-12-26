use std::error::Error;
use std::io;

use nixsmith_client::{LocalStoreError, ServerError, UploadError};
use reqwest::StatusCode;

/// Why a command did not work, in words for whoever ran it.
#[derive(Debug, thiserror::Error)]
pub enum Problem {
    #[error("which server? Run `nixsmith login <address>`, or set NIXSMITH_SERVER")]
    NoServer,
    #[error("\"{0}\" is not the address of a server")]
    Address(String),
    #[error("your login has ended. Run `nixsmith login`")]
    LoginEnded,
    #[error("the server does not accept this. Run `nixsmith login`, or check NIXSMITH_TOKEN")]
    Unauthorized,
    #[error("the login did not work: {0}")]
    Login(&'static str),
    #[error("{0} does not exist, or you may not see it")]
    NotFound(String),
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Choice(String),
    #[error(transparent)]
    Server(ServerError),
    #[error(transparent)]
    LocalStore(#[from] LocalStoreError),
    #[error("{0} changed while it was being uploaded")]
    Changed(String),
    #[error("could not read or write the login in {path}")]
    Session { path: String, source: io::Error },
    #[error("could not wait for the browser")]
    Listen(#[source] io::Error),
    #[error("no random numbers")]
    Random(#[from] getrandom::Error),
    #[error("could not write the output")]
    Output(#[source] io::Error),
    /// Such as after `| head`.
    #[error("nobody reads the output")]
    Closed,
}

impl From<ServerError> for Problem {
    fn from(error: ServerError) -> Self {
        match error {
            ServerError::Unauthorized => Self::Unauthorized,
            ServerError::Refused { status, reason } if reason.trim().is_empty() => {
                Self::Refused(format!("the server answered {status}"))
            }
            ServerError::Refused { reason, .. } => Self::Refused(reason),
            error => Self::Server(error),
        }
    }
}

impl From<UploadError> for Problem {
    fn from(error: UploadError) -> Self {
        match error {
            UploadError::Server(error) => error.into(),
            UploadError::Changed(path) => Self::Changed(path.full()),
        }
    }
}

impl Problem {
    pub fn with_causes(&self) -> String {
        let mut text = self.to_string();
        let mut cause = self.source();
        while let Some(error) = cause {
            text = format!("{text}: {error}");
            cause = error.source();
        }
        text
    }

    /// Says what is missing, if that is the problem.
    pub fn about(what: impl Into<String>) -> impl FnOnce(ServerError) -> Self {
        |error| match error {
            ServerError::Refused { status, .. } if status == StatusCode::NOT_FOUND => {
                Self::NotFound(what.into())
            }
            error => error.into(),
        }
    }
}
