use std::fmt::Write;
use std::str::FromStr;

use sha2::{Digest, Sha256};

use crate::{NewPath, Sha256Hash, StorePath, nix32};

/// How a path follows from its contents. Only the kinds that use SHA-256.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentAddress {
    /// A text file such as a `.drv`, from the hash of its contents.
    Text(Sha256Hash),
    /// A single file, from the hash of its contents.
    Flat(Sha256Hash),
    /// Anything, from the hash of its NAR.
    Recursive(Sha256Hash),
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ContentAddressError {
    #[error("the path has to follow from its contents, by a SHA-256 hash")]
    Unsupported,
    #[error("the contents do not have the hash that the path is based on")]
    WrongContents,
    #[error("the hash and references belong to {0}")]
    WrongPath(String),
}

impl FromStr for ContentAddress {
    type Err = ContentAddressError;

    fn from_str(text: &str) -> Result<Self, ContentAddressError> {
        let (kind, hash): (fn(Sha256Hash) -> Self, _) =
            if let Some(hash) = text.strip_prefix("text:") {
                (Self::Text, hash)
            } else if let Some(hash) = text.strip_prefix("fixed:r:") {
                (Self::Recursive, hash)
            } else if let Some(hash) = text.strip_prefix("fixed:") {
                (Self::Flat, hash)
            } else {
                return Err(ContentAddressError::Unsupported);
            };
        hash.parse()
            .map(kind)
            .map_err(|_| ContentAddressError::Unsupported)
    }
}

/// Checks that a path is what Nix would call these contents. Nobody can then upload something
/// else under its name.
///
/// `file_contents` is the hash of the contents if the NAR is a single file.
pub fn check_content_address(
    path: &StorePath,
    new: &NewPath,
    file_contents: Option<Sha256Hash>,
) -> Result<(), ContentAddressError> {
    let ca = new.ca.as_deref().ok_or(ContentAddressError::Unsupported)?;
    let ca: ContentAddress = ca.parse()?;
    let is_right = match ca {
        ContentAddress::Recursive(hash) => hash == new.nar_hash,
        ContentAddress::Text(hash) | ContentAddress::Flat(hash) => Some(hash) == file_contents,
    };
    if !is_right {
        return Err(ContentAddressError::WrongContents);
    }
    check_path(ca, path, &new.references)
}

/// Checks the path of a text file such as a `.drv`.
pub fn check_text(
    path: &StorePath,
    contents: &[u8],
    references: &[StorePath],
) -> Result<(), ContentAddressError> {
    let ca = ContentAddress::Text(Sha256Hash(Sha256::digest(contents).into()));
    check_path(ca, path, references)
}

fn check_path(
    ca: ContentAddress,
    path: &StorePath,
    references: &[StorePath],
) -> Result<(), ContentAddressError> {
    let expected = store_path(ca, path, references)?;
    if expected != path.as_str() {
        return Err(ContentAddressError::WrongPath(expected));
    }
    Ok(())
}

/// The path that Nix gives to these contents, with the name of the given path.
fn store_path(
    ca: ContentAddress,
    path: &StorePath,
    references: &[StorePath],
) -> Result<String, ContentAddressError> {
    let (kind, hash) = match ca {
        ContentAddress::Text(hash) => (with_references("text", path, references), hash),
        ContentAddress::Recursive(hash) => (with_references("source", path, references), hash),
        ContentAddress::Flat(hash) => {
            if !references.is_empty() {
                return Err(ContentAddressError::Unsupported);
            }
            let inner = format!("fixed:out:sha256:{}:", hex(&hash.0));
            let inner = Sha256Hash(Sha256::digest(inner).into());
            ("output:out".into(), inner)
        }
    };
    Ok(named_path(
        &format!("{kind}:sha256:{}", hex(&hash.0)),
        path.name(),
    ))
}

/// Where Nix puts the source of a flake input, from the hash of its NAR.
pub fn source_path(nar_hash: Sha256Hash) -> StorePath {
    let path = named_path(&format!("source:sha256:{}", hex(&nar_hash.0)), "source");
    path.parse().expect("a hash and a name are a store path")
}

/// The last step in calculating any store path.
pub(crate) fn named_path(digest: &str, name: &str) -> String {
    let fingerprint = format!("{digest}:/nix/store:{name}");
    let mut short = [0; 20];
    for (index, byte) in Sha256::digest(fingerprint).iter().enumerate() {
        short[index % 20] ^= byte;
    }
    format!("{}-{name}", nix32::encode(&short))
}

