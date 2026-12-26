use nixsmith_core::percent_encode;
use reqwest::StatusCode;
use serde::Deserialize;

use crate::{Commit, HostError};

/// How every git host describes a single commit.
#[derive(Deserialize)]
pub struct SingleCommit {
    sha: String,
    commit: Details,
}

#[derive(Deserialize)]
struct Details {
    message: String,
}

impl From<SingleCommit> for Commit {
    fn from(found: SingleCommit) -> Self {
        Self {
            id: found.sha,
            message: found.commit.message,
        }
    }
}

/// Makes a branch or commit fit for an address. Fails for what git does not allow either.
pub fn encode_reference(reference: &str) -> Result<String, HostError> {
    let is_valid = !reference.is_empty()
        && !reference.contains("..")
        && !reference.starts_with(['/', '-', '.'])
        && !reference.chars().any(char::is_control);
    if !is_valid {
        return Err(not_found(reference));
    }
    Ok(percent_encode(reference))
}

pub fn not_found(reference: &str) -> HostError {
    HostError::NotFound(format!("the branch or commit \"{reference}\""))
}

/// Hosts also call something unknown unprocessable.
pub fn or_not_found(error: HostError, reference: &str) -> HostError {
    match error {
        HostError::Refused { status, .. } if status == StatusCode::UNPROCESSABLE_ENTITY => {
            not_found(reference)
        }
        error => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_cannot_leave_its_place_in_the_address() {
        assert_eq!(encode_reference("feature/x").unwrap(), "feature%2Fx");
        assert_eq!(encode_reference("a?b#c%").unwrap(), "a%3Fb%23c%25");
        for bad in ["", "..", "a/../b", "/a", "-a", "a\nb"] {
            assert!(encode_reference(bad).is_err(), "{bad:?}");
        }
    }
}
