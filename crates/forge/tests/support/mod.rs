pub mod forgejo;
pub mod github;

use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::Uri;
use nixsmith_forge::GitHost;
use reqwest::header::HeaderMap;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::timeout;

/// A git host with the public repo `nixsmith/flake`. The user `outsider` can only read it.
pub trait TestHost {
    fn host(&self) -> &dyn GitHost;
    /// The addresses of all webhooks.
    async fn webhooks(&self) -> Vec<String>;
    /// Changes everything about a webhook that a person can change.
    async fn break_webhook(&self, id: &str);
    async fn push(&self, branch: &str);
    /// Creates the branch `feature` with one new commit, and opens a pull request for it.
    async fn open_pull_request(&self) -> i64;
    /// The same from a fork that belongs to `outsider`.
    async fn open_from_fork(&self) -> i64;
    async fn close(&self, pull_request: i64);
    /// Name, state, description and address of the newest status of each name, sorted.
    async fn statuses(&self, commit: &str) -> Vec<[String; 4]>;
}

/// Reads statuses as the API describes them.
fn read_statuses(statuses: &Value, state: &str) -> Vec<[String; 4]> {
    let statuses = statuses.as_array().unwrap().iter();
    let statuses = statuses.map(|status| {
        let fields = ["context", state, "description", "target_url"];
        fields.map(|field| status[field].as_str().unwrap().to_owned())
    });
    let mut statuses: Vec<_> = statuses.collect();
    statuses.sort();
    statuses
}

type Received = (String, HeaderMap, Bytes);

/// Where the webhooks send their events.
pub struct Inbox {
    address: String,
    received: Mutex<UnboundedReceiver<Received>>,
}

impl Inbox {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (sender, received) = unbounded_channel();
        let router = Router::new().fallback(receive).with_state(sender);
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self {
            address,
            received: Mutex::new(received),
        }
    }

    pub fn address(&self, path: &str) -> String {
        format!("{}{path}", self.address)
    }

    /// The path of the address too.
    pub async fn receive(&self) -> Received {
        let mut received = self.received.lock().await;
        let next = timeout(Duration::from_secs(20), received.recv()).await;
        next.expect("no event arrived").unwrap()
    }

    pub async fn next(&self) -> (HeaderMap, Bytes) {
        let (_, headers, body) = self.receive().await;
        (headers, body)
    }
}

async fn receive(
    State(sender): State<UnboundedSender<Received>>,
    address: Uri,
    headers: HeaderMap,
    body: Bytes,
) {
    let _ = sender.send((address.path().into(), headers, body));
}
