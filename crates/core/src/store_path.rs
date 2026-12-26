use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::nix32;

const PREFIX: &str = "/nix/store/";
const HASH_LENGTH: usize = 32;
const MAX_NAME_LENGTH: usize = 211;

/// A path directly in `/nix/store`, kept without that prefix.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct StorePath(String);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("\"{0}\" is not a store path")]
pub struct InvalidStorePath(String);

impl StorePath {
    /// The 32 characters before the name.
    pub fn hash(&self) -> &str {
        &self.0[..HASH_LENGTH]
    }

    /// What follows the hash.
    pub fn name(&self) -> &str {
        &self.0[HASH_LENGTH + 1..]
    }

    /// Without `/nix/store/`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// With `/nix/store/`.
    pub fn full(&self) -> String {
        format!("{PREFIX}{}", self.0)
    }
}

impl FromStr for StorePath {
    type Err = InvalidStorePath;

    /// Accepts paths with and without `/nix/store/`.
    fn from_str(text: &str) -> Result<Self, InvalidStorePath> {
        let base = text.strip_prefix(PREFIX).unwrap_or(text);
        let valid = base.split_once('-').is_some_and(|(hash, name)| {
            hash.len() == HASH_LENGTH
                && hash.bytes().all(nix32::is_digit)
                && (1..=MAX_NAME_LENGTH).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+._?=-".contains(&b))
        });
        if !valid {
            return Err(InvalidStorePath(text.into()));
        }
        Ok(Self(base.into()))
    }
}

impl TryFrom<String> for StorePath {
    type Error = InvalidStorePath;

    fn try_from(text: String) -> Result<Self, InvalidStorePath> {
        text.parse()
    }
}

impl From<StorePath> for String {
    fn from(path: StorePath) -> Self {
        path.0
    }
}

impl fmt::Display for StorePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "0c0sl0qhy40dqmkvb0hl6hb8kv8dl0xb-hello-2.12";

    #[test]
    fn both_forms_are_the_same_path() {
        let path: StorePath = BASE.parse().unwrap();
        assert_eq!(format!("/nix/store/{BASE}").parse(), Ok(path.clone()));
        assert_eq!(path.hash(), "0c0sl0qhy40dqmkvb0hl6hb8kv8dl0xb");
        assert_eq!(path.full(), format!("/nix/store/{BASE}"));
    }

    #[test]
    fn anything_else_is_refused() {
        let inside = format!("{BASE}/bin");
        let bad_hash = BASE.replace("0c0s", "0e0s");
        for text in ["", "hello", "/etc/passwd", "../x", &inside, &bad_hash] {
            assert!(text.parse::<StorePath>().is_err(), "{text}");
        }
    }
}
