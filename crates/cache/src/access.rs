use nixsmith_core::{CacheName, TrustLevel};
use nixsmith_store::{Database, ScopeId};
use reqwest::Url;
use sha2::{Digest, Sha256};

use crate::{PublicKey, SigningKey, Upstream};

/// Nix ignores a slash at the end.
fn address(url: &str) -> &str {
    url.trim_end_matches('/')
}

/// A password or token. Only its hash is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasswordHash([u8; 32]);

impl PasswordHash {
    /// Comparing hashes tells an attacker nothing useful through timing.
    pub fn new(password: &str) -> Self {
        Self(Sha256::digest(password).into())
    }
}

/// A cache with everything needed to serve it.
#[derive(Clone, Debug)]
pub struct ServedCache {
    pub name: CacheName,
    pub public: bool,
    pub readers: Vec<PasswordHash>,
    /// Push tokens with their names.
    pub pushers: Vec<(String, PasswordHash)>,
    pub trusted_keys: Vec<SigningKey>,
    /// For the results of untrusted pull requests, which only their own pods see.
    pub untrusted_keys: Vec<SigningKey>,
    pub upstreams: Vec<Upstream>,
}

impl ServedCache {
    pub fn signing_keys(&self, trust: TrustLevel) -> &[SigningKey] {
        match trust {
            TrustLevel::Trusted => &self.trusted_keys,
            TrustLevel::Untrusted => &self.untrusted_keys,
        }
    }

    /// Its own upstream caches, and those that the flakes of its repos name.
    pub async fn all_upstreams(
        &self,
        database: &Database,
    ) -> Result<Vec<Upstream>, nixsmith_store::Error> {
        let mut all = self.upstreams.clone();
        for named in database.flake_caches(&self.name).await? {
            // Nothing checked these. One without a usable key could give nothing.
            let is_web = Url::parse(&named.url).is_ok_and(|url| url.scheme().starts_with("http"));
            let is_new = |known: &Upstream| address(&known.url) != address(&named.url);
            let keys = named.public_keys.iter().filter_map(|key| key.parse().ok());
            let public_keys: Vec<PublicKey> = keys.collect();
            if is_web && !public_keys.is_empty() && all.iter().all(is_new) {
                all.push(Upstream {
                    url: named.url,
                    public_keys,
                });
            }
        }
        Ok(all)
    }

    /// The scopes that work in a scope can read.
    pub async fn readable_scopes(
        &self,
        database: &Database,
        scope: ScopeId,
        trust: TrustLevel,
    ) -> Result<Vec<(ScopeId, TrustLevel)>, nixsmith_store::Error> {
        let mut scopes = vec![(scope, trust)];
        // A private cache's contents stay hidden from code that nobody checked.
        if trust == TrustLevel::Untrusted && self.public {
            let trusted = database.trusted_scope(&self.name).await?;
            scopes.extend(trusted.map(|scope| (scope, TrustLevel::Trusted)));
        }
        Ok(scopes)
    }

    pub fn may_read(&self, password: Option<&str>) -> bool {
        self.public || password.is_some_and(|p| self.readers.contains(&PasswordHash::new(p)))
    }

    /// The name of the push token, if it is one.
    pub fn pusher(&self, token: &str) -> Option<&str> {
        let hash = PasswordHash::new(token);
        self.pushers
            .iter()
            .find(|(_, known)| *known == hash)
            .map(|(name, _)| name.as_str())
    }
}
