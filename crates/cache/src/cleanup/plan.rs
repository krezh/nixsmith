use std::collections::HashMap;
use std::time::Duration;

use nixsmith_core::{CacheName, ObjectId, Retention};
use nixsmith_store::{StoredContents, StoredFile, UnneededPath};

use super::graph::Graph;

/// Nothing that was used in this time is removed, whatever the limits say. Whoever found a path in
/// a cache has time to use it, even if that is another cache that remembers the answer for a day.
const MIN_AGE: Duration = Duration::from_secs(2 * 24 * 60 * 60);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CleanupPlan {
    /// To take out of the caches, in this order: each path before what it needs.
    pub remove: Vec<UnneededPath>,
    /// Paths whose size and references are of no more interest, in the same order.
    pub forget: Vec<i64>,
}

/// Decides what goes. Nothing that stays may need something that goes.
///
/// A path counts as used whenever something that needs it is used. So what goes first is always
/// what nothing else needs.
pub fn plan(contents: &StoredContents, limits: &HashMap<CacheName, Retention>) -> CleanupPlan {
    let graph = Graph::new(contents);
    let order = graph.in_order();
    let kept = graph.closure(graph.find_all(&contents.kept));
    let used = last_used(contents, &graph, &order);

    let mut candidates: HashMap<&CacheName, Vec<usize>> = HashMap::new();
    for index in &order {
        if let (Some(cache), Some(_)) = (cache_of(contents, *index), file(contents, *index)) {
            candidates.entry(cache).or_default().push(*index);
        }
    }
    // Another cache with other limits can need some of them. Then others have to go instead, which
    // can change again what is needed.
    let all = 0..contents.paths.len();
    let mut protected = kept;
    let (goes, needed) = loop {
        let mut goes = vec![false; contents.paths.len()];
        for (cache, paths) in &candidates {
            let limits = limits.get(*cache).copied().unwrap_or_default();
            for index in choose(contents, limits, paths, &protected, &used) {
                goes[index] = true;
            }
        }
        let stays = |index: &usize| file(contents, *index).is_some() && !goes[*index];
        let staying: Vec<usize> = all.clone().filter(stays).collect();
        let mut is_same = true;
        for (cache, paths) in &candidates {
            let is_other = |index: &usize| cache_of(contents, *index) != Some(*cache);
            let needed = graph.closure(staying.iter().copied().filter(is_other));
            for index in paths.iter().filter(|index| needed[**index]) {
                is_same &= protected[*index];
                protected[*index] = true;
            }
        }
        if is_same {
            break (goes, graph.closure(staying));
        }
    };
    let mut remove: Vec<usize> = order.clone();
    remove.retain(|index| goes[*index] && !needed[*index]);
    remove.sort_by_key(|index| used[*index]);
    let remembered = graph.find_all(&contents.remembered);
    let remembered = graph.closure(remembered.into_iter().chain(all.filter(|i| needed[*i])));

    let forget = order.iter().filter(|index| !remembered[**index]);
    CleanupPlan {
        forget: forget.map(|index| contents.paths[*index].id).collect(),
        remove: remove
            .into_iter()
            .filter_map(|index| {
                let file = file(contents, index)?;
                Some(UnneededPath {
                    id: contents.paths[index].id,
                    object: file.object,
                    last_needed: file.last_needed,
                })
            })
            .collect(),
    }
}

/// What one cache can do without, by its own limits.
fn choose(
    contents: &StoredContents,
    limits: Retention,
    paths: &[usize],
    protected: &[bool],
    used: &[i64],
) -> Vec<usize> {
    let is_closed = |index: usize| {
        let scope = contents.paths[index].scope;
        scope.is_some_and(|scope| contents.scopes[&scope].is_closed)
    };
    let mut size = CacheSize::new(contents, paths);
    let mut paths = paths.to_vec();
    paths.retain(|index| !protected[*index]);
    // Keeps the order among those that were used at the same time.
    paths.sort_by_key(|index| used[*index]);
    let mut goes = Vec::new();
    for index in paths {
        let age = contents.now.saturating_sub(used[index]);
        let age = Duration::from_micros(age.max(0).unsigned_abs());
        let is_too_old = limits.max_age.is_some_and(|max| age > max);
        let is_too_much = limits.max_size.is_some_and(|max| size.total > max);
        // Those after this one were used later.
        if age < MIN_AGE {
            break;
        }
        if is_too_old || is_too_much || is_closed(index) {
            size.remove(contents, index);
            goes.push(index);
        }
    }
    goes
}

fn cache_of(contents: &StoredContents, index: usize) -> Option<&CacheName> {
    let scope = contents.paths[index].scope?;
    Some(&contents.scopes[&scope].cache)
}

fn file(contents: &StoredContents, index: usize) -> Option<StoredFile> {
    contents.paths[index].file
}

/// When each path was last used, itself or by something that needs it.
fn last_used(contents: &StoredContents, graph: &Graph<'_>, order: &[usize]) -> Vec<i64> {
    let paths = contents.paths.iter();
    let mut used: Vec<i64> = paths
        .map(|path| path.file.map_or(i64::MIN, |file| file.last_needed))
        .collect();
    for index in order {
        for needed in graph.needs(*index) {
            used[*needed] = used[*needed].max(used[*index]);
        }
    }
    used
}

/// The same file can be there for several paths, and counts once.
struct CacheSize {
    total: u64,
    paths_of: HashMap<ObjectId, usize>,
}

impl CacheSize {
    fn new(contents: &StoredContents, paths: &[usize]) -> Self {
        let mut size = Self {
            total: 0,
            paths_of: HashMap::new(),
        };
        for file in paths.iter().filter_map(|index| file(contents, *index)) {
            let paths = size.paths_of.entry(file.object).or_default();
            if *paths == 0 {
                size.total += file.size;
            }
            *paths += 1;
        }
        size
    }

    fn remove(&mut self, contents: &StoredContents, index: usize) {
        let Some(file) = file(contents, index) else {
            return;
        };
        if let Some(paths) = self.paths_of.get_mut(&file.object) {
            *paths -= 1;
            if *paths == 0 {
                self.total -= file.size;
            }
        }
    }
}

#[cfg(test)]
#[path = "plan_test.rs"]
mod tests;
