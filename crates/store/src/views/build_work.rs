use std::collections::{BTreeSet, HashMap};

use nixsmith_core::views::{
    BuildDetails, BuildSummary, DerivationDetails, OutputDetails, Period, PodDetails, Progress,
    WaitsFor, Warning, WorkState,
};
use sqlx::{FromRow, query_as};

use super::decode::{Unsigned, decode};
use super::shared_work::SharedWork;
use crate::Database;
use crate::warnings::warnings;

/// How many finished steps are shown next to those that are being built.
const LAST_STEPS: usize = 10;

/// Everything that belongs to one build. After a retry, several steps can have the same
/// derivation, and then only the newest is here.
#[derive(Clone, Debug, Default)]
pub struct BuildWork {
    pub(super) derivations: Vec<Derivation>,
    pub(super) outputs: Vec<Output>,
    /// Which steps each step waits for.
    pub(super) inputs: HashMap<i64, Vec<i64>>,
    /// The pods of each step, oldest first.
    pods: HashMap<i64, Vec<Pod>>,
    evaluation: Option<Period>,
    warnings: Vec<Warning>,
    in_caches: Option<i64>,
}

#[derive(Clone, Debug, FromRow)]
pub(super) struct Derivation {
    pub(super) id: i64,
    pub(super) path: String,
    name: String,
    pub(super) step_id: i64,
    is_shared: bool,
    pub(super) state: String,
    failed_path: Option<String>,
    pub(super) started_at: Option<i64>,
    pub(super) finished_at: Option<i64>,
}

#[derive(Clone, Debug, FromRow)]
pub(super) struct Output {
    attribute: String,
    system: Option<String>,
    state: String,
    reason: Option<String>,
    was_in_cache: bool,
    pub(super) derivation_id: Option<i64>,
    path: Option<String>,
}

#[derive(Clone, Debug, FromRow)]
struct Pod {
    step_id: i64,
    node: Option<String>,
    is_running: bool,
    reason: Option<String>,
    started_at: i64,
    memory_limit: Option<i64>,
    memory_used: Option<i64>,
    memory_growths: i32,
}

impl Database {
    pub async fn build_work(&self, build: i64) -> Result<BuildWork, sqlx::Error> {
        let derivations = query_as(
            "SELECT DISTINCT ON (step.derivation_id) step.derivation_id AS id,
                 derivations.path::text AS path, derivations.name, step.step_id,
                 steps.kind = 'shared' AS is_shared, step.state,
                 CASE WHEN step.state = 'failed' THEN derivations.path
                     ELSE first.path END::text AS failed_path,
                 extract(epoch FROM step.started_at)::bigint AS started_at,
                 extract(epoch FROM step.finished_at)::bigint AS finished_at
             FROM build_steps
             JOIN step_derivations AS step USING (step_id)
             JOIN build_derivations USING (build_id, derivation_id)
             JOIN steps ON steps.id = step_id
             JOIN derivations ON derivations.id = step.derivation_id
             LEFT JOIN derivations AS first ON first.id = step.failed_dependency_id
             WHERE build_id = $1 ORDER BY step.derivation_id, step.step_id DESC",
        )
        .bind(build)
        .fetch_all(self.pool());
        let outputs = query_as(
            "SELECT attribute, outputs.system, state, reason, was_in_cache, derivation_id,
                 path::text AS path
             FROM outputs LEFT JOIN derivations ON derivations.id = derivation_id
             WHERE build_id = $1 ORDER BY attribute",
        )
        .bind(build)
        .fetch_all(self.pool());
        let inputs = query_as(
            "SELECT DISTINCT step_id, from_step_id FROM step_inputs
             JOIN build_steps USING (step_id) WHERE build_id = $1",
        )
        .bind(build)
        .fetch_all(self.pool());
        let pods = query_as(
            "SELECT step_id, node, finished_at IS NULL AS is_running, reason,
                 extract(epoch FROM created_at)::bigint AS started_at,
                 memory_limit, memory_used, memory_growths
             FROM attempts JOIN build_steps USING (step_id)
             WHERE build_id = $1 ORDER BY created_at",
        )
        .bind(build)
        .fetch_all(self.pool());
        let evaluation = query_as(
            "SELECT extract(epoch FROM created_at)::bigint, extract(epoch FROM finished_at)::bigint
             FROM attempts WHERE evaluated_build_id = $1 ORDER BY created_at DESC LIMIT 1",
        )
        .bind(build)
        .fetch_optional(self.pool());
        let in_caches = query_as("SELECT derivations_in_caches FROM builds WHERE id = $1")
            .bind(build)
            .fetch_optional(self.pool());

        let mut work = BuildWork {
            derivations: derivations.await?,
            outputs: outputs.await?,
            evaluation: evaluation.await?.map(|(started_at, finished_at)| Period {
                started_at,
                finished_at,
            }),
            warnings: warnings(self.pool(), build).await?,
            in_caches: in_caches.await?.and_then(|(count,)| count),
            ..BuildWork::default()
        };
        let edges: Vec<(i64, i64)> = inputs.await?;
        for (step, input) in edges {
            work.inputs.entry(step).or_default().push(input);
        }
        let pods: Vec<Pod> = pods.await?;
        for pod in pods {
            work.pods.entry(pod.step_id).or_default().push(pod);
        }
        Ok(work)
    }
}

