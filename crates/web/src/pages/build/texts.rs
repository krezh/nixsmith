use nixsmith_core::views::{OutputDetails, Period, WorkState};
use nixsmith_core::words::{duration, nixos_version, sentence, version, work_state};

use super::outputs::{Kind, Named};

/// Such as `Built in 12 s`.
pub fn took(what: &str, period: Period) -> String {
    match (period.started_at, period.finished_at) {
        (Some(start), Some(end)) => format!("{what} in {}", duration(end - start)),
        _ => what.into(),
    }
}

pub fn state_text(output: &OutputDetails) -> String {
    match output.state {
        WorkState::Succeeded => took("Built", output.progress.period),
        WorkState::Waiting if output.waits_for.total > 0 => {
            let first = output.waits_for.first.iter();
            let first: Vec<&str> = first.map(|path| without_version(path)).collect();
            let total = usize::try_from(output.waits_for.total).unwrap_or(usize::MAX);
            format!("Waiting for {}", several(&first, total))
        }
        WorkState::Waiting => "Waiting for a pod".into(),
        WorkState::DependencyFailed if let Some(path) = &output.failed_derivation => {
            format!("Not built, {} failed", without_version(path))
        }
        state => work_state(state).into(),
    }
}

/// Such as `mars, venus and 3 more`. `names` has at least the first three of them.
pub fn several(names: &[impl AsRef<str>], total: usize) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match names.as_slice() {
        [first, second, ..] if total > 3 => format!("{first}, {second} and {} more", total - 2),
        [all @ .., last] if !all.is_empty() => format!("{} and {last}", all.join(", ")),
        names => names.join(", "),
    }
}

pub fn version_text(output: &Named) -> Option<String> {
    let derivation = output.details.derivation.as_deref()?;
    match output.kind {
        Kind::System => nixos_version(derivation),
        _ => version(derivation).map(Into::into),
    }
}

/// Why an output is not there.
pub fn reason(output: &OutputDetails) -> String {
    let reason = output.reason.as_deref().map(str::trim);
    // Nix puts the actual problem at the end.
    let reason = reason.and_then(|reason| reason.lines().last());
    let reason = reason.map(|line| sentence(line.trim()));
    match (output.state, output.failed_derivation.as_deref()) {
        (WorkState::DependencyFailed, Some(path)) => {
            format!("It needs {}, which failed", name_of(path))
        }
        (WorkState::DependencyFailed, None) => {
            reason.unwrap_or_else(|| "Something that it needs failed".into())
        }
        (WorkState::Failed, _) => reason.unwrap_or_else(|| "The build of it failed".into()),
        (WorkState::Cancelled, _) => reason.unwrap_or_else(|| "The build was cancelled".into()),
        (WorkState::Skipped, _) => reason.unwrap_or_else(|| "No pod can build it".into()),
        _ => String::new(),
    }
}

/// `hello` for `<hash>-hello-2.12.drv`.
fn without_version(path: &str) -> &str {
    let name = name_of(path);
    let version = version(path).and_then(|version| name.strip_suffix(version));
    version.map_or(name, |name| name.trim_end_matches('-'))
}

/// `hello-2.12` for `<hash>-hello-2.12.drv`.
fn name_of(path: &str) -> &str {
    let name = path.split_once('-').map_or(path, |(_, name)| name);
    name.strip_suffix(".drv").unwrap_or(name)
}
