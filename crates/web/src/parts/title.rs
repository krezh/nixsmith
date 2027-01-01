use leptos::prelude::*;
use nixsmith_core::words::{split_number, split_title};

/// The title of a commit, with its start apart. The number of a pull request at its end is shown
/// somewhere else.
pub fn commit_title(title: &str) -> impl IntoView + use<> {
    let (start, rest) = split_title(split_number(title).0);
    let start = start.map(|start| view! { <i>{start.to_owned()}</i>" " });
    view! { {start}{rest.to_owned()} }
}
