use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use kube::{Client, ResourceExt};
use nixsmith_api::ServedCaches;
use nixsmith_cache::ServedCache;
use nixsmith_core::TrustLevel;
use nixsmith_k8s::{FoundPod, PodLimits, PodPhase, PodSettings, Resources};
use nixsmith_scheduler::{
    ActiveAttempt, Candidate, HEARTBEAT_LIMIT, Limits, PodState, START_LIMIT, Verdict, choose,
    judge, judge_lost,
};
use nixsmith_store::{
    Database, Ending, RunningEvaluation, RunningStep, StepEnding, WaitingEvaluation, WaitingStep,
    Work,
};
use tokio::time::Instant;
use tracing::{info, warn};
use uuid::Uuid;

use crate::input_credentials::{InputCredentials, MissingCredentials, read_inputs};
use crate::jobs::{build_job, evaluation_job};
use crate::pods::Pods;
use crate::repo_policy::RepoPolicy;
use crate::wake::RETRY;

const EVALUATE: &str = "evaluate";
pub const BUILD: &str = "build";

/// How to run the pods of one kind.
#[derive(Clone, Debug)]
pub struct WorkerSettings {
    pub image: String,
    pub limits: PodLimits,
}

#[derive(Clone, Debug)]
pub struct SchedulerSettings {
    pub evaluator: WorkerSettings,
    pub builder: WorkerSettings,
    /// The worker endpoints, as pods reach them.
    pub worker_url: String,
    pub max_pods: usize,
    pub priority_class: Option<String>,
}

impl SchedulerSettings {
    fn pod(
        &self,
        image: &str,
        repo: RepoPolicy<'_>,
        limits: &PodLimits,
        trust: TrustLevel,
    ) -> PodSettings {
        PodSettings {
            priority_class: self.priority_class.clone(),
            ..PodSettings::new(image, repo.policy, limits, trust)
        }
    }

