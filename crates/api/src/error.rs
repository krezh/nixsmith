use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use nixsmith_cache::{
    PublishError, ReadRecipesError, ReceiveDerivationsError, UploadError, UpstreamError,
};
use nixsmith_forge::HostError;
use nixsmith_logs::LogError;
use nixsmith_store::{
    AddLogError, AddPathError, RecordEventsError, SaveDerivationsError, StorageError,
};
use tracing::error;

use crate::pull_requests::PullRequestError;

/// Why a request failed, in words for whoever sent it.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("not found")]
    NotFound,
    #[error("a valid password or token is needed")]
    Unauthorized,
    /// For people, whose browser should not ask for a password.
    #[error("you have to log in")]
    LoginNeeded,
    #[error("{0}")]
    Forbidden(&'static str),
    #[error("{0}")]
    Conflict(&'static str),
    #[error("{0}")]
    BadRequest(String),
    #[error(transparent)]
    AddLog(#[from] AddLogError),
    #[error(transparent)]
    Log(#[from] LogError),
    #[error(transparent)]
    Upload(#[from] UploadError),
    #[error(transparent)]
    Publish(#[from] PublishError),
    #[error(transparent)]
    Derivations(#[from] ReceiveDerivationsError),
    #[error(transparent)]
    Recipes(#[from] ReadRecipesError),
    #[error(transparent)]
    Events(#[from] RecordEventsError),
    #[error(transparent)]
    Upstream(#[from] UpstreamError),
    #[error("the signature is missing or not valid")]
    BadSignature,
    #[error(transparent)]
    GitAccess(#[from] HostError),
    #[error("the git host did not answer as expected")]
    GitHost(#[source] reqwest::Error),
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Database(#[from] nixsmith_store::Error),
}

impl From<PullRequestError> for ApiError {
    fn from(error: PullRequestError) -> Self {
        match error {
            PullRequestError::Host(error) => Self::GitAccess(error),
            PullRequestError::Database(error) => Self::Database(error),
        }
    }
}

impl ApiError {
    fn status(&self) -> StatusCode {
        match self {
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Unauthorized
            | Self::LoginNeeded
            | Self::Publish(PublishError::Path(AddPathError::AttemptEnded)) => {
                StatusCode::UNAUTHORIZED
            }
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::AddLog(AddLogError::Database(_)) | Self::Log(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::AddLog(_)
            | Self::BadRequest(_)
            | Self::Upload(UploadError::Read(_))
            | Self::Publish(PublishError::Path(
                AddPathError::UnknownObject | AddPathError::WrongContents { .. },
            )) => StatusCode::BAD_REQUEST,
            Self::BadSignature
            | Self::Publish(PublishError::NotInStep(_) | PublishError::NotFromContents { .. }) => {
                StatusCode::FORBIDDEN
            }
            Self::Publish(PublishError::MissingReferences(_)) => StatusCode::CONFLICT,
            Self::Derivations(ReceiveDerivationsError::Save(
                SaveDerivationsError::MissingInput(_),
            )) => StatusCode::CONFLICT,
            Self::Derivations(
                ReceiveDerivationsError::Save(SaveDerivationsError::Database(_))
                | ReceiveDerivationsError::Storage(_),
            )
            | Self::Events(RecordEventsError::Database(_)) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Derivations(_) | Self::Events(_) => StatusCode::BAD_REQUEST,
            Self::Upstream(UpstreamError::Database(_)) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Publish(PublishError::Upstream(_))
            | Self::Upstream(_)
            | Self::GitAccess(_)
            | Self::GitHost(_) => StatusCode::BAD_GATEWAY,
            Self::Recipes(_)
            | Self::Upload(_)
            | Self::Publish(_)
            | Self::Storage(_)
            | Self::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        if status.is_server_error() {
            error!(error = &self as &dyn std::error::Error, "a request failed");
        }
        match status {
            // The details are in the log, and may say too much.
            StatusCode::INTERNAL_SERVER_ERROR => (status, "internal error\n").into_response(),
            StatusCode::UNAUTHORIZED => {
                let scheme = match self {
                    Self::LoginNeeded => "Bearer",
                    _ => "Basic realm=\"nixsmith\"",
                };
                let challenge = [(header::WWW_AUTHENTICATE, scheme)];
                (status, challenge, format!("{self}\n")).into_response()
            }
            _ => (status, format!("{self}\n")).into_response(),
        }
    }
}
