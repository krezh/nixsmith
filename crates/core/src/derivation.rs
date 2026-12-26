use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::derivation_text::{Reader, SyntaxError};
use crate::{ContentAddressError, StorePath, check_text};

/// What Nixsmith needs to know from a `.drv` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Derivation {
    pub outputs: BTreeMap<String, DerivationOutput>,
    /// The derivations it needs, and which of their outputs.
    pub inputs: BTreeMap<StorePath, BTreeSet<String>>,
    pub sources: BTreeSet<StorePath>,
    pub system: String,
    pub required_features: BTreeSet<String>,
    pub(crate) layout: Layout,
}

/// Where the parts are that do not count when Nix calculates output paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub inputs: Range<usize>,
    /// Values of the variables that hold the output paths.
    pub output_variables: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerivationOutput {
    pub path: StorePath,
    /// The hash of the contents if it is known before building, such as `sha256:<hex>`.
    pub fixed_hash: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DerivationError {
    #[error("it is not a derivation: {0}")]
    Syntax(#[from] SyntaxError),
    #[error("content-addressed derivations are not supported yet")]
    ContentAddressed,
    #[error("dynamic derivations are not supported")]
    Dynamic,
    #[error("the variable \"{0}\" does not hold the path of that output")]
    Variable(String),
    #[error(transparent)]
    Path(#[from] ContentAddressError),
}

impl Derivation {
    /// Reads a `.drv` file, and checks that its path belongs to these contents.
    pub fn read(path: &StorePath, contents: &[u8]) -> Result<Self, DerivationError> {
        let derivation = Self::parse(contents)?;
        check_text(path, contents, &derivation.references())?;
        Ok(derivation)
    }

    /// Everything that the `.drv` file refers to.
    pub fn references(&self) -> Vec<StorePath> {
        self.inputs.keys().chain(&self.sources).cloned().collect()
    }

    fn parse(contents: &[u8]) -> Result<Self, DerivationError> {
        if contents.starts_with(b"DrvWithVersion(") {
            return Err(DerivationError::Dynamic);
        }
        let mut reader = Reader::new(contents);
        let mut outputs = BTreeMap::new();
        let mut inputs = BTreeMap::new();
        let mut sources = BTreeSet::new();
        let mut required_features = BTreeSet::new();
        let mut is_content_addressed = false;
        let mut output_variables = Vec::new();
        let mut wrong_variable = None;

        reader.expect("Derive(")?;
        reader.list(|reader| {
            reader.expect("(")?;
            let name = reader.text()?;
            if !is_output_name(&name) || outputs.last_key_value().is_some_and(|(l, _)| *l >= name) {
                return Err(reader.error());
            }
            reader.expect(",")?;
            let path = reader.text()?;
            reader.expect(",")?;
            let algorithm = reader.text()?;
            reader.expect(",")?;
            let hash = reader.text()?;
            reader.expect(")")?;
            if path.is_empty() {
                is_content_addressed = true;
                return Ok(());
            }
            let output = DerivationOutput {
                path: reader.store_path(&path)?,
                fixed_hash: (!hash.is_empty()).then(|| format!("{algorithm}:{hash}")),
            };
            outputs.insert(name, output);
            Ok(())
        })?;
        reader.expect(",")?;
        let inputs_start = reader.position();
        reader.list(|reader| {
            reader.expect("(")?;
            let path = reader.text()?;
            let path = reader.store_path(&path)?;
            if inputs
                .last_key_value()
                .is_some_and(|(last, _)| *last >= path)
            {
                return Err(reader.error());
            }
            reader.expect(",")?;
            let mut names = BTreeSet::new();
            reader.list(|reader| {
                let name = reader.text()?;
                if !is_output_name(&name) || names.last().is_some_and(|last| *last >= name) {
                    return Err(reader.error());
                }
                names.insert(name);
                Ok(())
            })?;
            reader.expect(")")?;
            inputs.insert(path, names);
            Ok(())
        })?;
        let inputs_range = inputs_start..reader.position();
        reader.expect(",")?;
        reader.list(|reader| {
            let path = reader.text()?;
            sources.insert(reader.store_path(&path)?);
            Ok(())
        })?;
        reader.expect(",")?;
        let system = reader.text()?;
        reader.expect(",")?;
        reader.bytes()?; // The builder.
        reader.expect(",")?;
        reader.list(|reader| reader.bytes().map(drop))?;
        reader.expect(",")?;
        let mut last_name = None;
        reader.list(|reader| {
            reader.expect("(")?;
            let name = reader.bytes()?;
            if last_name.as_ref().is_some_and(|last| *last >= name) {
                return Err(reader.error());
            }
            reader.expect(",")?;
            let value_start = reader.position();
            let value = reader.bytes()?;
            let value_range = value_start..reader.position();
            reader.expect(")")?;
            let output = std::str::from_utf8(&name).ok().and_then(|n| outputs.get(n));
            if let Some(DerivationOutput { path, .. }) = output {
                output_variables.push(value_range);
                if path.full().as_bytes() != value {
                    wrong_variable = Some(String::from_utf8_lossy(&name).into_owned());
                }
            }
            match name.as_slice() {
                b"requiredSystemFeatures" => {
                    let value = String::from_utf8_lossy(&value);
                    required_features.extend(value.split_whitespace().map(String::from));
                }
                b"__json" => required_features.extend(features_from_json(&value)),
                _ => {}
            }
            last_name = Some(name);
            Ok(())
        })?;
        reader.expect(")")?;
        reader.end()?;
        if is_content_addressed {
            return Err(DerivationError::ContentAddressed);
        }
        if let Some(name) = wrong_variable {
            return Err(DerivationError::Variable(name));
        }
        Ok(Self {
            outputs,
            inputs,
            sources,
            system,
            required_features,
            layout: Layout {
                inputs: inputs_range,
                output_variables,
            },
        })
    }
}

/// The same characters that a store path may have.
fn is_output_name(name: &str) -> bool {
    let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"+-._?=".contains(&byte);
    !name.is_empty() && name.bytes().all(is_allowed)
}

/// Derivations with structured attributes keep them all in one JSON value.
fn features_from_json(json: &[u8]) -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct Attributes {
        #[serde(default, rename = "requiredSystemFeatures")]
        required_system_features: Vec<String>,
    }
    serde_json::from_slice(json)
        .map_or_else(|_| Vec::new(), |a: Attributes| a.required_system_features)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &str = "0c0sl0qhy40dqmkvb0hl6hb8kv8dl0xb-hello";
    const INPUT: &str = "3hbrjkgv3m918g7dnzyv7pvyvpv3nc88-input.drv";
    const SOURCE: &str = "a6kh8214xw49581vsiafpjrb3q76w0i3-source";

    fn text(outputs: &str, environment: &str) -> Vec<u8> {
        format!(
            r#"Derive([{outputs}],[("/nix/store/{INPUT}",["dev","out"])],["/nix/store/{SOURCE}"],"x86_64-linux","/bin/sh",["-c","echo \"a\\n\""],[{environment}])"#
        )
        .into()
    }

    fn output() -> String {
        format!(r#"("out","/nix/store/{HELLO}","","")"#)
    }

    #[test]
    fn everything_needed_is_read() {
        let derivation = Derivation::parse(&text(&output(), "")).unwrap();
        assert_eq!(derivation.outputs["out"].path.as_str(), HELLO);
        assert_eq!(derivation.outputs["out"].fixed_hash, None);
        let names: Vec<_> = derivation.inputs[&INPUT.parse().unwrap()].iter().collect();
        assert_eq!(names, ["dev", "out"]);
        assert_eq!(derivation.sources.first().unwrap().as_str(), SOURCE);
        assert_eq!(derivation.system, "x86_64-linux");
        assert_eq!(derivation.references().len(), 2);
    }

    #[test]
    fn features_are_found_in_both_forms() {
        for environment in [
            r#"("requiredSystemFeatures","kvm big-parallel")"#,
            r#"("__json","{\"requiredSystemFeatures\":[\"big-parallel\",\"kvm\"],\"x\":1}")"#,
        ] {
            let derivation = Derivation::parse(&text(&output(), environment)).unwrap();
            let features: Vec<_> = derivation.required_features.iter().collect();
            assert_eq!(features, ["big-parallel", "kvm"]);
        }
    }

    #[test]
    fn a_variable_with_another_path_is_refused() {
        let right = format!(r#"("out","/nix/store/{HELLO}")"#);
        assert!(Derivation::parse(&text(&output(), &right)).is_ok());
        let wrong = format!(r#"("out","/nix/store/{SOURCE}")"#);
        assert_eq!(
            Derivation::parse(&text(&output(), &wrong)),
            Err(DerivationError::Variable("out".into()))
        );
    }

    #[test]
    fn names_that_appear_twice_are_refused() {
        let twice = format!("{0},{0}", output());
        assert!(Derivation::parse(&text(&twice, "")).is_err());
        assert!(Derivation::parse(&text(&output(), r#"("a","1"),("a","2")"#)).is_err());
    }

    #[test]
    fn a_fixed_output_has_its_hash() {
        let fixed = format!(r#"("out","/nix/store/{HELLO}","r:sha256","abc")"#);
        let derivation = Derivation::parse(&text(&fixed, "")).unwrap();
        let hash = derivation.outputs["out"].fixed_hash.as_deref();
        assert_eq!(hash, Some("r:sha256:abc"));
    }

    #[test]
    fn unsupported_kinds_are_named() {
        let floating = r#"("out","","r:sha256","")"#;
        assert_eq!(
            Derivation::parse(&text(floating, "")),
            Err(DerivationError::ContentAddressed)
        );
        assert_eq!(
            Derivation::parse(br#"DrvWithVersion("xp-dyn-drv",[])"#),
            Err(DerivationError::Dynamic)
        );
    }

    #[test]
    fn damaged_files_are_refused() {
        let good = text(&output(), "");
        for length in 0..good.len() {
            assert!(Derivation::parse(&good[..length]).is_err(), "{length}");
        }
        let mut longer = good;
        longer.push(b'x');
        assert!(Derivation::parse(&longer).is_err());
    }

    #[test]
    fn another_path_is_refused() {
        let path = "0c0sl0qhy40dqmkvb0hl6hb8kv8dl0xb-hello.drv"
            .parse()
            .unwrap();
        assert!(matches!(
            Derivation::read(&path, &text(&output(), "")),
            Err(DerivationError::Path(ContentAddressError::WrongPath(_)))
        ));
    }
}
