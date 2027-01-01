use super::builds::first_line;

/// What went wrong, in one line. Nix adds the end of the log to its own reason, which says more
/// than that the builder failed.
pub fn failure(reason: &str) -> String {
    let log = reason.split_once(" log lines:\n").map(|(_, log)| log);
    let lines = log.unwrap_or_default().lines();
    let lines = lines.filter_map(|line| line.trim_start().strip_prefix('>'));
    let mut lines = lines.map(str::trim);
    let error = lines.clone().find(|line| is_error(line));
    let error = error.or_else(|| lines.clone().find(|line| mentions_failure(line)));
    let found = error.or_else(|| lines.rfind(|line| !line.is_empty()));
    found.map_or_else(|| first_line(reason), Into::into)
}

/// As compilers and most other tools write it.
fn is_error(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    line.contains("error:") || line.starts_with("error[")
}

fn mentions_failure(line: &str) -> bool {
    let mut words = line.split(|c: char| !c.is_alphanumeric());
    words.any(|word| {
        let known = ["error", "failed", "failure", "fatal"];
        known.iter().any(|known| word.eq_ignore_ascii_case(known))
    })
}

#[cfg(test)]
#[path = "failures_test.rs"]
mod tests;
