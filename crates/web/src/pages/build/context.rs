use leptos::prelude::*;

use super::failure::LogEnds;
use crate::api::escape;
use crate::tails::Tails;

/// What every part of the page needs.
#[derive(Clone, Copy)]
pub struct Context {
    pub build: Memo<i64>,
    /// When it started, or was tried again.
    pub started_at: Memo<i64>,
    /// The logs of what is being built.
    pub tails: Tails,
    /// The ends of the logs of what failed.
    pub log_ends: LogEnds,
}

impl Context {
    /// The page with a whole log. Without a derivation, the one of what was built first.
    pub fn log_page(self, output: Option<&str>, derivation: Option<&str>) -> String {
        let output = output.map(|output| format!("output={}", escape(output)));
        let derivation = derivation.map(|path| format!("derivation={}", escape(path)));
        let query: Vec<String> = [output, derivation].into_iter().flatten().collect();
        let build = self.build.get_untracked();
        format!("/builds/{build}/logs?{}", query.join("&"))
    }
}
