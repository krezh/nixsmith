use std::fmt;
use std::str::FromStr;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};

use crate::nix32;

/// A SHA-256 hash, written the way Nix's caches do: `sha256:` and base 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256Hash(pub [u8; 32]);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("\"{0}\" is not a SHA-256 hash")]
pub struct InvalidHash(String);

impl FromStr for Sha256Hash {
    type Err = InvalidHash;

    /// Accepts `sha256:<base 32>` and `sha256-<base 64>`, as Nix prints both.
    fn from_str(text: &str) -> Result<Self, InvalidHash> {
        let bytes = if let Some(digits) = text.strip_prefix("sha256:") {
            nix32::decode(digits)
        } else {
            text.strip_prefix("sha256-")
                .and_then(|digits| BASE64_STANDARD.decode(digits).ok())
                .and_then(|bytes| bytes.try_into().ok())
        };
        bytes.map(Self).ok_or_else(|| InvalidHash(text.into()))
    }
}

impl TryFrom<String> for Sha256Hash {
    type Error = InvalidHash;

    fn try_from(text: String) -> Result<Self, InvalidHash> {
        text.parse()
    }
}

impl From<Sha256Hash> for String {
    fn from(hash: Sha256Hash) -> Self {
        hash.to_string()
    }
}

impl fmt::Display for Sha256Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sha256:{}", nix32::encode(&self.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hash of nothing, as `nix hash convert` prints it.
    const BASE_32: &str = "sha256:0mdqa9w1p6cmli6976v4wi0sw9r4p5prkj7lzfd1877wk11c9c73";
    const BASE_64: &str = "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";

    #[test]
    fn both_forms_are_the_same_hash() {
        let hash: Sha256Hash = BASE_64.parse().unwrap();
        assert_eq!(hash.0[..4], [0xe3, 0xb0, 0xc4, 0x42]);
        assert_eq!(hash.to_string(), BASE_32);
        assert_eq!(BASE_32.parse(), Ok(hash));
    }

    #[test]
    fn damaged_hashes_are_refused() {
        let too_big = BASE_32.replace(":0", ":z");
        for text in ["", "sha256:", &BASE_32[..50], &BASE_64[..40], &too_big] {
            assert!(text.parse::<Sha256Hash>().is_err(), "{text}");
        }
    }
}
