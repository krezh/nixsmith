use std::fmt;

use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign, verify};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;

/// Signs what a browser keeps for the server, so that nobody else can write it. All replicas have
/// the same key.
#[derive(Clone)]
pub struct CookieKey(Key);

impl CookieKey {
    /// The secret can have other uses too, because the real key is only derived from it.
    pub fn new(secret: &str) -> Self {
        let secret = Key::new(HMAC_SHA256, secret.as_bytes());
        let key = sign(&secret, b"cookies");
        Self(Key::new(HMAC_SHA256, key.as_ref()))
    }

    /// The contents can be read by anyone who has the cookie.
    pub fn seal(&self, contents: &[u8]) -> String {
        let signature = sign(&self.0, contents);
        let [contents, signature] =
            [contents, signature.as_ref()].map(|part| BASE64_URL_SAFE_NO_PAD.encode(part));
        format!("{contents}.{signature}")
    }

    /// Nothing if this key did not sign it.
    pub fn open(&self, sealed: &str) -> Option<Vec<u8>> {
        let (contents, signature) = sealed.split_once('.')?;
        let contents = BASE64_URL_SAFE_NO_PAD.decode(contents).ok()?;
        let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).ok()?;
        verify(&self.0, &contents, &signature).ok()?;
        Some(contents)
    }
}

impl fmt::Debug for CookieKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CookieKey(hidden)")
    }
}
