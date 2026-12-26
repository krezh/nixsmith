use std::collections::HashMap;
use std::hash::Hash;

use leptos::prelude::*;

/// A row for each item. It stays when its item changes or moves, so that nobody loses what they
/// are about to click on.
pub fn each<T, K, V>(
    items: impl Fn() -> Vec<T> + Send + Sync + 'static,
    key: impl Fn(&T) -> K + Copy + Send + Sync + 'static,
    row: impl Fn(Memo<T>) -> V + Clone + Send + 'static,
) -> impl IntoView
where
    T: Clone + PartialEq + Send + Sync + 'static,
    K: Clone + Eq + Hash + Send + Sync + 'static,
    V: IntoView + 'static,
{
    let items = Memo::new(move |_| items());
    let keys = move || items.with(|items| items.iter().map(key).collect::<Vec<K>>());
    let by_key = Memo::new(move |_| {
        let items = items.get().into_iter();
        items
            .map(|item| (key(&item), item))
            .collect::<HashMap<K, T>>()
    });
    let row = move |key: K| {
        let first = by_key.with_untracked(|items| items.get(&key).cloned())?;
        let item = Memo::new(move |previous: Option<&T>| {
            let item = by_key.with(|items| items.get(&key).cloned());
            // The row is about to go if there is none.
            item.or(previous.cloned()).unwrap_or(first.clone())
        });
        Some(row(item))
    };
    view! { <For each=keys key=|key| key.clone() children=row /> }
}
