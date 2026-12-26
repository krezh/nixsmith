use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::KeyPair;
use aws_lc_rs::signature::RSA_PKCS1_SHA256;
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use serde_json::json;

/// The identity of a GitHub App.
pub struct App {
    id: String,
    key: KeyPair,
}

#[derive(Debug, thiserror::Error)]
#[error("the private key of the GitHub App is not a valid RSA key in PEM format")]
pub struct InvalidApp;

impl App {
    /// The key as GitHub offers it for download.
    pub fn new(id: &str, private_key: &str) -> Result<Self, InvalidApp> {
        let lines = private_key.lines().map(str::trim);
        let encoded: String = lines
            .filter(|line| !line.is_empty() && !line.starts_with("-----"))
            .collect();
        let der = BASE64_STANDARD.decode(encoded).map_err(|_| InvalidApp)?;
        let key = KeyPair::from_der(&der).or_else(|_| KeyPair::from_pkcs8(&der));
        Ok(Self {
            id: id.trim().into(),
            key: key.map_err(|_| InvalidApp)?,
        })
    }

    /// A token that proves to GitHub that this is the app. It is valid for nine minutes, of at
    /// most ten.
    pub fn token(&self) -> Result<String, InvalidApp> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |time| time.as_secs());
        // Starts earlier, in case GitHub's clock is behind.
        let claims = json!({"iat": now - 60, "exp": now + 540, "iss": self.id});
        let header = json!({"alg": "RS256", "typ": "JWT"});
        let [header, claims] =
            [header, claims].map(|part| BASE64_URL_SAFE_NO_PAD.encode(part.to_string()));
        let content = format!("{header}.{claims}");
        let mut signature = vec![0; self.key.public_modulus_len()];
        let random = SystemRandom::new();
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &random,
                content.as_bytes(),
                &mut signature,
            )
            .map_err(|_| InvalidApp)?;
        let signature = BASE64_URL_SAFE_NO_PAD.encode(signature);
        Ok(format!("{content}.{signature}"))
    }
}
