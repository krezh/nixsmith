use serde::{Deserialize, Serialize};

/// What a git host shows next to a commit. Every host has these four.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusState {
    Pending,
    Success,
    Failure,
    /// There is no result, such as for a cancelled build.
    Error,
}

impl StatusState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Success => "success",
            Self::Failure => "failure",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitStatus {
    /// Nothing for the overall result.
    pub output: Option<String>,
    pub state: StatusState,
    pub description: String,
    /// Where the host's link goes.
    pub url: String,
}

impl CommitStatus {
    /// The name of the status. A newer one with the same name replaces it.
    pub fn context(&self) -> String {
        match &self.output {
            Some(output) => format!("nixsmith: {output}"),
            None => "nixsmith".into(),
        }
    }
}
