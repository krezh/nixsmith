mod support;

use reqwest::{Client, Response, StatusCode};
use sqlx::PgPool;
use support::Server;

async fn get(server: &Server, path: &str) -> Response {
    let url = format!("{}{path}", server.url.trim_end_matches("/cache"));
    Client::new().get(url).send().await.unwrap()
}

#[sqlx::test(migrations = false)]
async fn every_other_address_is_a_page(pool: PgPool) {
    let server = Server::start(pool).await;
    for path in ["/", "/builds/5", "/repos/my.repo", "/login?problem=expired"] {
        let page = get(&server, path).await;
        assert_eq!(page.status(), StatusCode::OK, "{path}");
        assert_eq!(page.headers()["cache-control"], "no-store");
        assert!(page.text().await.unwrap().contains("<title>Nixsmith"));
    }
    let file = get(&server, "/app-1234.js").await;
    let kept = file.headers()["cache-control"].to_str().unwrap();
    assert!(kept.contains("immutable"));
    assert!(file.text().await.unwrap().contains("the web UI"));

    for path in ["/api/v1/unknown", "/auth/unknown", "/worker/v1/unknown"] {
        let status = get(&server, path).await.status();
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}
