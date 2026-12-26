use std::collections::{BTreeMap, HashSet};
use std::io;
use std::process::{Output, Stdio};

use nixsmith_core::{Sha256Hash, StorePath};
use serde::Deserialize;
use tokio::process::Command;

/// A path in this machine's Nix store.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPath {
    pub ca: Option<String>,
    pub nar_hash: Sha256Hash,
    pub references: Vec<StorePath>,
}

#[derive(Debug, thiserror::Error)]
pub enum LocalStoreError {
    #[error("could not run nix")]
    Run(#[from] io::Error),
    #[error("nix path-info failed: {0}")]
    Failed(String),
    #[error("nix path-info wrote something unexpected")]
    Output(#[from] serde_json::Error),
}

/// The paths and everything they refer to. Each one comes after what it refers to.
pub async fn closure(paths: &[StorePath]) -> Result<Vec<(StorePath, LocalPath)>, LocalStoreError> {
    let mut found: BTreeMap<StorePath, LocalPath> = BTreeMap::new();
    // More would not fit on one command line.
    for paths in paths.chunks(1000) {
        let mut output = path_info(paths, &["--json-format", "1"]).await?;
        // Lix and older versions of Nix only have one format.
        if !output.status.success() && errors(&output).contains("--json-format") {
            output = path_info(paths, &[]).await?;
        }
        if !output.status.success() {
            return Err(LocalStoreError::Failed(errors(&output).trim().into()));
        }
        found.extend(read(&output.stdout)?);
    }
    Ok(sort(&found))
}

async fn path_info(paths: &[StorePath], format: &[&str]) -> io::Result<Output> {
    Command::new("nix")
        .args(["--extra-experimental-features", "nix-command"])
        .args(["path-info", "--recursive", "--json"])
        .args(format)
        .args(paths.iter().map(StorePath::full))
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
}

fn errors(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Nix writes an object with the paths as names, and Lix a list.
fn read(json: &[u8]) -> Result<BTreeMap<StorePath, LocalPath>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Listed {
        path: StorePath,
        #[serde(flatten)]
        info: LocalPath,
    }
    if json.trim_ascii_start().starts_with(b"[") {
        let listed: Vec<Listed> = serde_json::from_slice(json)?;
        return Ok(listed.into_iter().map(|l| (l.path, l.info)).collect());
    }
    serde_json::from_slice(json)
}

fn sort(found: &BTreeMap<StorePath, LocalPath>) -> Vec<(StorePath, LocalPath)> {
    let mut done: HashSet<&StorePath> = HashSet::new();
    let mut sorted = Vec::new();
    let mut open: Vec<(&StorePath, bool)> = found.keys().map(|path| (path, false)).collect();
    while let Some((path, references_done)) = open.pop() {
        let Some(info) = found.get(path).filter(|_| !done.contains(path)) else {
            continue;
        };
        if references_done {
            done.insert(path);
            sorted.push((path.clone(), info.clone()));
        } else {
            open.push((path, true));
            let others = info.references.iter().filter(|other| *other != path);
            open.extend(others.map(|other| (other, false)));
        }
    }
    sorted
}

#[cfg(test)]
#[path = "local_store_test.rs"]
mod tests;
