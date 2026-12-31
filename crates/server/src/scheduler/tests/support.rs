use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use kube::{Client, Config};
use nixsmith_api::ServedCaches;
use nixsmith_cache::{MissingFinder, ServedCache, SigningKey, Upstream, UpstreamClient};
use nixsmith_core::{BuilderEvent, CacheName, CacheSettings, EventBatch, RepoSettings};
use nixsmith_k8s::{
    BuilderPolicy, FoundPod, PodLimits, PodPhase, PodSettings, Repository, Resources,
};
use nixsmith_store::{Database, RecordEventsError};
use serde_json::{Value, from_value, json};
use sqlx::{ConnectOptions, PgPool, query, query_as, query_scalar};
use tokio::sync::watch;
use tokio::time::Instant;
use uuid::Uuid;

use crate::input_credentials::MissingCredentials;
use crate::planner::Planner;
use crate::pods::Pods;
use crate::scheduler::{Scheduler, SchedulerSettings, WorkerSettings};

const HASH: &str = "00000000000000000000000000000000";

/// Pods that do only what a test tells them.
#[derive(Default)]
pub struct FakePods {
    pub pods: RefCell<BTreeMap<(String, Uuid), PodPhase>>,
    pub refuses: Cell<bool>,
    /// The memory limit of each pod that was started.
    pub memory: RefCell<Vec<String>>,
    /// What each pod that was started has to do.
    pub jobs: RefCell<Vec<Value>>,
}

impl Pods for &FakePods {
    async fn list(&self, kind: &str) -> Result<BTreeMap<Uuid, FoundPod>, kube::Error> {
        let pods = self.pods.borrow();
        let pods = pods.iter().filter(|((of_kind, _), _)| of_kind == kind);
        let found = pods.map(|((_, id), phase)| {
            let node = Some("node-1".into());
            (
                *id,
                FoundPod {
                    phase: *phase,
                    node,
                    running_for: None,
                    problem: (*phase == PodPhase::Waiting).then(|| "no node has room".into()),
                },
            )
        });
        Ok(found.collect())
    }

    async fn start(
        &self,
        kind: &str,
        attempt: Uuid,
        settings: &PodSettings,
        job: String,
    ) -> Result<(), kube::Error> {
        if self.refuses.get() {
            return Err(kube::Error::LinesCodecMaxLineLengthExceeded);
        }
        let job = serde_json::from_str(&job).unwrap();
        self.jobs.borrow_mut().push(job);
        let mut pods = self.pods.borrow_mut();
        pods.insert((kind.into(), attempt), PodPhase::Running);
        let limits = settings.resources.limits.as_ref();
        if let Some(memory) = limits.and_then(|limits| limits.get("memory")) {
            self.memory.borrow_mut().push(memory.0.clone());
        }
        Ok(())
    }

    async fn stop(&self, kind: &str, attempt: Uuid) -> Result<(), kube::Error> {
        self.pods.borrow_mut().remove(&(kind.into(), attempt));
        Ok(())
    }
}

/// A database and a cluster with the repos `app` and `other`, which share a cache.
pub struct World {
    pub pool: PgPool,
    pub database: Database,
    pub pods: FakePods,
    pub max_pods: usize,
    pub resources: Resources,
    pub missing_credentials: MissingCredentials,
    caches: ServedCaches,
    /// The same caches, for the planner.
    served: watch::Sender<ServedCaches>,
}

/// A pod that builds a step.
#[derive(Clone, Debug)]
pub struct Builder {
    pub attempt: Uuid,
    pub step: i64,
    /// The names of what it has to build.
    pub work: String,
}

impl World {
    pub async fn new(pool: PgPool) -> Self {
        let url = pool.connect_options().to_url_lossy().to_string();
        let database = Database::connect(&url).await.unwrap();
        let name = CacheName("main".into());
        let settings = CacheSettings {
            name: name.clone(),
            public: true,
        };
        let repos = ["app", "other"].map(|repo| RepoSettings {
            resource_name: repo.into(),
            git_host: "git".into(),
            owner: "owner".into(),
            name: repo.into(),
            cache: name.clone(),
            public_read: false,
            accept_flake_config: true,
        });
        database.sync_settings(&[settings], &repos).await.unwrap();
        database.trusted_scope(&name).await.unwrap();
        let cache = ServedCache {
            name: name.clone(),
            public: true,
            readers: vec![],
            pushers: vec![],
            trusted_keys: vec![SigningKey::generate("test-1").unwrap()],
            untrusted_keys: vec![],
            upstreams: vec![],
        };
        let caches = ServedCaches::from([(name, Arc::new(cache))]);
        let mut world = Self {
            served: watch::Sender::new(caches.clone()),
            pool,
            database,
            pods: FakePods::default(),
            max_pods: 100,
            resources: Resources::default(),
            missing_credentials: MissingCredentials::default(),
            caches,
        };
        world.set_policy(json!({}));
        world.set_max_pods_of_app(None);
        world
    }

