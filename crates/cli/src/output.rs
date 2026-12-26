use std::io::{self, ErrorKind, IsTerminal, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use nixsmith_core::plain_text;
use serde::Serialize;

use crate::problem::Problem;

/// In seconds since 1970.
pub fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs().cast_signed())
}

pub fn print(text: &str) -> Result<(), Problem> {
    print_bytes(text.as_bytes())
}

pub fn print_json(value: &impl Serialize) -> Result<(), Problem> {
    let json = serde_json::to_string_pretty(value).map_err(|e| Problem::Output(e.into()))?;
    print(&format!("{json}\n"))
}

fn print_bytes(bytes: &[u8]) -> Result<(), Problem> {
    let mut stdout = io::stdout().lock();
    let written = stdout.write_all(bytes).and_then(|()| stdout.flush());
    written.map_err(|error| match error.kind() {
        ErrorKind::BrokenPipe => Problem::Closed,
        _ => Problem::Output(error),
    })
}

/// The result of a command that waited for a build. It also counts if nobody read what was
/// printed, such as after `| head`.
pub fn result(printed: Result<(), Problem>, is_success: bool) -> Result<bool, Problem> {
    match printed {
        Ok(()) | Err(Problem::Closed) => Ok(is_success),
        Err(problem) => Err(problem),
    }
}

/// Tells something to whoever ran the command, next to the actual output. Much of it comes from
/// the server.
pub fn say(text: &str) {
    say_to(&mut io::stderr().lock(), text);
}

fn say_to(output: &mut impl Write, text: &str) {
    // There is nobody left to tell if this fails.
    writeln!(output, "{}", safe_text(text)).ok();
}

/// Leaves out everything that could control a terminal. Builds and commits decide what is in logs
/// and titles.
pub fn safe_text(text: &str) -> String {
    let mut text = plain_text(text);
    text.retain(|letter| !letter.is_control() || matches!(letter, '\n' | '\t'));
    text
}

/// Prints a log. In a terminal only as safe text, and otherwise exactly as it is.
pub struct LogPrinter {
    is_terminal: bool,
    /// The start of a line whose end has not arrived.
    rest: Vec<u8>,
}

impl LogPrinter {
    pub fn new() -> Self {
        Self {
            is_terminal: io::stdout().is_terminal(),
            rest: Vec::new(),
        }
    }

    pub fn add(&mut self, bytes: &[u8]) -> Result<(), Problem> {
        if !self.is_terminal {
            return print_bytes(bytes);
        }
        self.rest.extend_from_slice(bytes);
        let end = self.rest.iter().rposition(|byte| *byte == b'\n');
        let Some(end) = end else { return Ok(()) };
        let lines: Vec<u8> = self.rest.drain(..=end).collect();
        print(&safe_text(&String::from_utf8_lossy(&lines)))
    }

    pub fn finish(self) -> Result<(), Problem> {
        print(&safe_text(&String::from_utf8_lossy(&self.rest)))
    }
}

#[cfg(test)]
#[path = "output_test.rs"]
mod tests;
