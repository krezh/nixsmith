use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use nixsmith_core::EvaluationJob;
use tokio::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("could not run git")]
    Run(#[from] io::Error),
    #[error("git could not fetch the commit: {0}")]
    Failed(String),
}

/// Fetches only the commit itself, through the server. Git finds the token in the netrc file.
pub async fn fetch(job: &EvaluationJob, work: &Path) -> Result<PathBuf, SourceError> {
    let source = work.join("source");
    let url = format!("{}/git/repo.git", job.server);
    let folder = source.to_string_lossy().into_owned();
    git(work, &["init", "--quiet", &folder]).await?;
    git(
        work,
        &[
            "-C",
            &folder,
            "fetch",
            "--quiet",
            "--depth=1",
            &url,
            &job.commit,
        ],
    )
    .await?;
    git(
        work,
        &[
            "-C",
            &folder,
            "checkout",
            "--quiet",
            "--detach",
            "FETCH_HEAD",
        ],
    )
    .await?;
    Ok(source)
}

/// The first line of the commit's message.
pub async fn title(source: &Path, work: &Path) -> Result<String, SourceError> {
    let folder = source.to_string_lossy();
    let arguments = ["-C", &folder, "log", "-1", "--format=%s"];
    Ok(git(work, &arguments).await?.trim().into())
}

async fn git(home: &Path, arguments: &[&str]) -> Result<String, SourceError> {
    let output = Command::new("git")
        .args(arguments)
        .env("HOME", home)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await?;
    if !output.status.success() {
        let errors = String::from_utf8_lossy(&output.stderr);
        return Err(SourceError::Failed(errors.trim().into()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
