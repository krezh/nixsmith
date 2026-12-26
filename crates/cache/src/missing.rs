use std::collections::{BTreeSet, HashMap, HashSet};

use nixsmith_core::StorePath;
use nixsmith_store::{Database, DerivationId, GraphNode, ScopeId};

use crate::{Upstream, UpstreamClient, UpstreamError};

/// Everything that has to be built for some derivations, with the inputs of each. An input that
/// is not a key itself is already in a cache.
pub type Missing = HashMap<DerivationId, GraphNode>;

/// Finds out what is in no cache yet.
#[derive(Clone, Debug)]
pub struct MissingFinder {
    pub database: Database,
    pub upstream_client: UpstreamClient,
}

impl MissingFinder {
    /// Walks down from the wanted derivations, and stops at what a cache already has. So the
    /// upstream caches are only asked about a small part of the graph.
    pub async fn find(
        &self,
        readable: &[ScopeId],
        upstreams: &[Upstream],
        wanted: &[DerivationId],
    ) -> Result<Missing, UpstreamError> {
        let mut missing = Missing::new();
        // Which outputs are needed. Nothing means all of them.
        let mut needed: HashMap<DerivationId, Option<BTreeSet<String>>> =
            wanted.iter().map(|id| (*id, None)).collect();
        let mut present: HashSet<StorePath> = HashSet::new();
        let mut next: Vec<DerivationId> = wanted.to_vec();
        while !next.is_empty() {
            let nodes = self.database.graph_nodes(&next).await?;
            let mut paths: Vec<StorePath> = Vec::new();
            for node in &nodes {
                paths.extend(needed_paths(node, &needed));
            }
            paths.retain(|path| !present.contains(path));
            let absent = self.absent(readable, upstreams, paths.clone()).await?;
            present.extend(paths.into_iter().filter(|path| !absent.contains(path)));

            // Decided for all of them first, because the loop adds outputs that nobody looked up.
            let is_missing =
                |node: &GraphNode| !needed_paths(node, &needed).all(|p| present.contains(&p));
            let nodes: Vec<GraphNode> = nodes.into_iter().filter(is_missing).collect();
            let mut later = BTreeSet::new();
            for node in nodes {
                for (input, names) in &node.inputs {
                    if missing.contains_key(input) {
                        continue;
                    }
                    let is_new = !needed.contains_key(input);
                    let entry = needed
                        .entry(*input)
                        .or_insert_with(|| Some(BTreeSet::new()));
                    let Some(known) = entry else { continue };
                    let before = known.len();
                    known.extend(names.iter().cloned());
                    if is_new || known.len() > before {
                        later.insert(*input);
                    }
                }
                missing.insert(node.id, node);
            }
            later.retain(|id| !missing.contains_key(id));
            next = later.into_iter().collect();
        }
        Ok(missing)
    }

    /// Those of the paths that neither the scopes nor the upstream caches have.
    pub async fn absent(
        &self,
        readable: &[ScopeId],
        upstreams: &[Upstream],
        paths: Vec<StorePath>,
    ) -> Result<HashSet<StorePath>, UpstreamError> {
        let paths = self.database.missing_paths(readable, &paths).await?;
        let absent = self.upstream_client.missing(upstreams, paths).await?;
        Ok(absent.into_iter().collect())
    }
}

/// An output that the derivation does not have can never be present, so it is left out here and
/// the build reports it.
fn needed_paths(
    node: &GraphNode,
    needed: &HashMap<DerivationId, Option<BTreeSet<String>>>,
) -> impl Iterator<Item = StorePath> {
    let names = needed.get(&node.id).and_then(Option::as_ref);
    let outputs = node.outputs.iter();
    outputs
        .filter(move |(name, _)| names.is_none_or(|names| names.contains(*name)))
        .map(|(_, path)| path.clone())
}
