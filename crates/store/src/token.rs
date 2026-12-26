use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// A new secret that nobody can guess. The database only gets its hash.
pub(crate) fn new_token() -> Result<String, sqlx::Error> {
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).map_err(|error| sqlx::Error::Encode(Box::new(error)))?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(secret))
}

pub(crate) fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token).to_vec()
}
