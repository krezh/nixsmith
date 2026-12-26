use serde::{Deserialize, Serialize};

use crate::StorePath;

/// The most bytes of one log. The rest is left out.
pub const LOG_LIMIT: u64 = 32 * 1024 * 1024;

/// Whole lines of a log, as a pod sends them while it works.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LogPart {
    /// What was being built. Nothing for the log of an evaluation.
    pub derivation: Option<StorePath>,
    /// How many bytes of the log come before this.
    pub start: u64,
    pub text: String,
}

impl LogPart {
    /// The most bytes of text in one part.
    pub const MAX: usize = 256 * 1024;
}
