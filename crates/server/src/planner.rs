use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::pending;
use std::panic::resume_unwind;
use std::sync::Arc;
use std::time::Duration;

use nixsmith_api::ServedCaches;
use nixsmith_cache::{MissingFinder, UpstreamError};
use nixsmith_k8s::Resources;
use nixsmith_scheduler::{Demands, MissingInputs, StepKind, blocked, plan};
use nixsmith_store::{Change, DerivationId, GraphNode, NewPlan, NewStep, ScopeId, UnplannedBuild};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Semaphore, broadcast, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;
use tracing::{info, warn};

use crate::repo_policy::RepoPolicy;
use crate::wake::{RETRY, SETTLE, until};

/// How many scopes are planned at once. Each needs the memory for the graph of one build.
const PARALLEL: usize = 4;

/// Divides evaluated builds into steps. A whole system with a slow upstream cache can take
/// minutes, so nothing else waits for this.
#[derive(Clone)]
pub struct Planner {
    pub finder: MissingFinder,
    /// Nothing while another replica leads, or while the database may have other settings.
    pub settings: watch::Receiver<Option<Resources>>,
    pub caches: watch::Receiver<ServedCaches>,
}

/// The scopes that are planned now. Dropping this stops all of them.
struct Passes {
    tasks: JoinSet<(ScopeId, bool)>,
    /// Whether something changed since the pass of the scope began, so that it needs another one.
    scopes: HashMap<ScopeId, bool>,
    permits: Arc<Semaphore>,
}

impl Passes {
    fn new() -> Self {
        Self {
            tasks: JoinSet::new(),
            scopes: HashMap::new(),
            permits: Arc::new(Semaphore::new(PARALLEL)),
        }
    }

    /// Builds of one scope share steps, so only one of them is planned at a time.
    fn start(&mut self, planner: &Planner, scope: ScopeId) {
        if let Some(has_changed) = self.scopes.get_mut(&scope) {
            *has_changed = true;
            return;
        }
        self.scopes.insert(scope, false);
        let (planner, permits) = (planner.clone(), self.permits.clone());
        self.tasks.spawn(async move {
            // Never closed.
            let _permit = permits.acquire().await;
            let all_planned = planner.check(scope).await.unwrap_or_else(|error| {
                warn!(%error, "could not read the builds, retrying");
                false
            });
            (scope, all_planned)
        });
    }

    /// Waits for the end of a pass, for ever if there is none. Returns its scope, whether that
    /// needs another pass, and whether all its builds are planned.
    async fn ended(&mut self) -> (ScopeId, bool, bool) {
        let Some(ended) = self.tasks.join_next().await else {
            return pending().await;
        };
        let (scope, all_planned) = ended.unwrap_or_else(|error| resume_unwind(error.into_panic()));
        let has_changed = self.scopes.remove(&scope).unwrap_or_default();
        (scope, has_changed, all_planned)
    }
}

impl Planner {
    /// Plans builds as soon as they are evaluated. Ends only with the rest of the server.
    pub async fn run(mut self, mut changes: broadcast::Receiver<Change>) {
        let mut passes = Passes::new();
        let mut next = Some(Instant::now());
        loop {
            let soon = tokio::select! {
                () = until(next) => {
                    next = self.look(&mut passes).await.err().map(|error| {
                        warn!(%error, "could not read the builds, retrying");
                        Instant::now() + RETRY
                    });
                    continue;
                }
                (scope, has_changed, all_planned) = passes.ended() => {
                    if has_changed {
                        passes.start(&self, scope);
                    }
                    if all_planned {
                        continue;
                    }
                    RETRY
                }
                result = self.settings.changed() => match result {
                    Ok(()) => Duration::ZERO,
                    Err(_) => return,
                },
                result = self.caches.changed() => match result {
                    Ok(()) => SETTLE,
                    Err(_) => return,
                },
                change = changes.recv() => match change {
                    Ok(Change::Builds | Change::Unknown) | Err(RecvError::Lagged(_)) => SETTLE,
                    Ok(_) => continue,
                    Err(RecvError::Closed) => return,
                },
            };
            let soon = Instant::now() + soon;
            next = Some(next.map_or(soon, |next| next.min(soon)));
        }
    }

    /// Starts a pass for each scope that has something to plan.
    async fn look(&mut self, passes: &mut Passes) -> Result<(), nixsmith_store::Error> {
        if self.settings.borrow_and_update().is_none() {
            *passes = Passes::new();
            return Ok(());
        }
        let builds = self.finder.database.unplanned_builds().await?;
        let scopes: HashSet<ScopeId> = builds.iter().map(|build| build.scope).collect();
        for scope in scopes {
            passes.start(self, scope);
        }
        Ok(())
    }

