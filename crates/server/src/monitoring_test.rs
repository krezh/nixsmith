use sqlx::{ConnectOptions, PgPool};

use super::*;

struct Server {
    address: String,
    database: Database,
    caches: watch::Sender<ServedCaches>,
    settings: watch::Sender<Option<Resources>>,
}

impl Server {
    async fn start(pool: &PgPool) -> Self {
        let url = pool.connect_options().to_url_lossy().to_string();
        let database = Database::connect(&url).await.unwrap();
        let caches = watch::Sender::new(ServedCaches::new());
        let settings = watch::Sender::new(None);
        let monitoring = Monitoring {
            database: database.clone(),
            caches: caches.subscribe(),
            settings: settings.subscribe(),
            max_pods: 7,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(monitoring.serve(listener));
        Self {
            address,
            database,
            caches,
            settings,
        }
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        let url = format!("{}/{path}", self.address);
        reqwest::get(url).await.unwrap()
    }

    async fn status(&self, path: &str) -> StatusCode {
        self.get(path).await.status()
    }

    async fn has_metric(&self, line: &str) -> bool {
        let text = self.get("metrics").await.text().await.unwrap();
        text.lines().any(|found| found == line)
    }
}

#[sqlx::test(migrations = false)]
async fn a_replica_is_ready_once_it_knows_the_caches(pool: PgPool) {
    let server = Server::start(&pool).await;
    assert_eq!(server.status("healthz").await, StatusCode::OK);
    let early = server.status("readyz").await;
    assert_eq!(early, StatusCode::SERVICE_UNAVAILABLE);
    // Also if there are none.
    server.caches.send_replace(ServedCaches::new());
    assert_eq!(server.status("readyz").await, StatusCode::OK);
    assert_eq!(server.status("readyz").await, StatusCode::OK);

    server.database.pool().close().await;
    for path in ["readyz", "metrics"] {
        let without_database = server.status(path).await;
        assert_eq!(without_database, StatusCode::SERVICE_UNAVAILABLE);
    }
    assert_eq!(server.status("healthz").await, StatusCode::OK);
}

#[sqlx::test(migrations = false)]
async fn metrics_say_which_replica_leads(pool: PgPool) {
    let server = Server::start(&pool).await;
    let kind = server.get("metrics").await.headers()[CONTENT_TYPE].clone();
    assert_eq!(kind, "text/plain; version=0.0.4; charset=utf-8");
    assert!(server.has_metric("nixsmith_pods_limit 7").await);
    assert!(server.has_metric("nixsmith_leader 0").await);
    server.settings.send_replace(Some(Resources::default()));
    assert!(server.has_metric("nixsmith_leader 1").await);
}
