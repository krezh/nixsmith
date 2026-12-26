use std::path::Path;
use std::process::Stdio;

use nixsmith_client::LocalStoreError;
use nixsmith_core::StorePath;
use tokio::process::Command;

/// The store paths of something that the user named: a path such as `./result`, or a flake output
/// such as `.#hello`. Fails if it is not built.
pub async fn find_result(result: &str) -> Result<Vec<StorePath>, LocalStoreError> {
    if let Some(path) = linked_path(Path::new(result)) {
        return Ok(vec![path]);
    }
    let output = Command::new("nix")
        .args(["--extra-experimental-features", "nix-command flakes"])
        .arg("path-info")
        // Finding a result never builds anything. The flake's own settings could allow it again.
        .args(["--no-allow-import-from-derivation"])
        .args(["--option", "accept-flake-config", "false"])
        .arg("--")
        .arg(result)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await?;
    if !output.status.success() {
        let errors = String::from_utf8_lossy(&output.stderr);
        return Err(LocalStoreError::Failed(errors.trim().into()));
    }
    let paths = String::from_utf8_lossy(&output.stdout);
    let paths = paths.lines().map(|line| {
        let path = line.trim().parse();
        path.map_err(|error| LocalStoreError::Failed(format!("{error}")))
    });
    paths.collect()
}

/// The store path that a file is in, after following links.
fn linked_path(path: &Path) -> Option<StorePath> {
    let real = path.canonicalize().ok()?;
    let inside = real.strip_prefix("/nix/store").ok()?;
    inside.iter().next()?.to_str()?.parse().ok()
}
