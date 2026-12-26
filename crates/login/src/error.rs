use std::error::Error;

type Source = Box<dyn Error + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum LoginError {
    /// It may work later, or the settings are wrong.
    #[error("the OIDC provider did not answer as expected")]
    Provider(#[source] Source),
    /// Also for a code that was used before.
    #[error("the OIDC provider did not accept the login")]
    Refused(#[source] Source),
    #[error("the OIDC provider's answer is not valid")]
    NotValid(#[source] Source),
}
