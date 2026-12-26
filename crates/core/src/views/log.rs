use serde::{Deserialize, Serialize};

/// A piece of a log that is followed live.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct LogLines {
    pub text: String,
    /// Whether this is the start of a log. What was shown before came from a pod that was lost.
    pub is_start: bool,
}