    /// Plans the builds of a scope. One that cannot be planned now does not hold up others.
    /// Returns false if there is one, to try it again later.
    pub async fn check(&self, scope: ScopeId) -> Result<bool, nixsmith_store::Error> {
        let mut all_planned = true;
        for build in self.finder.database.unplanned_builds().await? {
            if build.scope != scope {
                continue;
            }
            let Some(resources) = self.settings.borrow().clone() else {
                break;
            };
            let caches = self.caches.borrow().clone();
            if let Err(error) = self.plan(&resources, &caches, &build).await {
                let error = &error as &dyn std::error::Error;
                warn!(
                    error,
                    build = build.build,
                    "could not plan a build, retrying"
                );
                all_planned = false;
            }
        }
        Ok(all_planned)
    }

    async fn plan(
        &self,
        resources: &Resources,
        caches: &ServedCaches,
        build: &UnplannedBuild,
    ) -> Result<(), UpstreamError> {
        let database = &self.finder.database;
        let (Some(repo), Some(cache)) = (
            RepoPolicy::find(resources, &build.repo),
            caches.get(&build.cache),
        ) else {
            return Ok(());
        };
        let readable = cache
            .readable_scopes(database, build.scope, build.trust)
            .await?;
        let readable: Vec<_> = readable.into_iter().map(|(scope, _)| scope).collect();
        let wanted = database.wanted_derivations(build.build).await?;
        // Read first: what finishes from here on is found in the cache.
        let taken = database.taken_derivations(build.scope).await?;
        let upstreams = cache.all_upstreams(database).await?;
        let nodes = self.finder.find(&readable, &upstreams, &wanted).await?;

        let new = new_plan(repo, &nodes, &wanted, &taken.keys().copied().collect());
        let to_build = new.steps.iter().flat_map(|step| &step.derivations);
        let to_build: Vec<DerivationId> = to_build.copied().collect();
        if !database
            .without_bundle(&readable, &to_build)
            .await?
            .is_empty()
        {
            // Clean-up removed a result since the evaluation, which had no reason to upload the
            // recipe for it.
            if database.evaluate_again(build.build).await? {
                info!(
                    build = build.build,
                    "a recipe is not stored, evaluating again"
                );
            }
            return Ok(());
        }
        if database.save_plan(build, &new, &taken).await? {
            let (steps, derivations) = (new.steps.len(), to_build.len());
            info!(build = build.build, steps, derivations, "planned a build");
        }
        Ok(())
    }
}

fn new_plan(
    repo: RepoPolicy<'_>,
    nodes: &HashMap<DerivationId, GraphNode>,
    wanted: &[DerivationId],
    taken: &BTreeSet<DerivationId>,
) -> NewPlan {
    let missing: MissingInputs<DerivationId> = nodes
        .iter()
        .map(|(id, node)| {
            let inputs = node.inputs.iter().map(|(input, _)| *input);
            (
                *id,
                inputs.filter(|input| nodes.contains_key(input)).collect(),
            )
        })
        .collect();
    let problem = |id: DerivationId| {
        demands(&nodes[&id]).problem(&repo.policy.systems, &repo.policy.features)
    };
    let (outputs, present): (BTreeSet<_>, BTreeSet<_>) =
        wanted.iter().partition(|id| missing.contains_key(id));
    let blocked = blocked(&missing, &outputs, |id| problem(id).is_none());
    let outputs: BTreeSet<DerivationId> = outputs
        .into_iter()
        .filter(|output| !blocked.contains_key(output))
        .collect();
    let skipped = blocked.into_iter().map(|(output, by)| {
        let reason = problem(by).unwrap_or_default();
        (output, format!("{}: {reason}", demands(&nodes[&by]).name))
    });
    let plan = plan(&missing, &outputs, taken, |id| {
        demands(&nodes[&id]).is_big(&repo.policy.big_derivations)
    });
    let steps: Vec<NewStep> = plan
        .steps
        .into_iter()
        .map(|step| NewStep {
            kind: match step.kind {
                StepKind::Big => "big",
                StepKind::Shared => "shared",
                StepKind::Output => "output",
            },
            derivations: step.derivations,
        })
        .collect();
    let new: BTreeSet<DerivationId> = steps
        .iter()
        .flat_map(|step| step.derivations.iter().copied())
        .collect();
    let inputs: BTreeMap<_, _> = missing
        .into_iter()
        .filter(|(id, _)| new.contains(id))
        .collect();
    NewPlan {
        present: present.into_iter().collect(),
        skipped: skipped.collect(),
        steps,
        reused: plan.reused,
        inputs,
    }
}

fn demands(node: &GraphNode) -> Demands<'_> {
    let name = node.path.name();
    Demands {
        name: name.strip_suffix(".drv").unwrap_or(name),
        system: &node.system,
        features: &node.required_features,
    }
}
