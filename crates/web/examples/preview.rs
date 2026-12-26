//! Shows the web UI with made-up content on http://localhost:8090. `/show/<name>` switches to
//! another state, such as `empty` or `visitor`.

#[path = "../tests/support/mod.rs"]
mod support;

use support::sample;
use support::server::Server;

#[tokio::main]
async fn main() {
    let server = Server::start("127.0.0.1:8090", sample::full()).await;
    println!("{}", server.url);
    std::future::pending::<()>().await;
}
