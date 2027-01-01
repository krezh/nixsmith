use leptos::prelude::*;

use crate::api::escape;

#[derive(Clone, Copy)]
pub struct Filter {
    pub search: RwSignal<String>,
    /// As the API has them, with commas between them.
    pub states: RwSignal<String>,
}

impl Filter {
    pub fn query(self, repo: &str) -> String {
        let (repo, search) = (escape(repo), escape(&self.search.get()));
        format!("repo={repo}&state={}&search={search}", self.states.get())
    }
}
