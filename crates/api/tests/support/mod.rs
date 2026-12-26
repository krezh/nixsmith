// Each test file uses only some of this.
#![allow(dead_code)]

pub mod events;
pub mod git_host;
pub mod oidc;
pub mod pod;
pub mod site;

use std::future::pending;
use std::path::Path;
use std::sync::Arc;

use async_compression::tokio::write::ZstdEncoder;
use nixsmith_api::{
    ApiState, CacheNote, CookieKey, MemoryRequest, ServedCaches, ServedRepos, pass_on_changes,
    serve,
};
use nixsmith_cache::{
    MissingFinder, PasswordHash, Publisher, ServedCache, SigningKey, Upstream, UpstreamClient,
};
use nixsmith_core::{CacheName, CacheSettings, NewPath, UploadedNar};
use nixsmith_login::LoginProvider;
use nixsmith_store::{Database, ObjectStorage};
use object_store::memory::InMemory;
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use sqlx::{ConnectOptions, PgPool};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc, watch};

pub const PUBLIC_URL: &str = "https://nixsmith.example";
pub const LIBRARY: &str = "00000000000000000000000000000000-library";
pub const PROGRAM: &str = "11111111111111111111111111111111-program";
pub const SYSTEM: &str = "22222222222222222222222222222222-system";

/// A server with a public cache, and a private one that uses it as upstream.
pub struct Server {
    pub url: String,
    pub http: Client,
    pub key: SigningKey,
    pub untrusted_key: SigningKey,
    pub pool: PgPool,
    pub database: Database,
    pub repos: watch::Sender<ServedRepos>,
    pub caches: watch::Sender<ServedCaches>,
    pub files: Arc<InMemory>,
    pub memory_requests: mpsc::Receiver<MemoryRequest>,
}

impl Server {
    pub async fn start(pool: PgPool) -> Self {
        Self::with_login(pool, None).await
    }

    pub async fn with_login(pool: PgPool, login: Option<LoginProvider>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/cache", listener.local_addr().unwrap());
        let key = SigningKey::generate("test-1").unwrap();
        let untrusted_key = SigningKey::generate("untrusted-1").unwrap();
        let cache = |name: &str, public, upstreams| ServedCache {
            name: CacheName(name.into()),
            public,
            readers: vec![PasswordHash::new("read")],
            pushers: vec![("ci".into(), PasswordHash::new("push"))],
            trusted_keys: vec![key.clone()],
            untrusted_keys: vec![untrusted_key.clone()],
            upstreams,
        };
        let upstream = Upstream {
            url: format!("{url}/public"),
            public_keys: vec![key.public()],
        };
        let caches = [
            cache("public", true, vec![]),
            cache("private", false, vec![upstream]),
        ];

        let database_url = pool.connect_options().to_url_lossy().to_string();
        let database = Database::connect(&database_url).await.unwrap();
        let settings = caches.each_ref().map(|cache| CacheSettings {
            name: cache.name.clone(),
            public: cache.public,
        });
        database.sync_settings(&settings, &[]).await.unwrap();
        let served: ServedCaches = caches
            .into_iter()
            .map(|cache| (cache.name.clone(), Arc::new(cache)))
            .collect();
        let note = |public| CacheNote {
            public,
            max_size: Some("500Gi".into()),
            max_age: None,
            problem: None,
        };
        let notes = [("public", true), ("private", false)];
        let notes = notes.map(|(name, public)| (CacheName(name.into()), note(public)));
        let changes = broadcast::channel(16).0;
        let (listened, sender) = (database.clone(), changes.clone());
        tokio::spawn(async move { pass_on_changes(&listened, &sender).await });
        let (caches, served_caches) = watch::channel(served);
        let (repo_sender, repos) = watch::channel(ServedRepos::new());
        let (memory_sender, memory_requests) = mpsc::channel(1);
        let files = Arc::new(InMemory::new());
        let state = ApiState {
            storage: ObjectStorage::new(files.clone()),
            publisher: Publisher {
                database: database.clone(),
                upstream_client: UpstreamClient::new(database.clone()).unwrap(),
            },
            finder: MissingFinder {
                database: database.clone(),
                upstream_client: UpstreamClient::new(database.clone()).unwrap(),
            },
            http: Client::new(),
            repos,
            webhook_key: git_host::webhook_key(),
            cookie_key: CookieKey::new("only for tests"),
            login,
            database: database.clone(),
            caches: served_caches,
            cache_notes: watch::channel(notes.into()).1,
            memory_requests: memory_sender,
            public_url: PUBLIC_URL.into(),
            max_pods: 10,
            changes,
        };
        tokio::spawn(async move {
            let web_ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/web");
            serve(listener, state, Some(&web_ui), pending()).await
        });
        Self {
            url,
            http: Client::new(),
            key,
            untrusted_key,
            repos: repo_sender,
            caches,
            pool,
            files,
            memory_requests,
            database,
        }
    }

    pub fn get(&self, path: &str) -> RequestBuilder {
        self.http.get(format!("{}/{path}", self.url))
    }

    pub fn put(&self, path: &str) -> RequestBuilder {
        self.http
            .put(format!("{}/{path}", self.url))
            .bearer_auth("push")
    }

    pub async fn upload(&self, cache: &str, contents: &[u8]) -> UploadedNar {
        let request = self.put(&format!("{cache}/upload/nar"));
        let response = request.body(compress(contents).await).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice(&response.bytes().await.unwrap()).unwrap()
    }

    pub async fn publish(&self, cache: &str, path: &str, new: &NewPath) -> Response {
        self.put(&format!("{cache}/upload/paths/{path}"))
            .header("content-type", "application/json")
            .body(serde_json::to_vec(new).unwrap())
            .send()
            .await
            .unwrap()
    }

    pub async fn add(&self, cache: &str, path: &str, references: &[&str]) -> Response {
        let uploaded = self.upload(cache, path.as_bytes()).await;
        self.publish(cache, path, &new_path(&uploaded, references))
            .await
    }

    pub async fn status(&self, path: &str) -> StatusCode {
        self.get(path).send().await.unwrap().status()
    }
}

pub async fn compress(contents: &[u8]) -> Vec<u8> {
    let mut encoder = ZstdEncoder::new(Vec::new());
    encoder.write_all(contents).await.unwrap();
    encoder.shutdown().await.unwrap();
    encoder.into_inner()
}

pub fn new_path(uploaded: &UploadedNar, references: &[&str]) -> NewPath {
    NewPath {
        object: uploaded.object,
        nar_hash: uploaded.nar_hash,
        nar_size: uploaded.nar_size,
        references: references.iter().map(|r| r.parse().unwrap()).collect(),
        ca: None,
    }
}

pub fn nar_info_of(path: &str) -> String {
    format!("{}.narinfo", &path[..32])
}
