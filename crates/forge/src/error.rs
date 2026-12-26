use std::time::Duration;

use reqwest::StatusCode;

/// Why a git host did not do what was asked, in words for the admin.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("the git host did not answer")]
    Unreachable(#[from] reqwest::Error),
    #[error("the credentials are missing or not valid")]
    BadCredentials,
    /// What is missing.
    #[error("{0}")]
    NotAllowed(String),
    #[error("{0} was not found, or the credentials do not give access to it")]
    NotFound(String),
    /// The host is fine, but got too many requests.
    #[error("the git host wants no more requests for {} s", .0.as_secs())]
    Busy(Duration),
    #[error("the git host answered {status}: {message}")]
    Refused { status: StatusCode, message: String },
}

impl HostError {
    /// For a condition in Kubernetes.
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Unreachable(_) => "Unreachable",
            Self::BadCredentials => "BadCredentials",
            Self::NotAllowed(_) => "NotAllowed",
            Self::NotFound(_) => "NotFound",
            Self::Busy(_) => "Busy",
            Self::Refused { .. } => "Refused",
        }
    }
}
