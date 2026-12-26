use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use nixsmith_cache::{MissingFinder, Publisher, ServedCache};
use nixsmith_core::CacheName;
use nixsmith_forge::WebhookKey;
use nixsmith_login::LoginProvider;
use nixsmith_store::{Change, Database, ObjectStorage};
use tokio::sync::{broadcast, mpsc, watch};
use uuid::Uuid;

use crate::cookie_key::CookieKey;
use crate::served_repo::ServedRepo;

/// The caches to serve now, by name.
pub type ServedCaches = HashMap<CacheName, Arc<ServedCache>>;

/// The repos to serve now, by the name of their resource.
pub type ServedRepos = HashMap<String, ServedRepo>;

/// Every cache that is defined, also those that cannot be served.
pub type CacheNotes = BTreeMap<CacheName, CacheNote>;

/// What the admin said about a cache, for people to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheNote {
    pub public: bool,
    pub max_size: Option<String>,
    pub max_age: Option<String>,
    /// Why it cannot be served.
    pub problem: Option<String>,
}

#[derive(Clone)]
pub struct ApiState {
    pub database: Database,
    pub storage: ObjectStorage,
    pub publisher: Publisher,
    pub finder: MissingFinder,
    /// For reading from git hosts.
    pub http: reqwest::Client,
    /// Changes when the admin changes a cache or one of its secrets.
    pub caches: watch::Receiver<ServedCaches>,
    pub cache_notes: watch::Receiver<CacheNotes>,
    pub repos: watch::Receiver<ServedRepos>,
    pub webhook_key: WebhookKey,
    pub cookie_key: CookieKey,
    /// Without it nobody can log in, and only public repos and caches are visible.
    pub login: Option<LoginProvider>,
    /// Builder pods that need more memory.
    pub memory_requests: mpsc::Sender<MemoryRequest>,
    /// Where users reach this server, without a slash at the end.
    pub public_url: String,
    pub max_pods: u64,
    /// What `pass_on_changes` sends.
    pub changes: broadcast::Sender<Change>,
}

/// A builder pod that will soon have too little memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryRequest {
    pub attempt: Uuid,
    /// The limit it has, in bytes.
    pub limit: u64,
}

impl ApiState {
    pub fn cache(&self, name: &str) -> Option<Arc<ServedCache>> {
        self.caches.borrow().get(&CacheName(name.into())).cloned()
    }
}
