use nixsmith_core::plain_text;
use nixsmith_core::views::Warning;

/// What Nix puts before each.
const START: &str = "evaluation warning:";
/// The log has all of them, also those that are left out here.
const MOST: usize = 100;
/// In bytes.
const LONGEST: usize = 4096;

/// Collects what a flake warns about, each only once.
#[derive(Debug, Default)]
pub struct Warnings {
    found: Vec<Warning>,
}

impl Warnings {
    /// Takes a line that Nix printed, which can be anything.
    pub fn read(&mut self, line: &str) {
        let line = plain_text(line);
        let Some(text) = line.trim().strip_prefix(START).map(str::trim_start) else {
            return;
        };
        let text = &text[..text.floor_char_boundary(LONGEST)];
        if text.is_empty() {
            return;
        }
        let has_room = self.found.len() < MOST;
        match self.found.iter_mut().find(|warning| warning.text == text) {
            Some(warning) => warning.times += 1,
            None if has_room => self.found.push(Warning {
                text: text.to_owned(),
                times: 1,
            }),
            None => {}
        }
    }

    /// In the order in which they came.
    pub fn found(self) -> Vec<Warning> {
        self.found
    }
}

#[cfg(test)]
#[path = "warnings_test.rs"]
mod tests;