impl BuildWork {
    pub fn details(&self, build: BuildSummary) -> Result<BuildDetails, sqlx::Error> {
        let shared = SharedWork::new(self)?;
        let outputs = self.outputs.iter().enumerate().map(|(place, output)| {
            let mut details = self.output(output)?;
            if details.state == WorkState::Waiting {
                details.waits_for = shared.waits_for(place);
            }
            Ok(details)
        });
        Ok(BuildDetails {
            build,
            evaluation: self.evaluation,
            warnings: self.warnings.clone(),
            shared: Progress {
                steps: Vec::new(),
                ..self.progress(&shared.derivations(), None)?
            },
            shared_derivations: shared.details(self)?,
            derivations_in_caches: self.in_caches.map(Unsigned::unsigned),
            outputs: outputs.collect::<Result<_, sqlx::Error>>()?,
        })
    }

    /// Everything that is built for an output, or for the whole build. Nothing if there is no
    /// such output.
    pub fn derivations(
        &self,
        attribute: Option<&str>,
    ) -> Result<Option<Vec<DerivationDetails>>, sqlx::Error> {
        let derivations = match attribute {
            None => self.derivations.iter().collect(),
            Some(attribute) => {
                let output = self.outputs.iter().find(|o| o.attribute == attribute);
                let Some(output) = output else {
                    return Ok(None);
                };
                self.needed_by(output)
            }
        };
        let details = derivations.into_iter().map(|found| self.derivation(found));
        details.collect::<Result<_, _>>().map(Some)
    }

    pub(super) fn derivation(
        &self,
        derivation: &Derivation,
    ) -> Result<DerivationDetails, sqlx::Error> {
        Ok(DerivationDetails {
            derivation: derivation.path.clone(),
            name: derivation.name.clone(),
            state: decode(&derivation.state)?,
            node: self.last_pod(derivation.step_id).and_then(|pod| pod.node),
            started_at: derivation.started_at,
            finished_at: derivation.finished_at,
        })
    }

    fn steps(&self, derivations: &[&Derivation]) -> Result<Vec<DerivationDetails>, sqlx::Error> {
        let (mut finished, mut running) = (Vec::new(), Vec::new());
        for derivation in derivations {
            match decode(&derivation.state)? {
                WorkState::Succeeded | WorkState::Failed => finished.push(*derivation),
                WorkState::Building => running.push(*derivation),
                _ => {}
            }
        }
        finished.sort_by_key(|derivation| derivation.finished_at);
        running.sort_by_key(|derivation| derivation.started_at);
        let last = finished.split_off(finished.len().saturating_sub(LAST_STEPS));
        let steps = last.into_iter().chain(running);
        steps
            .map(|derivation| self.derivation(derivation))
            .collect()
    }