fn with_references(kind: &str, path: &StorePath, references: &[StorePath]) -> String {
    let mut others: Vec<&StorePath> = references.iter().filter(|r| *r != path).collect();
    others.sort_unstable();
    others.dedup();
    let mut text = kind.to_string();
    for reference in others {
        text.push(':');
        text.push_str(&reference.full());
    }
    if references.contains(path) {
        text.push_str(":self");
    }
    text
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ObjectId;

    // All made with Nix itself from a file that contains "example".
    const SOURCE: &str = "a6kh8214xw49581vsiafpjrb3q76w0i3-example.txt";
    const FLAT: &str = "khvipf0adj084k29m28062whi24xlddh-example.txt";
    const DERIVATION: &str = "hv4bgr49yr1nci0mjxf8vjbdbsnzpgjf-example.drv";
    const DERIVATION_INPUT: &str =
        "3hbrjkgv3m918g7dnzyv7pvyvpv3nc88-a6kh8214xw49581vsiafpjrb3q76w0i3-example.txt";
    const SOURCE_NAR: &str = "sha256:0g5zlrilklcqa8vajq0sii9vbmniinyfgwfbyg07mhrqn1fifmqy";
    const FILE: &str = "sha256:1pj8vs3bd98cd2n05wz4lcrjn70n82sfbhmac7488738m1806m8k";
    const DERIVATION_FILE: &str = "sha256:1dk2x2r3sv1acvzyqx6p04bcaci1mhj5yffwpa1nsg7q1ixl1m90";

    fn new(ca: String, references: &[&str]) -> NewPath {
        NewPath {
            object: ObjectId(uuid::Uuid::nil()),
            nar_hash: SOURCE_NAR.parse().unwrap(),
            nar_size: 1,
            references: references.iter().map(|r| r.parse().unwrap()).collect(),
            ca: Some(ca),
        }
    }

    fn check(path: &str, new: &NewPath, file: &str) -> Result<(), ContentAddressError> {
        check_content_address(&path.parse().unwrap(), new, file.parse().ok())
    }

    #[test]
    fn real_paths_are_accepted() {
        let source = new(format!("fixed:r:{SOURCE_NAR}"), &[]);
        assert_eq!(check(SOURCE, &source, FILE), Ok(()));
        let flat = new(format!("fixed:{FILE}"), &[]);
        assert_eq!(check(FLAT, &flat, FILE), Ok(()));
        let derivation = new(format!("text:{DERIVATION_FILE}"), &[DERIVATION_INPUT]);
        assert_eq!(check(DERIVATION, &derivation, DERIVATION_FILE), Ok(()));
    }

    /// From a lock file, and what Nix made of it.
    #[test]
    fn a_flake_input_has_the_path_that_nix_uses() {
        let hash = "sha256-2rvXFYkA23euPm2t5DRYd3QPDFRqZ29gRciOCJCUpuU=";
        assert_eq!(
            source_path(hash.parse().unwrap()).as_str(),
            "zimbf2mqc7ky8x7z0mj9m8idm3m0pv9s-source"
        );
    }

    #[test]
    fn other_contents_are_refused() {
        let wrong = Err(ContentAddressError::WrongContents);
        let source = new(format!("fixed:r:{FILE}"), &[]);
        assert_eq!(check(SOURCE, &source, FILE), wrong);
        let derivation = new(format!("text:{DERIVATION_FILE}"), &[DERIVATION_INPUT]);
        assert_eq!(check(DERIVATION, &derivation, FILE), wrong);
        assert_eq!(check(DERIVATION, &derivation, "not a file"), wrong);
    }

    #[test]
    fn another_name_or_other_references_are_refused() {
        let source = new(format!("fixed:r:{SOURCE_NAR}"), &[]);
        let renamed = SOURCE.replace("example", "other");
        assert!(matches!(
            check(&renamed, &source, FILE),
            Err(ContentAddressError::WrongPath(_))
        ));
        let derivation = new(format!("text:{DERIVATION_FILE}"), &[]);
        assert!(matches!(
            check(DERIVATION, &derivation, DERIVATION_FILE),
            Err(ContentAddressError::WrongPath(_))
        ));
    }

    #[test]
    fn a_path_without_a_usable_address_is_refused() {
        let unsupported = Err(ContentAddressError::Unsupported);
        let mut none = new(String::new(), &[]);
        assert_eq!(check(SOURCE, &none, FILE), unsupported);
        none.ca = None;
        assert_eq!(check(SOURCE, &none, FILE), unsupported);
        let sha1 = new("fixed:r:sha1:abc".into(), &[]);
        assert_eq!(check(SOURCE, &sha1, FILE), unsupported);
    }
}
