use std::fmt;
use std::str::FromStr;

use nixsmith_core::{PathInfo, StorePath};
use nixsmith_store::CachedPath;

use crate::SigningKey;

/// The answer to a request for a path, in the text format of Nix's binary caches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NarInfo {
    pub info: PathInfo,
    /// Lines about the file, which only the client that downloads it needs.
    file: Vec<(&'static str, String)>,
    pub signatures: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the narinfo has no valid {0}")]
pub struct InvalidNarInfo(&'static str);

impl NarInfo {
    pub fn new(cached: &CachedPath, keys: &[SigningKey]) -> Self {
        Self {
            info: cached.info.clone(),
            file: vec![
                ("URL", format!("nar/{}.nar.zst", cached.object.0.simple())),
                ("Compression", "zstd".into()),
                ("FileSize", cached.file_size.to_string()),
            ],
            signatures: keys.iter().map(|key| key.sign(&cached.info)).collect(),
        }
    }

    /// Where the NAR is, seen from the address of the cache.
    pub(crate) fn file_url(&self) -> Option<&str> {
        self.line("URL")
    }

    /// Nix takes bzip2 if it is left out.
    pub(crate) fn compression(&self) -> &str {
        self.line("Compression").unwrap_or("bzip2")
    }

    fn line(&self, name: &str) -> Option<&str> {
        let mut lines = self.file.iter();
        let (_, value) = lines.find(|(key, _)| *key == name)?;
        Some(value)
    }
}

impl fmt::Display for NarInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let info = &self.info;
        let references: Vec<&str> = info.references.iter().map(StorePath::as_str).collect();
        writeln!(f, "StorePath: {}", info.path.full())?;
        for (name, value) in &self.file {
            writeln!(f, "{name}: {value}")?;
        }
        writeln!(f, "NarHash: {}", info.nar_hash)?;
        writeln!(f, "NarSize: {}", info.nar_size)?;
        writeln!(f, "References: {}", references.join(" "))?;
        if let Some(ca) = &info.ca {
            writeln!(f, "CA: {ca}")?;
        }
        for signature in &self.signatures {
            writeln!(f, "Sig: {signature}")?;
        }
        Ok(())
    }
}

impl FromStr for NarInfo {
    type Err = InvalidNarInfo;

    fn from_str(text: &str) -> Result<Self, InvalidNarInfo> {
        let values = |name: &'static str| {
            text.lines().filter_map(move |line| {
                let (key, value) = line.split_once(':')?;
                (key == name).then_some(value.trim())
            })
        };
        let one = |name| values(name).next().ok_or(InvalidNarInfo(name));
        // cache.nixos.org leaves the line out if there are none.
        let references = values("References")
            .flat_map(str::split_whitespace)
            .map(|r| r.parse().map_err(|_| InvalidNarInfo("References")))
            .collect::<Result<_, _>>()?;
        let mut file = Vec::new();
        for name in ["URL", "Compression"] {
            file.extend(values(name).next().map(|value| (name, value.into())));
        }
        Ok(Self {
            info: PathInfo {
                path: parse(one("StorePath")?, "StorePath")?,
                nar_hash: parse(one("NarHash")?, "NarHash")?,
                nar_size: parse(one("NarSize")?, "NarSize")?,
                references,
                ca: values("CA").next().map(Into::into),
            },
            file,
            signatures: values("Sig").map(Into::into).collect(),
        })
    }
}

fn parse<T: FromStr>(text: &str, name: &'static str) -> Result<T, InvalidNarInfo> {
    text.parse().map_err(|_| InvalidNarInfo(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PublicKey;

    /// From cache.nixos.org, which proves that the signed text is the one Nix uses.
    const REAL: &str = include_str!("../tests/data/cache.nixos.org.narinfo");
    const KEY: &str = "cache.nixos.org-1:6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY=";

    #[test]
    fn a_real_signature_verifies() {
        let nar_info: NarInfo = REAL.parse().unwrap();
        let key: PublicKey = KEY.parse().unwrap();
        assert!(nar_info.info.references.len() > 1);
        assert!(key.verifies(&nar_info.info, &nar_info.signatures[0]));
    }

    #[test]
    fn the_references_can_be_left_out() {
        let text = include_str!("../tests/data/cache.nixos.org-no-references.narinfo");
        let nar_info: NarInfo = text.parse().unwrap();
        let key: PublicKey = KEY.parse().unwrap();
        assert!(nar_info.info.references.is_empty());
        assert!(key.verifies(&nar_info.info, &nar_info.signatures[0]));
    }

    #[test]
    fn incomplete_answers_are_refused() {
        let without = REAL.replace("NarHash", "Other");
        assert_eq!(without.parse::<NarInfo>(), Err(InvalidNarInfo("NarHash")));
        assert!("<html>".parse::<NarInfo>().is_err());
    }
}