    pub fn set_policy(&mut self, spec: Value) {
        let policy = json!({"apiVersion": "nixsmith.dev/v1alpha1", "kind": "BuilderPolicy",
            "metadata": {"name": "default"}, "spec": spec});
        let policy: BuilderPolicy = from_value(policy).unwrap();
        self.resources.builder_policies = vec![Arc::new(policy)];
    }

    pub fn set_max_pods_of_app(&mut self, max_pods: Option<u32>) {
        let repository = |name: &str, max_pods| -> Arc<Repository> {
            let spec = json!({"gitHostRef": {"name": "git"}, "owner": "owner", "name": name,
                "cacheRef": {"name": "main"}, "maxPods": max_pods});
            let repository = json!({"apiVersion": "nixsmith.dev/v1alpha1", "kind": "Repository",
                "metadata": {"name": name}, "spec": spec});
            Arc::new(from_value(repository).unwrap())
        };
        self.resources.repositories = vec![repository("app", max_pods), repository("other", None)];
    }

    /// Runs the scheduler once as a server that was just started. So every test also shows that
    /// it needs nothing but the database and the pods. Returns when the next check is due.
    pub async fn check(&self) -> Option<Duration> {
        let config = Config::new("http://127.0.0.1:1".parse().unwrap());
        let worker = WorkerSettings {
            image: "test".into(),
            limits: PodLimits::default(),
        };
        let scheduler = Scheduler {
            database: self.database.clone(),
            client: Client::try_from(config).unwrap(),
            pods: &self.pods,
            settings: SchedulerSettings {
                evaluator: worker.clone(),
                builder: worker,
                worker_url: "http://localhost/worker/v1".into(),
                max_pods: self.max_pods,
                priority_class: None,
            },
            started: Instant::now()
                .checked_sub(Duration::from_secs(3600))
                .unwrap(),
        };
        let planner = self.planner(watch::channel(Some(self.resources.clone())).1);
        for build in self.database.unplanned_builds().await.unwrap() {
            assert!(planner.check(build.scope).await.unwrap());
        }
        scheduler
            .check(&self.resources, &self.caches, &self.missing_credentials)
            .await
            .unwrap()
    }

    pub fn planner(&self, settings: watch::Receiver<Option<Resources>>) -> Planner {
        Planner {
            finder: MissingFinder {
                database: self.database.clone(),
                upstream_client: UpstreamClient::new(self.database.clone()).unwrap(),
            },
            settings,
            caches: self.served.subscribe(),
        }
    }

    pub fn set_upstream(&mut self, url: &str) {
        for cache in self.caches.values_mut() {
            Arc::make_mut(cache).upstreams = vec![Upstream {
                url: url.into(),
                public_keys: vec![],
            }];
        }
        self.served.send_replace(self.caches.clone());
    }

