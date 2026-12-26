use std::collections::BTreeMap;

use nixsmith_core::views::{
    BuildDetails, BuildSummary, CacheDetails, DerivationDetails, LogLines, Me, RepoList,
};

/// Everything that the server knows, for one viewer.
#[derive(Clone)]
pub struct World {
    pub me: Me,
    pub repos: RepoList,
    /// Newest first.
    pub builds: Vec<BuildSummary>,
    pub details: BTreeMap<i64, BuildDetails>,
    /// The same for every build and output.
    pub derivations: Vec<DerivationDetails>,
    pub caches: Vec<CacheDetails>,
    /// By the name in the address.
    pub logs: BTreeMap<String, Log>,
    /// Answers every request with an error.
    pub is_broken: bool,
    /// Lets requests for older builds wait.
    pub holds_older: bool,
}

#[derive(Clone, Default)]
pub struct Log {
    pub parts: Vec<LogLines>,
    pub is_over: bool,
}

impl Log {
    pub fn new(text: impl Into<String>, is_over: bool) -> Self {
        let part = LogLines {
            text: text.into(),
            is_start: true,
        };
        Self {
            parts: vec![part],
            is_over,
        }
    }

    pub fn add(&mut self, text: &str) {
        self.parts.push(LogLines {
            text: text.into(),
            is_start: self.parts.is_empty(),
        });
    }

    pub fn text(&self) -> String {
        self.parts.iter().map(|part| part.text.as_str()).collect()
    }
}
