use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use sha2::{Digest, Sha256};

use crate::content_address::{hex, named_path};
use crate::{Derivation, Sha256Hash, StorePath};

/// What stands for a derivation when Nix calculates the output paths of one that needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputHash {
    pub hash: Sha256Hash,
    /// Follows from the contents of the output, not from how it is made.
    pub is_fixed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OutputPathError {
    #[error("{0} is unknown")]
    UnknownInput(StorePath),
    #[error("a hash known before building is only possible for a single output called \"out\"")]
    Fixed,
    #[error("the output \"{name}\" should be {expected}")]
    Wrong { name: String, expected: String },
}

impl Derivation {
    /// Checks that the output paths are the ones that Nix gives them. Without this, a derivation
    /// could claim the path of another package.
    ///
    /// `contents` is the `.drv` file. The function returns what this one is as an input.
    pub fn check_outputs(
        &self,
        path: &StorePath,
        contents: &[u8],
        input_hash: impl Fn(&StorePath) -> Option<InputHash>,
    ) -> Result<InputHash, OutputPathError> {
        let name = path.name();
        let name = name.strip_suffix(".drv").unwrap_or(name);
        if self.outputs.values().any(|out| out.fixed_hash.is_some()) {
            return self.check_fixed(name);
        }

        let inputs = self.hashed_inputs(input_hash)?;
        let without_paths = self.text(contents, &inputs, false);
        let digest = hex(&Sha256::digest(without_paths));
        for (output, known) in &self.outputs {
            let full_name = match output.as_str() {
                "out" => name.to_string(),
                other => format!("{name}-{other}"),
            };
            let expected = named_path(&format!("output:{output}:sha256:{digest}"), &full_name);
            check(output, &known.path, expected)?;
        }
        let with_paths = self.text(contents, &inputs, true);
        Ok(InputHash {
            hash: Sha256Hash(Sha256::digest(with_paths).into()),
            is_fixed: false,
        })
    }

    fn check_fixed(&self, name: &str) -> Result<InputHash, OutputPathError> {
        let output = self.outputs.get("out").filter(|_| self.outputs.len() == 1);
        let output = output.ok_or(OutputPathError::Fixed)?;
        let hash = output.fixed_hash.as_deref().ok_or(OutputPathError::Fixed)?;
        // Another formula, and only for experimental features.
        if hash.starts_with("text:") {
            return Err(OutputPathError::Fixed);
        }
        let digest = if let Some(hash) = hash.strip_prefix("r:sha256:") {
            format!("source:sha256:{hash}")
        } else {
            let inner = Sha256::digest(format!("fixed:out:{hash}:"));
            format!("output:out:sha256:{}", hex(&inner))
        };
        check("out", &output.path, named_path(&digest, name))?;
        let identity = format!("fixed:out:{hash}:{}", output.path.full());
        Ok(InputHash {
            hash: Sha256Hash(Sha256::digest(identity).into()),
            is_fixed: true,
        })
    }

    /// The list of inputs, with hashes in place of their paths.
    fn hashed_inputs(
        &self,
        input_hash: impl Fn(&StorePath) -> Option<InputHash>,
    ) -> Result<String, OutputPathError> {
        // Different derivations can have the same hash, and count as one then.
        let mut inputs = BTreeMap::<_, BTreeSet<&str>>::new();
        for (path, names) in &self.inputs {
            let input = input_hash(path);
            let input = input.ok_or_else(|| OutputPathError::UnknownInput(path.clone()))?;
            let known = inputs.entry(input.hash.0).or_default();
            if input.is_fixed {
                known.insert("out");
            } else {
                known.extend(names.iter().map(String::as_str));
            }
        }
        let inputs = inputs.iter().map(|(hash, names)| {
            let names: Vec<String> = names.iter().map(|name| format!("\"{name}\"")).collect();
            format!("(\"{}\",[{}])", hex(hash), names.join(","))
        });
        Ok(format!("[{}]", inputs.collect::<Vec<_>>().join(",")))
    }

    /// The `.drv` file with other inputs, and with or without its own output paths.
    fn text(&self, contents: &[u8], inputs: &str, with_paths: bool) -> Vec<u8> {
        let mut outputs = String::new();
        for (name, output) in &self.outputs {
            let comma = if outputs.is_empty() { "" } else { "," };
            let path = if with_paths {
                output.path.full()
            } else {
                String::new()
            };
            let _ = write!(outputs, "{comma}(\"{name}\",\"{path}\",\"\",\"\")");
        }
        let mut text = format!("Derive([{outputs}],{inputs}").into_bytes();
        let mut position = self.layout.inputs.end;
        if !with_paths {
            for value in &self.layout.output_variables {
                text.extend_from_slice(&contents[position..value.start]);
                text.extend_from_slice(b"\"\"");
                position = value.end;
            }
        }
        text.extend_from_slice(&contents[position..]);
        text
    }
}

fn check(name: &str, path: &StorePath, expected: String) -> Result<(), OutputPathError> {
    if path.as_str() == expected {
        return Ok(());
    }
    Err(OutputPathError::Wrong {
        name: name.into(),
        expected,
    })
}
