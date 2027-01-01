use nixsmith_core::plain_text;

/// The lines of a log as text without control characters.
pub fn log_lines(text: &str) -> Vec<String> {
    let text = plain_text(text);
    // Progress bars overwrite their line. Only the last state is worth reading.
    let last = |line: &str| {
        line.rsplit('\r')
            .find(|part| !part.is_empty())
            .map(Into::into)
    };
    let lines = text.lines().map(|line| last(line).unwrap_or_default());
    lines.collect()
}
