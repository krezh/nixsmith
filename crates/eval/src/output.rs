use std::io;

use evix::Event;
use nixsmith_core::{Derivation, StorePath, shorten_reason};

use crate::EvaluationError;

/// What `select.nix` says about anything that cannot be built.
const NOT_A_PACKAGE: &str = "error: it is not a package";

/// A flake output, and what evaluating it gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Found {
        attribute: String,
        derivation: StorePath,
    },
    Failed {
        attribute: String,
        reason: String,
    },
    Skipped {
        attribute: String,
        reason: String,
    },
}

/// Tells which outputs can be built.
pub(crate) struct Offer<'a> {
    pub systems: &'a [String],
    pub features: &'a [String],
    /// In MiB, for each output.
    pub memory: u64,
}

impl Offer<'_> {
    /// Returns nothing for what cannot be built, such as a set of other outputs. The function
    /// returns the contents of a `.drv` file.
    pub fn output(
        &self,
        event: Event,
        read: impl Fn(&StorePath) -> io::Result<Vec<u8>>,
    ) -> Result<Option<Output>, EvaluationError> {
        let (path, system, found) = match event {
            Event::Derivation(found) => (found.attr_path, Some(found.system), Ok(found.drv_path)),
            Event::Error(error) => (error.attr_path, None, Err(error.error)),
            Event::AttrSet { .. } => return Ok(None),
        };
        // The first name is that of the flake itself in `select.nix`.
        let path = path.get(1..).unwrap_or_default();
        let attribute = attribute(path);
        // Outputs for other systems were not evaluated at all.
        let system = system.or_else(|| match path {
            [kind, system, ..] if kind != "nixosConfigurations" => Some(system.clone()),
            _ => None,
        });
        if let Some(system) = system.filter(|system| !self.systems.contains(system)) {
            let reason = format!("No builder supports the system {system}");
            return Ok(Some(Output::Skipped { attribute, reason }));
        }
        let derivation = found.map(|path| {
            let derivation: StorePath = path.parse().ok()?;
            let contents = read(&derivation).ok()?;
            Some((derivation, contents))
        });
        let (derivation, contents) = match derivation {
            Ok(Some(found)) => found,
            // A flake can claim any path.
            Ok(None) => {
                let reason = "Its derivation does not exist".into();
                return Ok(Some(Output::Failed { attribute, reason }));
            }
            Err(error) => {
                let reason = self.reason(&error);
                if path.is_empty() {
                    return Err(EvaluationError::Flake(without_trace(&reason).into()));
                }
                return Ok(Some(Output::Failed { attribute, reason }));
            }
        };
        if let Some(feature) = self.missing_feature(&derivation, &contents) {
            let reason = format!("No builder offers the feature {feature}");
            return Ok(Some(Output::Skipped { attribute, reason }));
        }
        Ok(Some(Output::Found {
            attribute,
            derivation,
        }))
    }

    /// What is wrong with a derivation that cannot be read is found out later.
    fn missing_feature(&self, path: &StorePath, contents: &[u8]) -> Option<String> {
        let derivation = Derivation::read(path, contents).ok()?;
        let mut required = derivation.required_features.into_iter();
        required.find(|feature| !self.features.contains(feature))
    }

    fn reason(&self, error: &str) -> String {
        if is_out_of_memory(error) {
            let memory = self.memory;
            return format!("Its evaluation needs more than {memory} MiB of memory");
        }
        let reason = shorten_reason(nix_error(error));
        // Its stack trace only has places in `select.nix`.
        match reason.ends_with(NOT_A_PACKAGE) {
            true => "It is not a package".into(),
            false => reason,
        }
    }
}

/// The name of an output, as it is written after `nix build .#`.
fn attribute(path: &[String]) -> String {
    let names = path.iter().map(|name| match name.contains(['.', '"']) {
        true => format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\"")),
        false => name.clone(),
    });
    names.collect::<Vec<_>>().join(".")
}

/// Leaves out what the bindings put before an error of Nix.
fn nix_error(error: &str) -> &str {
    if let Some(error) = error.strip_prefix("Unknown error: ") {
        return error;
    }
    let Some(error) = error.strip_prefix("Evaluation error: ") else {
        return error;
    };
    // The name of the error in Nix's code.
    match error.split_once("] ") {
        Some((name, error)) if name.starts_with('[') => error,
        _ => error,
    }
}

/// Leaves out the stack trace. Before a flake is read, it only has places in `select.nix`.
fn without_trace(reason: &str) -> &str {
    // A long one has lost its start.
    let has_trace = reason.starts_with("error:\n") || reason.starts_with('…');
    let start = reason.find("\n       error: ").filter(|_| has_trace);
    start.map_or(reason, |start| reason[start..].trim_start())
}

/// Nix says so itself, or the worker stops. An exception only gets as far as Rust if there is no
/// memory left to keep its message.
fn is_out_of_memory(error: &str) -> bool {
    // How a program ends. What a flake prints starts with `trace:`.
    let last_words = [
        "fatal runtime error: Rust cannot catch foreign exceptions",
        "terminate called after throwing an instance of 'std::bad_alloc'",
        "memory allocation of ",
    ];
    let is_last_word = |line: &str| last_words.iter().any(|words| line.starts_with(words));
    if error.starts_with("worker ")
        && let Some((_, printed)) = error.split_once("\nworker stderr:\n")
    {
        return printed.lines().any(is_last_word);
    }
    // Errors of a flake have another `error:` before it.
    let context = error
        .trim_end()
        .strip_suffix("Unknown error: std::bad_alloc");
    context.is_some_and(|context| !context.contains("error:"))
}

#[cfg(test)]
#[path = "output_test.rs"]
mod tests;