    pub(super) fn shared(&self) -> impl Iterator<Item = &Derivation> {
        self.derivations.iter().filter(|d| d.is_shared)
    }

    /// Without what the output shares with others.
    fn needed_by(&self, output: &Output) -> Vec<&Derivation> {
        let own = self.derivations.iter();
        let own = own.into_iter().find(|d| Some(d.id) == output.derivation_id);
        let Some(own) = own else {
            return Vec::new();
        };
        if own.is_shared {
            return vec![own];
        }
        let shared: BTreeSet<i64> = self.shared().map(|d| d.step_id).collect();
        let (mut steps, mut next) = (BTreeSet::new(), vec![own.step_id]);
        while let Some(step) = next.pop() {
            if !shared.contains(&step) && steps.insert(step) {
                next.extend(self.inputs.get(&step).into_iter().flatten());
            }
        }
        let needed = self.derivations.iter();
        needed.filter(|d| steps.contains(&d.step_id)).collect()
    }

    /// The step and all that it waits for.
    pub(super) fn all_steps(&self, step: i64) -> BTreeSet<i64> {
        let (mut steps, mut next) = (BTreeSet::new(), vec![step]);
        while let Some(step) = next.pop() {
            if steps.insert(step) {
                next.extend(self.inputs.get(&step).into_iter().flatten());
            }
        }
        steps
    }

    fn output(&self, output: &Output) -> Result<OutputDetails, sqlx::Error> {
        let needed = self.needed_by(output);
        let own = needed.iter().find(|d| Some(d.id) == output.derivation_id);
        Ok(OutputDetails {
            attribute: output.attribute.clone(),
            system: output.system.clone(),
            state: decode(&output.state)?,
            reason: output.reason.clone(),
            was_in_cache: output.was_in_cache,
            derivation: output.path.clone(),
            failed_derivation: own.and_then(|own| own.failed_path.clone()),
            progress: self.progress(&needed, own.map(|own| own.step_id))?,
            waits_for: WaitsFor::default(),
        })
    }

    /// The last pod of `main_step` is shown when none is running.
    fn progress(
        &self,
        derivations: &[&Derivation],
        main_step: Option<i64>,
    ) -> Result<Progress, sqlx::Error> {
        let mut progress = Progress {
            total: derivations.len() as u64,
            steps: self.steps(derivations)?,
            ..Progress::default()
        };
        let mut is_finished = true;
        for derivation in derivations {
            let state: WorkState = decode(&derivation.state)?;
            is_finished &= state.is_finished();
            match state {
                WorkState::Succeeded => progress.succeeded += 1,
                WorkState::Failed | WorkState::DependencyFailed => progress.failed += 1,
                WorkState::Building => progress.building.push(derivation.name.clone()),
                _ => {}
            }
        }
        let started = derivations.iter().filter_map(|d| d.started_at).min();
        let finished = derivations.iter().filter_map(|d| d.finished_at).max();
        progress.period = Period {
            started_at: started,
            finished_at: finished.filter(|_| is_finished),
        };
        let steps: BTreeSet<i64> = derivations.iter().map(|d| d.step_id).collect();
        let running = steps.iter().filter_map(|step| self.last_pod(*step));
        progress.pods = running.filter(|pod| pod.is_running).collect();
        if progress.pods.is_empty() {
            progress.pods = main_step
                .and_then(|step| self.last_pod(step))
                .into_iter()
                .collect();
        }
        Ok(progress)
    }

    fn last_pod(&self, step: i64) -> Option<PodDetails> {
        let pods = self.pods.get(&step)?;
        let (last, earlier) = pods.split_last()?;
        Some(PodDetails {
            node: last.node.clone(),
            is_running: last.is_running,
            started_at: last.started_at,
            memory_limit: last.memory_limit.map(Unsigned::unsigned),
            memory_used: last.memory_used.map(Unsigned::unsigned),
            memory_growths: last.memory_growths.unsigned_abs(),
            number: u32::try_from(pods.len()).unwrap_or(u32::MAX),
            previous_problem: earlier.last().and_then(|pod| pod.reason.clone()),
        })
    }
}
