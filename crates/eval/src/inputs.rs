use std::io;
use std::path::Path;
use std::process::Stdio;

use nixsmith_core::{Sha256Hash, StorePath, source_path};
use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::Command;

/// The most of what Nix prints that is in memory at once.
const MAX_PRINTED: usize = 64 * 1024;

/// The largest lock file to read, in bytes.
const MAX_LOCK: u64 = 16 * 1024 * 1024;

/// How many inputs to fetch at the same time. Nix unpacks them in memory, and nixpkgs takes almost
/// 1 GiB.
const AT_ONCE: &str = "2";

/// Fetches the inputs of a flake into the store. In a program of its own, so that the memory this
/// takes is free again before the evaluation. Calls `log` with each line that Nix prints.
///
/// An input that cannot be fetched is no problem here. If the evaluation uses it, it tells.
pub async fn fetch_inputs(
    flake: &str,
    settings: &[(String, String)],
    log: &dyn Fn(&str),
) -> io::Result<()> {
    let options = settings
        .iter()
        .flat_map(|(name, value)| ["--option", name, value]);
    let mut child = Command::new("nix")
        .args(["flake", "prefetch-inputs", "--no-update-lock-file"])
        .args(options)
        .args(["--option", "http-connections", AT_ONCE, flake])
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    if let Some(printed) = child.stderr.take() {
        pass_on(printed, log).await?;
    }
    child.wait().await?;
    Ok(())
}

/// Those inputs of a flake that are in the store, by its lock file.
pub async fn fetched_inputs(repo: &Path) -> io::Result<Vec<StorePath>> {
    let path = repo.join("flake.lock");
    match tokio::fs::symlink_metadata(&path).await {
        // A link could lead to something without an end, such as `/dev/zero`.
        Ok(file) if !file.is_file() || file.len() > MAX_LOCK => return Ok(vec![]),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => return Err(error),
    }
    let lock = tokio::fs::read(path).await?;
    let mut paths = locked_paths(&lock);
    paths.retain(|path| Path::new(&path.full()).exists());
    Ok(paths)
}

/// Where Nix puts the inputs of a lock file. An unusable one has none.
fn locked_paths(lock: &[u8]) -> Vec<StorePath> {
    let lock: Value = serde_json::from_slice(lock).unwrap_or_default();
    let nodes = lock["nodes"].as_object();
    let hashes = nodes
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .filter_map(|node| node["locked"]["narHash"].as_str()?.parse().ok());
    let mut paths: Vec<StorePath> = hashes.map(|hash: Sha256Hash| source_path(hash)).collect();
    paths.sort_unstable();
    paths.dedup();
    paths
}

/// Calls `log` with each line, in pieces if it is very long.
async fn pass_on(from: impl AsyncRead + Unpin, log: &dyn Fn(&str)) -> io::Result<()> {
    let mut from = BufReader::new(from);
    let mut line = Vec::new();
    while read_line(&mut from, &mut line).await? {
        log(&String::from_utf8_lossy(&line));
    }
    Ok(())
}

/// Reads the next line, or as much of it as is allowed. Returns false at the end.
async fn read_line(from: &mut (impl AsyncBufRead + Unpin), line: &mut Vec<u8>) -> io::Result<bool> {
    line.clear();
    let mut from = from.take(MAX_PRINTED as u64);
    Ok(from.read_until(b'\n', line).await? > 0)
}

#[cfg(test)]
#[path = "inputs_test.rs"]
mod tests;
