use std::fmt;
use std::str::FromStr;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use nixsmith_core::{PathInfo, StorePath};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidKey {
    #[error("a key must be a name, a colon and base 64")]
    Format,
    #[error("the key \"{0}\" is damaged")]
    Damaged(String),
}

/// A secret key in Nix's format.
#[derive(Clone)]
pub struct SigningKey {
    name: String,
    key: ed25519_dalek::SigningKey,
}

/// A public key in Nix's format, as in `trusted-public-keys`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    name: String,
    key: VerifyingKey,
}

impl SigningKey {
    pub fn generate(name: &str) -> Result<Self, getrandom::Error> {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed)?;
        Ok(Self {
            name: name.into(),
            key: ed25519_dalek::SigningKey::from_bytes(&seed),
        })
    }

    /// The form that belongs in a Kubernetes secret. Never log this.
    pub fn to_secret(&self) -> String {
        let key = BASE64_STANDARD.encode(self.key.to_keypair_bytes());
        format!("{}:{key}", self.name)
    }

    pub fn public(&self) -> PublicKey {
        PublicKey {
            name: self.name.clone(),
            key: self.key.verifying_key(),
        }
    }

    /// A signature for `Sig` in a narinfo.
    pub fn sign(&self, info: &PathInfo) -> String {
        let signature = self.key.sign(fingerprint(info).as_bytes());
        let signature = BASE64_STANDARD.encode(signature.to_bytes());
        format!("{}:{signature}", self.name)
    }
}

impl FromStr for SigningKey {
    type Err = InvalidKey;

    fn from_str(text: &str) -> Result<Self, InvalidKey> {
        let (name, bytes) = split(text)?;
        let key = ed25519_dalek::SigningKey::from_keypair_bytes(&bytes)
            .map_err(|_| InvalidKey::Damaged(name.clone()))?;
        Ok(Self { name, key })
    }
}

/// Leaves out the secret.
impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SigningKey")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl PublicKey {
    /// Whether it is the same key, perhaps under another name.
    pub fn is_same_key(&self, other: &Self) -> bool {
        self.key == other.key
    }

    pub fn verifies(&self, info: &PathInfo, signature: &str) -> bool {
        let Ok((name, bytes)) = split::<64>(signature) else {
            return false;
        };
        name == self.name
            && self
                .key
                .verify_strict(fingerprint(info).as_bytes(), &Signature::from_bytes(&bytes))
                .is_ok()
    }
}

impl FromStr for PublicKey {
    type Err = InvalidKey;

    fn from_str(text: &str) -> Result<Self, InvalidKey> {
        let (name, bytes) = split(text)?;
        let key =
            VerifyingKey::from_bytes(&bytes).map_err(|_| InvalidKey::Damaged(name.clone()))?;
        Ok(Self { name, key })
    }
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = BASE64_STANDARD.encode(self.key.to_bytes());
        write!(f, "{}:{key}", self.name)
    }
}

fn split<const N: usize>(text: &str) -> Result<(String, [u8; N]), InvalidKey> {
    let (name, encoded) = text.trim().split_once(':').ok_or(InvalidKey::Format)?;
    if name.is_empty() {
        return Err(InvalidKey::Format);
    }
    let bytes = BASE64_STANDARD
        .decode(encoded)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| InvalidKey::Damaged(name.into()))?;
    Ok((name.into(), bytes))
}

/// What Nix signs. The references have to be sorted.
fn fingerprint(info: &PathInfo) -> String {
    let mut references: Vec<&StorePath> = info.references.iter().collect();
    references.sort_unstable();
    references.dedup();
    let references: Vec<String> = references.iter().map(|r| r.full()).collect();
    format!(
        "1;{};{};{};{}",
        info.path.full(),
        info.nar_hash,
        info.nar_size,
        references.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> PathInfo {
        PathInfo {
            path: "0c0sl0qhy40dqmkvb0hl6hb8kv8dl0xb-hello".parse().unwrap(),
            nar_hash: "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
                .parse()
                .unwrap(),
            nar_size: 10,
            references: vec![],
            ca: None,
        }
    }

    #[test]
    fn keys_survive_being_written_down() {
        let key = SigningKey::generate("test-1").unwrap();
        let read: SigningKey = format!("{}\n", key.to_secret()).parse().unwrap();
        assert_eq!(read.public(), key.public());
        assert_eq!(key.public().to_string().parse(), Ok(key.public()));
        assert!(!format!("{key:?}").contains(&key.to_secret()));
    }

    #[test]
    fn only_the_right_key_and_contents_verify() {
        let key = SigningKey::generate("test-1").unwrap();
        let signature = key.sign(&info());
        assert!(key.public().verifies(&info(), &signature));

        let mut changed = info();
        changed.nar_size = 11;
        assert!(!key.public().verifies(&changed, &signature));
        let other = SigningKey::generate("test-1").unwrap();
        assert!(!other.public().verifies(&info(), &signature));
    }

    #[test]
    fn the_order_of_references_does_not_matter() {
        let key = SigningKey::generate("test-1").unwrap();
        let a: StorePath = "0c0sl0qhy40dqmkvb0hl6hb8kv8dl0xb-a".parse().unwrap();
        let b: StorePath = "1c0sl0qhy40dqmkvb0hl6hb8kv8dl0xb-b".parse().unwrap();
        let mut one = info();
        one.references = vec![a.clone(), b.clone()];
        let mut two = info();
        two.references = vec![b, a];
        assert_eq!(key.sign(&one), key.sign(&two));
    }
}
