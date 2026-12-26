use std::fmt;

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};

use crate::hex;

/// The server's key, from which the secret of every webhook follows. So none has to be stored.
#[derive(Clone)]
pub struct WebhookKey(Key);

/// What a git host signs its events with. Never log this.
#[derive(Clone, PartialEq, Eq)]
pub struct WebhookSecret(String);

impl WebhookKey {
    /// Nothing if the key is too short to be safe.
    pub fn new(key: &str) -> Option<Self> {
        (key.len() >= 32).then(|| Self(Key::new(HMAC_SHA256, key.as_bytes())))
    }

    /// Without a repo, it is for the webhook that all repos share. The server's address is part
    /// of it, so one that was replaced cannot sign for the new one.
    pub fn secret(
        &self,
        git_host: &str,
        host_url: &str,
        repo: Option<i64>,
        rotation: u32,
    ) -> WebhookSecret {
        let repo = repo.map_or_else(|| "all".into(), |repo| repo.to_string());
        let purpose = format!("webhook\0{git_host}\0{host_url}\0{repo}\0{rotation}");
        WebhookSecret(hex::encode(sign(&self.0, purpose.as_bytes()).as_ref()))
    }
}

impl WebhookSecret {
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Tells whether a webhook was set up with this secret, without being able to sign.
    pub fn fingerprint(&self) -> String {
        hex::encode(digest(&SHA256, self.0.as_bytes()).as_ref())
    }
}

impl fmt::Debug for WebhookSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WebhookSecret(hidden)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_webhook_and_rotation_has_its_own_secret() {
        let key = WebhookKey::new(&"k".repeat(32)).unwrap();
        let secrets = [
            key.secret("a", "http://git", None, 0),
            key.secret("a", "http://git", Some(1), 0),
            key.secret("a", "http://git", Some(1), 1),
            key.secret("a", "http://git", Some(2), 0),
            key.secret("a", "http://new", Some(1), 0),
            key.secret("b", "http://git", Some(1), 0),
        ];
        for (index, secret) in secrets.iter().enumerate() {
            assert_eq!(secret.expose().len(), 64);
            assert!(!secrets[..index].contains(secret));
        }
        assert!(secrets[1] == key.secret("a", "http://git", Some(1), 0));
    }

    #[test]
    fn a_short_key_is_refused() {
        assert!(WebhookKey::new("short").is_none());
    }
}
