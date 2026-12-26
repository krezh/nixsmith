use std::collections::HashMap;

use nixsmith_store::{PathHash, ScopeId, StoredContents};

/// Which stored paths need which others. A path is called by its place in the contents.
pub struct Graph<'a> {
    contents: &'a StoredContents,
    by_hash: HashMap<PathHash, Vec<usize>>,
    needs: Vec<Vec<usize>>,
}

impl<'a> Graph<'a> {
    pub fn new(contents: &'a StoredContents) -> Self {
        let mut by_hash: HashMap<PathHash, Vec<usize>> = HashMap::new();
        for (index, path) in contents.paths.iter().enumerate() {
            by_hash.entry(path.hash).or_default().push(index);
        }
        let mut graph = Self {
            contents,
            by_hash,
            needs: Vec::new(),
        };
        let paths = contents.paths.iter().enumerate();
        graph.needs = paths
            .map(|(index, path)| {
                let references = path.references.iter();
                let mut needs: Vec<usize> = references
                    .flat_map(|reference| graph.find(path.scope, reference))
                    .filter(|needed| *needed != index)
                    .collect();
                needs.sort_unstable();
                needs.dedup();
                needs
            })
            .collect();
        graph
    }

    /// Where someone who can read a scope finds a path: there, or among the trusted results of
    /// the same cache. Otherwise it is in an upstream cache, which can be another one on this
    /// server, so every place counts.
    pub fn find(&self, scope: Option<ScopeId>, hash: &PathHash) -> Vec<usize> {
        let Some(places) = self.by_hash.get(hash) else {
            return Vec::new();
        };
        let owner = |scope: Option<ScopeId>| self.contents.scopes.get(&scope?);
        let cache = owner(scope).map(|owner| &owner.cache);
        let is_own = |place: usize| self.contents.paths[place].scope == scope;
        let is_trusted =
            |place: usize| owner(self.contents.paths[place].scope).is_none_or(|o| o.is_trusted);
        let is_near = |place: usize| {
            is_trusted(place)
                && owner(self.contents.paths[place].scope).map(|owner| &owner.cache) == cache
        };
        let has_file = |place: &usize| self.contents.paths[*place].file.is_some();
        let files = || places.iter().copied().filter(has_file);
        let nearest = files()
            .find(|place| is_own(*place))
            .or_else(|| files().find(|place| is_near(*place)));
        match nearest {
            Some(place) => vec![place],
            None => {
                let places = places.iter().copied();
                places
                    .filter(|place| is_own(*place) || is_trusted(*place))
                    .collect()
            }
        }
    }

    pub fn find_all(&self, paths: &[(ScopeId, PathHash)]) -> Vec<usize> {
        let paths = paths.iter();
        paths
            .flat_map(|(scope, hash)| self.find(Some(*scope), hash))
            .collect()
    }

    /// Whether each path is among the given ones, or needed by them.
    pub fn closure(&self, start: impl IntoIterator<Item = usize>) -> Vec<bool> {
        let mut is_needed = vec![false; self.needs.len()];
        let mut next: Vec<usize> = start.into_iter().collect();
        while let Some(path) = next.pop() {
            if !is_needed[path] {
                is_needed[path] = true;
                next.extend(&self.needs[path]);
            }
        }
        is_needed
    }

    /// Whether each path is among the given ones, or needs one of them.
    pub fn dependents(&self, start: impl IntoIterator<Item = usize>) -> Vec<bool> {
        let mut depends = vec![false; self.needs.len()];
        for path in start {
            depends[path] = true;
        }
        for path in self.in_order().into_iter().rev() {
            depends[path] |= self.needs[path].iter().any(|needed| depends[*needed]);
        }
        depends
    }

    pub fn needs(&self, path: usize) -> &[usize] {
        &self.needs[path]
    }

    /// All paths, each one before what it needs.
    pub fn in_order(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.needs.len());
        let mut is_seen = vec![false; self.needs.len()];
        for start in 0..self.needs.len() {
            if is_seen[start] {
                continue;
            }
            is_seen[start] = true;
            // Each path with how many of its needs were visited. Without recursion, since a chain
            // of references can be long.
            let mut open = vec![(start, 0)];
            while let Some((path, visited)) = open.last_mut() {
                match self.needs[*path].get(*visited) {
                    Some(next) => {
                        *visited += 1;
                        if !is_seen[*next] {
                            is_seen[*next] = true;
                            open.push((*next, 0));
                        }
                    }
                    None => {
                        order.push(*path);
                        open.pop();
                    }
                }
            }
        }
        order.reverse();
        order
    }
}
