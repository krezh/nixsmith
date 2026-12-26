use std::env;

use nixsmith_login::{LoginProvider, LoginSettings};
use tracing::warn;

use crate::start::{StartError, required};

/// Reads the OIDC settings. Without an issuer there is no login.
pub fn login_provider(public_url: &str) -> Result<Option<LoginProvider>, StartError> {
    let Ok(issuer) = env::var("OIDC_ISSUER") else {
        warn!("OIDC_ISSUER is not set, so nobody can log in, and only public repos are visible");
        return Ok(None);
    };
    let group = env::var("OIDC_GROUP")
        .ok()
        .filter(|group| !group.is_empty());
    if group.is_none() {
        warn!("OIDC_GROUP is not set, so nobody can start, cancel or retry builds");
    }
    let scopes = env::var("OIDC_SCOPES").ok();
    let settings = LoginSettings {
        issuer,
        client_id: required("OIDC_CLIENT_ID")?,
        client_secret: required("OIDC_CLIENT_SECRET")?,
        callback: format!("{public_url}/auth/callback"),
        group,
        groups_claim: env::var("OIDC_GROUPS_CLAIM").unwrap_or_else(|_| "groups".into()),
        scopes: scopes.map(|scopes| scopes.split_whitespace().map(Into::into).collect()),
    };
    Ok(Some(LoginProvider::new(settings)?))
}
