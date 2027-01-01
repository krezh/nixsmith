use serde::{Deserialize, Serialize};

/// A piece of a log that is followed live.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct LogLines {
    pub text: String,
    /// Whether this is the start of a log. What was shown before came from a pod that was lost.
    pub is_start: bool,
}

/// New lines of one of the logs that are being written for a build.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct StepLines {
    /// The name of the log, which is a `.drv` file or `evaluation`.
    pub log: String,
    pub text: String,
    /// Whether these replace what was sent before. Only the end of a longer log is sent.
    pub is_start: bool,
}
