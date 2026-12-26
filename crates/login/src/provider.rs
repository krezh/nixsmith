use std::error::Error;

use openidconnect::core::{
    CoreAuthDisplay, CoreAuthPrompt, CoreAuthenticationFlow, CoreClientAuthMethod,
    CoreErrorResponseType, CoreGenderClaim, CoreJsonWebKey, CoreJweContentEncryptionAlgorithm,
    CoreJwsSigningAlgorithm, CoreProviderMetadata, CoreRevocableToken, CoreRevocationErrorResponse,
    CoreTokenIntrospectionResponse, CoreTokenType,
};
use openidconnect::{
    AuthType, AuthorizationCode, Client, ClientId, ClientSecret, CsrfToken, EmptyExtraTokenFields,
    EndUserName, EndpointMaybeSet, EndpointNotSet, EndpointSet, IdTokenFields, IssuerUrl,
    LocalizedClaim, Nonce, OAuth2TokenResponse, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl,
    RequestTokenError, Scope, StandardErrorResponse, StandardTokenResponse, TokenResponse,
    UserInfoClaims,
};
use serde::{Deserialize, Serialize};

use crate::claims::ExtraClaims;
use crate::http::{client, send};
use crate::{InvalidSettings, LoginError, LoginSettings};

type Tokens = StandardTokenResponse<
    IdTokenFields<
        ExtraClaims,
        EmptyExtraTokenFields,
        CoreGenderClaim,
        CoreJweContentEncryptionAlgorithm,
        CoreJwsSigningAlgorithm,
    >,
    CoreTokenType,
>;

type OidcClient = Client<
    ExtraClaims,
    CoreAuthDisplay,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJsonWebKey,
    CoreAuthPrompt,
    StandardErrorResponse<CoreErrorResponseType>,
    Tokens,
    CoreTokenIntrospectionResponse,
    CoreRevocableToken,
    CoreRevocationErrorResponse,
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// The one place where people log in.
#[derive(Clone)]
pub struct LoginProvider {
    settings: LoginSettings,
    issuer: IssuerUrl,
    callback: RedirectUrl,
    http: reqwest::Client,
}

/// What the browser has to keep until the provider sends it back.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct StartedLogin {
    /// Comes back in the address, which shows that this browser started the login.
    pub state: String,
    nonce: String,
    verifier: String,
}

/// Someone the provider knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    /// Stays the same when they change their name.
    pub subject: String,
    pub name: String,
    pub may_act: bool,
}

impl LoginProvider {
    /// Does not ask the provider yet, so the server also starts while it is down.
    pub fn new(settings: LoginSettings) -> Result<Self, InvalidSettings> {
        Ok(Self {
            issuer: IssuerUrl::new(settings.issuer.clone())?,
            callback: RedirectUrl::new(settings.callback.clone())?,
            http: client()?,
            settings,
        })
    }

    /// Returns the provider's page to send the browser to.
    pub async fn start(&self) -> Result<(String, StartedLogin), LoginError> {
        let metadata = self.metadata().await?;
        let scopes = self.scopes(&metadata).into_iter().map(Scope::new);
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let client = self.client(metadata);
        let (url, state, nonce) = client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scopes(scopes)
            .set_pkce_challenge(challenge)
            .url();
        let started = StartedLogin {
            state: state.into_secret(),
            nonce: nonce.secret().clone(),
            verifier: verifier.into_secret(),
        };
        Ok((url.into(), started))
    }

    /// Swaps the code that the browser brought back for who they are.
    pub async fn finish(&self, code: String, started: StartedLogin) -> Result<Person, LoginError> {
        let http = |request| send(self.http.clone(), request);
        let client = self.client(self.metadata().await?);
        let tokens = client
            .exchange_code(AuthorizationCode::new(code))
            .map_err(provider)?
            .set_pkce_verifier(PkceCodeVerifier::new(started.verifier))
            .request_async(&http)
            .await
            .map_err(|error| match error {
                RequestTokenError::ServerResponse(_) => LoginError::Refused(error.into()),
                error => provider(error),
            })?;
        let id_token = tokens
            .id_token()
            .ok_or_else(|| LoginError::NotValid("there is no ID token".into()))?;
        let claims = id_token
            .claims(&client.id_token_verifier(), &Nonce::new(started.nonce))
            .map_err(|error| LoginError::NotValid(error.into()))?;

        let mut name = claims.preferred_username().map(|name| name.to_string());
        let mut full_name = first(claims.name());
        let mut may_act = self.may_act(claims.additional_claims());
        // Some providers put only the subject into the token.
        let is_incomplete = may_act.is_none() || (name.is_none() && full_name.is_none());
        if is_incomplete && client.user_info_url().is_some() {
            let subject = Some(claims.subject().clone());
            let request = client
                .user_info(tokens.access_token().clone(), subject)
                .map_err(provider)?;
            let more: UserInfoClaims<ExtraClaims, CoreGenderClaim> =
                request.request_async(&http).await.map_err(provider)?;
            name = name.or_else(|| more.preferred_username().map(|name| name.to_string()));
            full_name = full_name.or_else(|| first(more.name()));
            may_act = may_act.or_else(|| self.may_act(more.additional_claims()));
        }
        let subject = claims.subject().to_string();
        Ok(Person {
            name: name.or(full_name).unwrap_or_else(|| subject.clone()),
            subject,
            may_act: may_act.unwrap_or(false),
        })
    }

    /// Asked for every login, because the provider changes its keys from time to time.
    async fn metadata(&self) -> Result<CoreProviderMetadata, LoginError> {
        let http = |request| send(self.http.clone(), request);
        CoreProviderMetadata::discover_async(self.issuer.clone(), &http)
            .await
            .map_err(provider)
    }

    fn client(&self, metadata: CoreProviderMetadata) -> OidcClient {
        let methods = metadata.token_endpoint_auth_methods_supported();
        let only_in_body = methods.is_some_and(|methods| {
            methods.contains(&CoreClientAuthMethod::ClientSecretPost)
                && !methods.contains(&CoreClientAuthMethod::ClientSecretBasic)
        });
        let auth_type = if only_in_body {
            AuthType::RequestBody
        } else {
            AuthType::BasicAuth
        };
        let id = ClientId::new(self.settings.client_id.clone());
        let secret = ClientSecret::new(self.settings.client_secret.clone());
        OidcClient::from_provider_metadata(metadata, id, Some(secret))
            .set_auth_type(auth_type)
            .set_redirect_uri(self.callback.clone())
    }

    fn scopes(&self, metadata: &CoreProviderMetadata) -> Vec<String> {
        if let Some(scopes) = &self.settings.scopes {
            return scopes.clone();
        }
        // Providers may refuse a login that asks for a scope they do not know.
        let known = metadata.scopes_supported().into_iter().flatten();
        let has_groups = known.into_iter().any(|scope| scope.as_str() == "groups");
        let groups = has_groups.then(|| "groups".into());
        ["profile".into()].into_iter().chain(groups).collect()
    }

    /// Nothing if the claims do not say.
    fn may_act(&self, claims: &ExtraClaims) -> Option<bool> {
        let Some(group) = &self.settings.group else {
            return Some(false);
        };
        let groups = claims.groups(&self.settings.groups_claim)?;
        Some(groups.contains(&group.as_str()))
    }
}

fn provider(error: impl Error + Send + Sync + 'static) -> LoginError {
    LoginError::Provider(error.into())
}

/// The name in whatever language comes first.
fn first(name: Option<&LocalizedClaim<EndUserName>>) -> Option<String> {
    let (_, name) = name?.iter().next()?;
    Some(name.to_string())
}
