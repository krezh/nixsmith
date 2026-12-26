/// How to reach the provider, and what its answers mean.
#[derive(Clone)]
pub struct LoginSettings {
    /// Exactly as the provider writes it, also with or without a slash at the end.
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// Where the provider sends people back to.
    pub callback: String,
    /// Members of this group may act. Without it, nobody may.
    pub group: Option<String>,
    /// The claim that has the groups.
    pub groups_claim: String,
    /// What to ask for besides `openid`. By default the profile, and the groups if the provider
    /// knows such a scope.
    pub scopes: Option<Vec<String>>,
}

#[derive(Debug, thiserror::Error)]
pub enum InvalidSettings {
    #[error("the address of the OIDC provider or of this server is not valid")]
    Url(#[from] openidconnect::url::ParseError),
    #[error("could not set up HTTPS")]
    Http(#[from] reqwest::Error),
}
