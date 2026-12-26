use nixsmith_login::LoginError;
use tracing::warn;

/// Why a login did not work, for the login page and the command line program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// It took too long, or another login was started after it.
    Expired,
    /// The provider said no.
    Refused,
    /// The provider does not answer, or not as expected.
    Unavailable,
    /// The admin has not set up a provider.
    NotSetUp,
}

impl Problem {
    pub fn name(self) -> &'static str {
        match self {
            Self::Expired => "expired",
            Self::Refused => "refused",
            Self::Unavailable => "unavailable",
            Self::NotSetUp => "not-set-up",
        }
    }
}

impl From<LoginError> for Problem {
    fn from(error: LoginError) -> Self {
        let problem = match error {
            LoginError::Refused(_) => Self::Refused,
            LoginError::Provider(_) | LoginError::NotValid(_) => Self::Unavailable,
        };
        warn!(
            error = &error as &dyn std::error::Error,
            "a login did not work"
        );
        problem
    }
}
