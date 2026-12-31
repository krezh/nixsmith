use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::process::Stdio;

use serde_json::Value;
use tokio::process::Command;

const CACHES: &str = "extra-substituters";
const KEYS: &str = "extra-trusted-public-keys";

/// The settings that a flake may have, each with the one that is used for it. Lists only add to
/// those of Nixsmith. Any other setting could weaken the sandbox or read the pod's tokens.
const ALLOWED: [(&str, &str); 7] = [
    ("substituters", CACHES),
    (CACHES, CACHES),
    ("trusted-public-keys", KEYS),
    (KEYS, KEYS),
    ("experimental-features", "extra-experimental-features"),
    ("extra-experimental-features", "extra-experimental-features"),
    (
        "allow-import-from-derivation",
        "allow-import-from-derivation",
    ),
];

/// What is used of the `nixConfig` of a flake.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlakeConfig {
    /// Each setting with its value, as in Nix's own settings.
    pub settings: Vec<(String, String)>,
    /// The names of those that are not used.
    pub ignored: Vec<String>,
}

impl FlakeConfig {
    /// Reads it without evaluating the rest of the flake. A flake that cannot be read has none,
    /// since its evaluation tells what is wrong with it.
    pub async fn read(repo: &Path, commit: &str) -> io::Result<Self> {
        let expression = format!(
            "(import ((builtins.fetchGit {{ url = \"file://{}\"; rev = \"{commit}\"; \
             shallow = true; }}).outPath + \"/flake.nix\")).nixConfig or {{ }}",
            repo.display()
        );
        let output = Command::new("nix")
            .args(["eval", "--json", "--expr", &expression])
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await?;
        let settings = output.status.success().then_some(output.stdout);
        let settings = settings.and_then(|json| serde_json::from_slice(&json).ok());
        Ok(settings.map(Self::from_json).unwrap_or_default())
    }

    fn from_json(given: BTreeMap<String, Value>) -> Self {
        let mut settings: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut ignored = Vec::new();
        for (name, value) in given {
            match ALLOWED.iter().find(|(allowed, _)| *allowed == name) {
                Some((_, used)) => settings.entry(used).or_default().extend(words(&value)),
                None => ignored.push(name),
            }
        }
        if let Some(caches) = settings.get_mut(CACHES) {
            // Others are stores on this machine, or need SSH.
            caches.retain(|url| url.starts_with("https://") || url.starts_with("http://"));
        }
        let settings = settings.into_iter();
        Self {
            settings: settings
                .map(|(name, values)| (name.into(), values.join(" ")))
                .collect(),
            ignored,
        }
    }

    /// The addresses of the caches that it names.
    pub fn caches(&self) -> Vec<String> {
        self.list(CACHES)
    }

    pub fn public_keys(&self) -> Vec<String> {
        self.list(KEYS)
    }

    fn list(&self, name: &str) -> Vec<String> {
        let settings = self.settings.iter();
        settings
            .filter(|(setting, _)| setting == name)
            .flat_map(|(_, value)| value.split_whitespace().map(Into::into))
            .collect()
    }
}

/// A list can also be one text with spaces, as in Nix's settings.
fn words(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => text.split_whitespace().map(Into::into).collect(),
        Value::Array(values) => values.iter().flat_map(words).collect(),
        Value::Bool(_) | Value::Number(_) => vec![value.to_string()],
        Value::Null | Value::Object(_) => vec![],
    }
}

#[cfg(test)]
#[path = "flake_config_test.rs"]
mod tests;
