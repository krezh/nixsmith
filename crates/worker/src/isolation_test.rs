use tokio::net::TcpListener;

use super::*;

#[tokio::test]
async fn it_waits_until_the_rules_apply() {
    let server = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = server.local_addr().unwrap().port();
    let closes = async {
        // Reachable twice, and then no more.
        for _ in 0..2 {
            server.accept().await.unwrap();
        }
        drop(server);
    };
    let waits = wait_until_out_of_reach("127.0.0.1", port, PATIENCE);
    let (result, ()) = tokio::join!(waits, closes);
    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn without_any_rules_it_gives_up() {
    let server = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = server.local_addr().unwrap().port();
    let result = wait_until_out_of_reach("127.0.0.1", port, Duration::from_millis(500)).await;
    assert_eq!(result, Err(IsolationError::Reachable));
}
