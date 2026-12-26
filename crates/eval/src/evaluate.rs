use std::io;
use std::process::Stdio;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::Command;

use crate::Output;
use crate::output::Line;
use crate::select::select;
use nixsmith_core::shorten_reason;

/// The most that nix-eval-jobs may write about one output. A flake decides how long its errors are.
const MAX_OUTPUT: usize = 16 * 1024 * 1024;
/// The most of what Nix prints that is in memory at once. More than what is shown of an error.
const MAX_PRINTED: usize = 64 * 1024;

/// What to evaluate.
#[derive(Clone, Debug)]
pub struct Evaluation {
    pub flake: String,
    pub kinds: Vec<String>,
    pub systems: Vec<String>,
    pub features: Vec<String>,
    pub workers: usize,
    /// For each worker, in MiB.
    pub memory: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum EvaluationError {
    #[error("could not run nix-eval-jobs")]
    Run(#[from] io::Error),
    /// The flake as a whole is unusable.
    #[error("{0}")]
    Flake(String),
    #[error("nix-eval-jobs wrote something unexpected")]
    Output(#[from] serde_json::Error),
}

/// Evaluates each output on its own, so one that is broken does not stop the others. Calls `log`
/// with each line that Nix prints meanwhile.
pub async fn evaluate(
    evaluation: &Evaluation,
    log: &dyn Fn(&str),
) -> Result<Vec<Output>, EvaluationError> {
    let mut child = Command::new("nix-eval-jobs")
        .args(["--flake", &evaluation.flake])
        .args(["--select", &select(&evaluation.kinds, &evaluation.systems)])
        .args(["--workers", &evaluation.workers.to_string()])
        .args(["--max-memory-size", &evaluation.memory.to_string()])
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(io::Error::from(io::ErrorKind::BrokenPipe).into());
    };
    let (outputs, printed, status) = tokio::try_join!(
        read_outputs(stdout, evaluation),
        async { Ok(pass_on(stderr, log).await?) },
        async { Ok(child.wait().await?) },
    )?;
    if !status.success() {
        let mut errors = shorten_reason(&printed);
        if errors.is_empty() {
            errors = format!("nix-eval-jobs stopped with {status}");
        }
        return Err(EvaluationError::Flake(errors));
    }
    Ok(outputs?)
}

/// Reads what nix-eval-jobs found, one line for each output. The inner error is about a line that
/// makes no sense, such as the last one of a program that was killed.
async fn read_outputs(
    from: impl AsyncRead + Unpin,
    evaluation: &Evaluation,
) -> Result<Result<Vec<Output>, serde_json::Error>, EvaluationError> {
    let mut from = BufReader::new(from);
    let (mut outputs, mut line) = (Vec::new(), Vec::new());
    while read_line(&mut from, MAX_OUTPUT, &mut line).await? {
        if line.len() == MAX_OUTPUT && !line.ends_with(b"\n") {
            let limit = MAX_OUTPUT / 1024 / 1024;
            let problem = format!("The name or error of an output is larger than {limit} MiB");
            return Err(EvaluationError::Flake(problem));
        }
        if line != b"\n" {
            let line = serde_json::from_slice(&line);
            outputs.push(
                line.map(|line: Line| line.into_output(&evaluation.systems, &evaluation.features)),
            );
        }
    }
    Ok(outputs.into_iter().collect())
}

/// Calls `log` with each line, in pieces if it is very long. Returns the last of them.
async fn pass_on(from: impl AsyncRead + Unpin, log: &dyn Fn(&str)) -> io::Result<String> {
    let mut from = BufReader::new(from);
    let (mut last, mut line) = (String::new(), Vec::new());
    while read_line(&mut from, MAX_PRINTED, &mut line).await? {
        let text = String::from_utf8_lossy(&line);
        log(&text);
        last += &text;
        if last.len() > 2 * MAX_PRINTED {
            let start = last.ceil_char_boundary(last.len() - MAX_PRINTED);
            last.drain(..start);
        }
    }
    Ok(last)
}

/// Reads the next line, or that much of it. Returns false at the end.
async fn read_line(
    from: &mut (impl AsyncBufRead + Unpin),
    max: usize,
    line: &mut Vec<u8>,
) -> io::Result<bool> {
    line.clear();
    let mut from = from.take(max as u64);
    Ok(from.read_until(b'\n', line).await? > 0)
}

#[cfg(test)]
#[path = "evaluate_test.rs"]
mod tests;
