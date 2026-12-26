use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

const LONGEST: usize = 100;

/// What a push can be called, such as `laptop`. Clean-up keeps the newest one of each name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct PushName(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a name has 1 to {LONGEST} letters, digits, and any of . _ - / @ : +")]
pub struct InvalidPushName;

impl PushName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for PushName {
    type Err = InvalidPushName;

    fn from_str(text: &str) -> Result<Self, InvalidPushName> {
        let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"._-/@:+".contains(&byte);
        // Addresses with one of these mean another address.
        let is_folder = matches!(text, "." | "..");
        if !(1..=LONGEST).contains(&text.len()) || !text.bytes().all(is_allowed) || is_folder {
            return Err(InvalidPushName);
        }
        Ok(Self(text.into()))
    }
}

impl TryFrom<String> for PushName {
    type Error = InvalidPushName;

    fn try_from(text: String) -> Result<Self, InvalidPushName> {
        text.parse()
    }
}

impl From<PushName> for String {
    fn from(name: PushName) -> Self {
        name.0
    }
}

impl fmt::Display for PushName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
#[path = "push_name_test.rs"]
mod tests;
