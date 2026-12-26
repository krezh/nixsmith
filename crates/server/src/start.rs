use std::env;
use std::num::ParseIntError;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use futures::FutureExt;
use nixsmith_api::{
    ApiState, CacheNotes, CookieKey, ServedCaches, ServedRepos, pass_on_changes, serve,
};
use nixsmith_cache::{
    MissingFinder, Publisher, StorageCheckError, UpstreamClient, check_that_both_have_files,
};
use nixsmith_forge::WebhookKey;
use nixsmith_k8s::{PodLimits, WorkerPods};
use nixsmith_login::InvalidSettings;
use nixsmith_store::{ConnectError, Database, ObjectStorage, StorageError};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::{Instant, timeout};
use tracing::info;

use crate::cleaner::{HistoryAges, InvalidAge, Signals};
use crate::controller::{Controller, Published};
use crate::login::login_provider;
use crate::monitoring::Monitoring;
use crate::planner::Planner;
use crate::repo_checks::{RepoChecker, Reports};
use crate::scheduler::{Scheduler, SchedulerSettings, WorkerSettings};
use crate::statuses::StatusSender;
use crate::stop_signal::StopSignal;
use crate::{cleaner, log_archiver, memory};

const DEFAULT_ADDRESS: &str = "[::]:8080";
const DEFAULT_MONITORING_ADDRESS: &str = "[::]:8081";
const DEFAULT_MAX_PODS: usize = 10;
/// How many pods can wait for more memory at the same time.
const MEMORY_REQUESTS: usize = 256;
/// How many changes a page can be behind before it reads everything again.
const CHANGES: usize = 256;
/// How long requests may take after the server was asked to stop. The chart gives it a bit more.
const STOP_TIME: Duration = Duration::from_secs(20);

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("the environment variable {0} is not set")]
    NotSet(&'static str),
    #[error("the environment variable {0} is not usable")]
    Limits(&'static str, #[source] serde_json::Error),
    #[error("MAX_PODS has to be a number")]
    MaxPods(#[from] ParseIntError),
    #[error("PUBLIC_URL has to start with https:// or http://")]
    PublicUrl,
    #[error("WEBHOOK_KEY has to be at least 32 characters long")]
    WebhookKey,
    #[error(transparent)]
    Age(#[from] InvalidAge),
    #[error("the OIDC settings are not usable")]
    Login(#[from] InvalidSettings),
    #[error("the database is not usable")]
    Database(#[from] ConnectError),
    #[error("the S3 settings are not usable")]
    Storage(#[from] StorageError),
    #[error("the database and the S3 bucket cannot be used together")]
    StorageCheck(#[from] StorageCheckError),
    #[error("could not set up HTTPS")]
    Http(#[from] nixsmith_cache::HttpError),
    #[error("could not connect to Kubernetes")]
    Kubernetes(#[from] kube::Error),
    #[error("could not listen for requests or signals")]
    Listen(#[from] std::io::Error),
}

pub async fn run() -> Result<(), StartError> {
    let mut signal = StopSignal::listen()?;
    let url = required("DATABASE_URL")?;
    let address = env::var("LISTEN_ADDRESS").unwrap_or_else(|_| DEFAULT_ADDRESS.into());
    let monitoring_address =
        env::var("MONITORING_ADDRESS").unwrap_or_else(|_| DEFAULT_MONITORING_ADDRESS.into());
    let pod_namespace = required("POD_NAMESPACE")?;
    let settings = SchedulerSettings {
        evaluator: worker("EVALUATOR_IMAGE", "EVALUATOR_LIMITS")?,
        builder: worker("BUILDER_IMAGE", "BUILDER_LIMITS")?,
        worker_url: format!(
            "{}/worker/v1",
            required("WORKER_URL")?.trim_end_matches('/')
        ),
        max_pods: match env::var("MAX_PODS") {
            Ok(number) => number.parse()?,
            Err(_) => DEFAULT_MAX_PODS,
        },
        priority_class: env::var("POD_PRIORITY_CLASS").ok(),
    };
    let public_url = required("PUBLIC_URL")?.trim_end_matches('/').to_owned();
    if !["https://", "http://"]
        .iter()
        .any(|start| public_url.starts_with(start))
    {
        return Err(StartError::PublicUrl);
    }
    let secret = required("WEBHOOK_KEY")?;
    let webhook_key = WebhookKey::new(&secret).ok_or(StartError::WebhookKey)?;
    let login = login_provider(&public_url)?;
    let web_ui = env::var_os("WEB_DIR").map(PathBuf::from);
    let ages = HistoryAges::from_env()?;
    let storage = ObjectStorage::from_env()?;
    let database = Database::open(&url).await?;
    check_that_both_have_files(&database, &storage).await?;
    database.migrate().await?;
    let client = kube::Client::try_default().await?;
    let upstream_client = UpstreamClient::new(database.clone())?;
    let publisher = Publisher {
        upstream_client: upstream_client.clone(),
        database: database.clone(),
    };
    let finder = MissingFinder {
        upstream_client,
        database: database.clone(),
    };
    let (cache_sender, caches) = watch::channel(ServedCaches::new());
    let (note_sender, cache_notes) = watch::channel(CacheNotes::new());
    let (changes, _) = broadcast::channel(CHANGES);
    let max_pods = settings.max_pods;
    let (repo_sender, repos) = watch::channel(ServedRepos::new());
    let (target_sender, targets) = watch::channel(None);
    let (settings_sender, saved_settings) = watch::channel(None);
    let published = Published {
        caches: cache_sender,
        cache_notes: note_sender,
        repos: repo_sender,
        targets: target_sender,
        settings: settings_sender,
    };
    let reports = Arc::new(Reports::default());
    let checker = RepoChecker {
        database: database.clone(),
        key: webhook_key.clone(),
        public_url: public_url.clone(),
        reports: reports.clone(),
    };
    let statuses = StatusSender {
        database: database.clone(),
        public_url: public_url.clone(),
        reports: reports.clone(),
    };
    let (memory_sender, memory_requests) = mpsc::channel(MEMORY_REQUESTS);
    let pods = WorkerPods::new(&client, &pod_namespace);
    let scheduler = Scheduler {
        database: database.clone(),
        client: client.clone(),
        pods: pods.clone(),
        settings,
        started: Instant::now(),
    };
    let monitoring = Monitoring {
        database: database.clone(),
        caches: caches.clone(),
        settings: saved_settings.clone(),
        max_pods,
    };
    let planner = Planner {
        finder: finder.clone(),
        settings: saved_settings,
        caches: caches.clone(),
    };
    let signals = Signals {
        targets: targets.clone(),
        caches: cache_notes.clone(),
        changes: changes.subscribe(),
    };
    let state = ApiState {
        database: database.clone(),
        storage: storage.clone(),
        publisher,
        finder,
        http: reqwest::Client::builder().build()?,
        caches,
        cache_notes,
        repos,
        webhook_key,
        cookie_key: CookieKey::new(&secret),
        login,
        memory_requests: memory_sender,
        public_url,
        max_pods: max_pods as u64,
        changes: changes.clone(),
    };
    let controller = Controller {
        database: database.clone(),
        storage: storage.clone(),
        client,
        published,
        reports,
        scheduler,
        changes: changes.clone(),
    };
    let listener = TcpListener::bind(&address).await?;
    let monitoring_listener = TcpListener::bind(&monitoring_address).await?;
    info!(address, monitoring_address, "listening");
    let (stop, stopped) = oneshot::channel::<()>();
    let stopped = stopped.map(drop);
    let mut server = pin!(serve(listener, state, web_ui.as_deref(), stopped));
    // When this ends, everything but the server is dropped, so another replica can lead at once.
    tokio::select! {
        result = &mut server => return Ok(result?),
        result = monitoring.serve(monitoring_listener) => return Ok(result?),
        () = signal.received() => info!("stopping"),
        () = memory::run(&pods, memory_requests) => {}
        () = pass_on_changes(&database, &changes) => {}
        () = log_archiver::run(&database, &storage, targets.clone(), changes.subscribe()) => {}
        () = cleaner::run(&database, &storage, ages, signals) => {}
        () = checker.run(targets.clone(), changes.subscribe()) => {}
        () = statuses.run(targets, changes.subscribe()) => {}
        () = planner.run(changes.subscribe()) => {}
        () = controller.run() => {}
    }
    drop(stop);
    // Pages that are open follow the changes for ever.
    timeout(STOP_TIME, server).await.unwrap_or(Ok(()))?;
    Ok(())
}

fn worker(image: &'static str, limits: &'static str) -> Result<WorkerSettings, StartError> {
    Ok(WorkerSettings {
        image: required(image)?,
        limits: match env::var(limits) {
            Ok(text) => {
                serde_json::from_str(&text).map_err(|error| StartError::Limits(limits, error))?
            }
            Err(_) => PodLimits::default(),
        },
    })
}

pub fn required(name: &'static str) -> Result<String, StartError> {
    env::var(name).map_err(|_| StartError::NotSet(name))
}
