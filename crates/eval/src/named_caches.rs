use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::process::Stdio;

use serde_json::Value;
use tokio::process::Command;

/// The caches in a flake's `nixConfig`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamedCaches {
    pub urls: Vec<String>,
    pub public_keys: Vec<String>,
}

impl NamedCaches {
    /// Reads them without evaluating the rest of the flake. A flake that cannot be read names
    /// none, since its evaluation tells what is wrong with it.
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
        Ok(settings.map(Self::from_settings).unwrap_or_default())
    }

    fn from_settings(settings: HashMap<String, Value>) -> Self {
        let words = |name: &str| {
            let names = [name.to_owned(), format!("extra-{name}")];
            let values = names.iter().filter_map(|name| settings.get(name));
            values.flat_map(words).collect()
        };
        Self {
            urls: words("substituters"),
            public_keys: words("trusted-public-keys"),
        }
    }
}

/// A list can also be one text with spaces, as in Nix's settings.
fn words(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => text.split_whitespace().map(Into::into).collect(),
        Value::Array(values) => values.iter().flat_map(words).collect(),
        _ => vec![],
    }
}

#[cfg(test)]
#[path = "named_caches_test.rs"]
mod tests;