    fn builder_limits(&self, repo: RepoPolicy<'_>, memory: Option<u64>) -> PodLimits {
        PodLimits::merge(repo.policy.builder.as_ref(), &self.builder.limits).with_memory(memory)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SchedulerError {
    #[error("the database did not answer")]
    Database(#[from] nixsmith_store::Error),
    #[error("Kubernetes did not answer")]
    Kubernetes(#[from] kube::Error),
    #[error("could not write a job")]
    Job(#[from] serde_json::Error),
}

/// Takes every build from its evaluation to its end, except for dividing it into steps, which
/// `Planner` does in the meantime. All it knows is in the database and in Kubernetes, so another
/// replica can go on at any point.
pub struct Scheduler<P> {
    pub database: Database,
    pub client: Client,
    pub pods: P,
    pub settings: SchedulerSettings,
    pub started: Instant,
}

#[derive(Clone, Debug)]
enum Waiting {
    Evaluation(WaitingEvaluation),
    Step(WaitingStep),
}

impl<P: Pods> Scheduler<P> {
    /// Returns when to check again if nothing changes before: when a running pod has been silent
    /// for too long, or soon if something did not work.
    pub async fn check(
        &self,
        resources: &Resources,
        caches: &ServedCaches,
        missing_credentials: &MissingCredentials,
    ) -> Result<Option<Duration>, SchedulerError> {
        for superseded in self.database.superseded_builds().await? {
            let build = superseded.build;
            let reason = match (superseded.is_refused, superseded.is_replaced) {
                (true, _) => "its pull request is not allowed any more",
                (false, true) => "a newer commit replaced this one",
                (false, false) => "its branch was deleted, or its pull request closed",
            };
            if self.database.cancel_superseded(superseded, reason).await? {
                info!(build, reason, "cancelled a build");
            }
        }
        let evaluations = self.check_evaluations().await?;
        let steps = self.check_steps(resources).await?;
        self.database.settle().await?;
        let all_started = self
            .start_waiting(resources, caches, missing_credentials)
            .await?;
        let retry = (!all_started).then_some(RETRY);
        Ok([evaluations, steps, retry].into_iter().flatten().min())
    }

    async fn check_evaluations(&self) -> Result<Option<Duration>, SchedulerError> {
        let mut next = None;
        let mut pods = self.list(EVALUATE).await?;
        for running in self.database.running_evaluations().await? {
            let RunningEvaluation { attempt, build, .. } = running;
            let pod = pods.get(&attempt);
            let active = self.active(running.silent, running.lost_before, pod);
            let verdict = explain(judge(&active, pod.map(state)), pod);
            let (reason, gives_up) = match verdict {
                Verdict::Continue => {
                    next = earliest(next, limit(&active, pod));
                    pods.remove(&attempt);
                    continue;
                }
                Verdict::Retry(reason) => (reason, false),
                Verdict::OutOfMemory => ("out of memory".into(), true),
                Verdict::LimitReached(reason) | Verdict::GiveUp(reason) => (reason, true),
            };
            warn!(%attempt, build, reason, "an evaluation was lost");
            let database = &self.database;
            if gives_up {
                database.fail_evaluation(attempt, build, &reason).await?;
            } else {
                database
                    .end_attempt(attempt, Ending::Lost, Some(&reason))
                    .await?;
            }
        }
        self.stop_others(EVALUATE, pods).await?;
        Ok(next)
    }

    async fn check_steps(&self, resources: &Resources) -> Result<Option<Duration>, SchedulerError> {
        let mut next = None;
        let mut pods = self.list(BUILD).await?;
        for running in self.database.running_steps().await? {
            let RunningStep { attempt, step, .. } = running;
            let pod = pods.get(&attempt);
            let active = self.active(running.silent, running.lost_before, pod);
            let mut verdict = explain(judge(&active, pod.map(state)), pod);
            if verdict == Verdict::OutOfMemory {
                let repo = running.repo.as_deref();
                let repo = repo.and_then(|repo| RepoPolicy::find(resources, repo));
                let limits = repo.map(|repo| self.settings.builder_limits(repo, running.memory));
                let limits = limits.unwrap_or_default();
                let limit = limits
                    .memory()
                    .map(|bytes| format!(" with a limit of {} MiB", bytes >> 20));
                let reason = format!("out of memory{}", limit.unwrap_or_default());
                if let Some(memory) = limits.more_memory() {
                    warn!(%attempt, step, reason, memory, "the next builder gets more memory");
                    let ending = StepEnding::MoreMemory { memory, reason };
                    self.database.end_step(attempt, step, &ending).await?;
                    continue;
                }
                verdict = Verdict::LimitReached(reason);
            }
            if let Verdict::LimitReached(reason) = &verdict
                && running.building == 0
            {
                // Nothing can be blamed, and without a limit this would go on forever.
                verdict = judge_lost(&active, reason);
            }
            let ending = match verdict {
                Verdict::Continue => {
                    next = earliest(next, limit(&active, pod));
                    pods.remove(&attempt);
                    continue;
                }
                Verdict::OutOfMemory => StepEnding::FailBuilding("out of memory".into()),
                Verdict::Retry(reason) => StepEnding::Retry(reason),
                Verdict::LimitReached(reason) => StepEnding::FailBuilding(reason),
                Verdict::GiveUp(reason) => StepEnding::FailAll(reason),
            };
            warn!(%attempt, step, ?ending, "a builder was lost");
            self.database.end_step(attempt, step, &ending).await?;
        }
        self.stop_others(BUILD, pods).await?;
        Ok(next)
    }

    fn active(&self, silent: Duration, lost_before: u32, pod: Option<&FoundPod>) -> ActiveAttempt {
        // Nobody can answer before the container starts, which can take long for a new image.
        let running_for = pod.and_then(|pod| pod.running_for);
        ActiveAttempt {
            // Pods could not reach the server while it was down.
            silent: silent
                .min(self.started.elapsed())
                .min(running_for.unwrap_or(Duration::MAX)),
            lost_before,
        }
    }

    /// Lists the pods of a kind, and remembers on which nodes they run.
    async fn list(&self, kind: &str) -> Result<BTreeMap<Uuid, FoundPod>, SchedulerError> {
        let pods = self.pods.list(kind).await?;
        let nodes = pods.iter();
        let nodes = nodes.filter_map(|(attempt, pod)| Some((*attempt, pod.node.clone()?)));
        let nodes: Vec<_> = nodes.collect();
        self.database.record_nodes(&nodes).await?;
        Ok(pods)
    }

    /// Stops pods whose attempt has ended.
    async fn stop_others(
        &self,
        kind: &str,
        pods: BTreeMap<Uuid, FoundPod>,
    ) -> Result<(), SchedulerError> {
        for attempt in pods.into_keys() {
            self.pods.stop(kind, attempt).await?;
        }
        Ok(())
    }

    /// Returns false if a pod could not start.
    async fn start_waiting(
        &self,
        resources: &Resources,
        caches: &ServedCaches,
        MissingCredentials(missing_credentials): &MissingCredentials,
    ) -> Result<bool, SchedulerError> {
        let mut all_started = true;
        let mut running: HashMap<String, usize> = HashMap::new();
        for evaluation in self.database.running_evaluations().await? {
            *running.entry(evaluation.repo).or_default() += 1;
        }
        for step in self.database.running_steps().await? {
            *running.entry(step.repo.unwrap_or_default()).or_default() += 1;
        }
        let evaluations = self.database.waiting_evaluations().await?.into_iter();
        let evaluations = evaluations.map(|waiting| Candidate {
            repo: waiting.repo.clone(),
            build: waiting.build,
            waiting_builds: 1,
            work: Waiting::Evaluation(waiting),
        });
        let steps = self.database.waiting_steps().await?.into_iter();
        let steps = steps.map(|waiting| Candidate {
            repo: waiting.repo.clone(),
            build: waiting.build,
            waiting_builds: waiting.waiting_builds,
            work: Waiting::Step(waiting),
        });
        // Without its settings, work waits and takes no place. The conditions say what is missing.
        let candidates = evaluations.chain(steps).filter(|candidate| {
            let (cache, needs_inputs) = match &candidate.work {
                Waiting::Evaluation(waiting) => {
                    (&waiting.cache, waiting.trust == TrustLevel::Trusted)
                }
                Waiting::Step(waiting) => (&waiting.cache, false),
            };
            caches.contains_key(cache)
                && RepoPolicy::find(resources, &candidate.repo).is_some()
                && !(needs_inputs && missing_credentials.contains(&candidate.repo))
        });
        let per_repo = resources.repositories.iter().filter_map(|repository| {
            let limit = usize::try_from(repository.spec.max_pods?).ok()?;
            Some((repository.name_any(), limit))
        });
        let limits = Limits {
            total: self.settings.max_pods,
            per_repo: per_repo.collect(),
        };
        for work in choose(candidates.collect(), running, &limits) {
            // An attempt whose pod could not start is replaced like a lost one.
            if let Err(error) = self.start(resources, caches, &work).await {
                let error = &error as &dyn std::error::Error;
                warn!(error, ?work, "could not start a pod, retrying");
                all_started = false;
            }
        }
        Ok(all_started)
    }

    async fn start(
        &self,
        resources: &Resources,
        caches: &ServedCaches,
        work: &Waiting,
    ) -> Result<(), SchedulerError> {
        let (repo, cache) = match work {
            Waiting::Evaluation(waiting) => (&waiting.repo, &waiting.cache),
            Waiting::Step(waiting) => (&waiting.repo, &waiting.cache),
        };
        let (Some(repo), Some(cache)) = (RepoPolicy::find(resources, repo), caches.get(cache))
        else {
            return Ok(());
        };
        let cache = &ServedCache {
            upstreams: cache.all_upstreams(&self.database).await?,
            ..ServedCache::clone(cache)
        };
        let server = &self.settings.worker_url;
        match work {
            Waiting::Evaluation(waiting) => {
                let build = waiting.build;
                // Secrets of private inputs only go to trusted builds.
                let inputs = match &repo.repository.input_credentials_secret_ref {
                    Some(reference) if waiting.trust == TrustLevel::Trusted => {
                        read_inputs(&self.client, reference).await?
                    }
                    _ => Ok(InputCredentials::default()),
                };
                let inputs = match inputs {
                    Ok(inputs) => inputs,
                    Err(problem) => {
                        // The secret went away just now, which starts another round.
                        warn!(%problem, build, "an evaluation has to wait");
                        return Ok(());
                    }
                };
                let attempt = self.database.start_attempt(Work::Evaluation(build)).await?;
                let Some((attempt, token)) = attempt else {
                    return Ok(());
                };
                info!(%attempt, build, "starting an evaluation");
                let job = evaluation_job(server, &token, waiting, repo, cache, inputs);
                let worker = &self.settings.evaluator;
                let limits = PodLimits::merge(repo.policy.evaluator.as_ref(), &worker.limits);
                let settings = &self.settings;
                let settings = settings.pod(&worker.image, repo, &limits, waiting.trust);
                let job = serde_json::to_string(&job)?;
                self.pods.start(EVALUATE, attempt, &settings, job).await?;
            }
            Waiting::Step(waiting) => {
                let step = waiting.step;
                self.database.assign_step(step, waiting.build).await?;
                let attempt = self.database.start_attempt(Work::Step(step)).await?;
                let Some((attempt, token)) = attempt else {
                    return Ok(());
                };
                info!(%attempt, step, build = waiting.build, "starting a step");
                let settings = &self.settings;
                let limits = settings.builder_limits(repo, waiting.memory);
                let job = build_job(server, &token, waiting.trust, repo, cache, &limits);
                let settings = settings.pod(&settings.builder.image, repo, &limits, waiting.trust);
                let job = serde_json::to_string(&job)?;
                self.pods.start(BUILD, attempt, &settings, job).await?;
            }
        }
        Ok(())
    }
}

/// When a pod has been silent for too long, unless it starts or answers before.
fn limit(attempt: &ActiveAttempt, pod: Option<&FoundPod>) -> Option<Duration> {
    let limit = match pod?.phase {
        PodPhase::Running => HEARTBEAT_LIMIT,
        PodPhase::Waiting => START_LIMIT,
        _ => return None,
    };
    // A bit later, so that the limit has passed for certain.
    Some(limit.saturating_sub(attempt.silent) + Duration::from_secs(1))
}

/// Adds what Kubernetes says about a pod that never started.
fn explain(verdict: Verdict, pod: Option<&FoundPod>) -> Verdict {
    let Some(problem) = pod.and_then(|pod| pod.problem.as_ref()) else {
        return verdict;
    };
    match verdict {
        Verdict::Retry(reason) => Verdict::Retry(format!("{reason}: {problem}")),
        Verdict::GiveUp(reason) => Verdict::GiveUp(format!("{reason}: {problem}")),
        verdict => verdict,
    }
}

fn earliest(a: Option<Duration>, b: Option<Duration>) -> Option<Duration> {
    a.into_iter().chain(b).min()
}

fn state(pod: &FoundPod) -> PodState {
    match pod.phase {
        PodPhase::Waiting => PodState::Waiting,
        PodPhase::Running => PodState::Running,
        PodPhase::OutOfMemory => PodState::OutOfMemory,
        PodPhase::TimedOut => PodState::TimedOut,
        PodPhase::Ended => PodState::Ended,
    }
}

#[cfg(test)]
mod tests;