    /// Adds derivations as `name: input input`, with their recipes.
    pub async fn derivations(&self, graph: &[&str]) {
        let bundle: Uuid =
            query_scalar("INSERT INTO derivation_bundles DEFAULT VALUES RETURNING id")
                .fetch_one(&self.pool)
                .await
                .unwrap();
        for line in graph {
            let name = line.split(':').next().unwrap();
            query(
                "WITH new AS (
                     INSERT INTO derivations (path, name, system)
                     VALUES ($1 || '.drv', $2, 'x86_64-linux') RETURNING id
                 ), output AS (
                     INSERT INTO derivation_outputs (derivation_id, name, path)
                     SELECT id, 'out', $1 FROM new
                 )
                 INSERT INTO scope_derivations (scope_id, derivation_id, bundle_id)
                 SELECT scopes.id, new.id, $3 FROM scopes, new",
            )
            .bind(path(name))
            .bind(name)
            .bind(bundle)
            .execute(&self.pool)
            .await
            .unwrap();
        }
        for line in graph {
            let (name, inputs) = line.split_once(':').unwrap();
            for input in inputs.split_whitespace() {
                query(
                    "INSERT INTO derivation_inputs (derivation_id, input_id, outputs)
                     SELECT a.id, b.id, '{out}' FROM derivations a, derivations b
                     WHERE a.name = $1 AND b.name = $2",
                )
                .bind(name)
                .bind(input)
                .execute(&self.pool)
                .await
                .unwrap();
            }
        }
    }

    /// A build that is evaluated, with these derivations as its outputs.
    pub async fn build(&self, repo: &str, outputs: &str) -> i64 {
        let build = self.queued_build(repo).await;
        query("UPDATE builds SET state = 'building', evaluated_at = now() WHERE id = $1")
            .bind(build)
            .execute(&self.pool)
            .await
            .unwrap();
        let outputs: Vec<&str> = outputs.split_whitespace().collect();
        query(
            "INSERT INTO outputs (build_id, attribute, system, derivation_id)
             SELECT $1, name, system, id FROM derivations WHERE name = ANY ($2)",
        )
        .bind(build)
        .bind(outputs)
        .execute(&self.pool)
        .await
        .unwrap();
        build
    }

    pub async fn queued_build(&self, repo: &str) -> i64 {
        query_scalar(
            "INSERT INTO builds (repo_id, scope_id, commit_id)
             SELECT repos.id, scopes.id, lpad((SELECT count(*) FROM builds)::text, 40, '0')
             FROM repos, scopes WHERE resource_name = $1 AND pull_request IS NULL RETURNING id",
        )
        .bind(repo)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// The builder pods that run now, in the order of their steps.
    pub async fn builders(&self) -> Vec<Builder> {
        let running: Vec<(Uuid, i64, String)> = query_as(
            "SELECT attempts.id, attempts.step_id, string_agg(name, ' ' ORDER BY name)
             FROM attempts JOIN step_derivations USING (step_id)
             JOIN derivations ON derivations.id = derivation_id
             WHERE attempts.finished_at IS NULL
                 AND step_derivations.state IN ('waiting', 'building')
             GROUP BY attempts.id ORDER BY step_id",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap();
        let pods = self.pods.pods.borrow();
        let builders = running.into_iter();
        builders
            .filter(|(attempt, _, _)| pods.contains_key(&("build".into(), *attempt)))
            .map(|(attempt, step, work)| Builder {
                attempt,
                step,
                work,
            })
            .collect()
    }

    pub async fn works(&self) -> Vec<String> {
        let builders = self.builders().await.into_iter();
        builders.map(|builder| builder.work).collect()
    }

    pub async fn builder_of(&self, name: &str) -> Builder {
        let mut builders = self.builders().await.into_iter();
        let builder = builders.find(|b| b.work.split(' ').any(|work| work == name));
        builder.unwrap_or_else(|| panic!("nothing builds {name}"))
    }

    pub async fn report(
        &self,
        builder: &Builder,
        event: BuilderEvent,
    ) -> Result<(), RecordEventsError> {
        let last: i64 = query_scalar("SELECT last_event FROM attempts WHERE id = $1")
            .bind(builder.attempt)
            .fetch_one(&self.pool)
            .await
            .unwrap();
        let batch = EventBatch {
            first: last.cast_unsigned() + 1,
            events: vec![event],
        };
        let database = &self.database;
        database
            .record_step(builder.attempt, builder.step, &batch)
            .await
    }

    /// Puts the output of a derivation in the cache.
    pub async fn upload(&self, name: &str) {
        query(
            "WITH object AS (
                 INSERT INTO objects (nar_hash, nar_size, file_size)
                 VALUES (sha256($1::bytea), 1, 1) RETURNING id
             ), info AS (
                 INSERT INTO path_info (scope_id, path, nar_size, refs)
                 SELECT id, $1, 1, '{}' FROM scopes RETURNING scope_id, path
             )
             INSERT INTO cache_paths (scope_id, path, object_id, added_by_kind, added_by)
             SELECT scope_id, path, object.id, 'user', 'test' FROM info, object",
        )
        .bind(path(name))
        .execute(&self.pool)
        .await
        .unwrap();
    }

    /// Lets the pod that has these derivations build them.
    pub async fn succeed(&self, names: &str) {
        for name in names.split(' ') {
            let builder = self.builder_of(name).await;
            self.report(&builder, started(name)).await.unwrap();
            self.upload(name).await;
            self.report(&builder, succeeded(name)).await.unwrap();
        }
    }

    pub async fn fail(&self, name: &str) {
        let builder = self.builder_of(name).await;
        self.report(&builder, started(name)).await.unwrap();
        self.report(&builder, failed(name)).await.unwrap();
    }

    pub fn set_phase(&self, builder: &Builder, phase: Option<PodPhase>) {
        let mut pods = self.pods.pods.borrow_mut();
        let key = ("build".into(), builder.attempt);
        match phase {
            Some(phase) => pods.insert(key, phase),
            None => pods.remove(&key),
        };
    }

    /// The state of a build, and then of its outputs with the reasons.
    pub async fn results(&self, build: i64) -> Vec<String> {
        query_scalar(
            "SELECT state FROM builds WHERE id = $1
             UNION ALL (SELECT concat_ws(' ', attribute, state, reason) FROM outputs
                 WHERE build_id = $1 ORDER BY attribute)",
        )
        .bind(build)
        .fetch_all(&self.pool)
        .await
        .unwrap()
    }
}

fn path(name: &str) -> String {
    format!("{HASH}-{name}")
}

fn recipe(name: &str) -> nixsmith_core::StorePath {
    format!("{}.drv", path(name)).parse().unwrap()
}

pub fn started(name: &str) -> BuilderEvent {
    let derivation = recipe(name);
    BuilderEvent::Started { derivation }
}

pub fn succeeded(name: &str) -> BuilderEvent {
    let derivation = recipe(name);
    BuilderEvent::Succeeded { derivation }
}

pub fn failed(name: &str) -> BuilderEvent {
    BuilderEvent::Failed {
        derivation: recipe(name),
        reason: "exit code 1".into(),
    }
}
