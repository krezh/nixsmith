use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;

use super::*;

#[test]
fn only_pods_never_give_up() {
    assert_eq!(Patience::None.waits().count(), 0);
    let minutes: Duration = Patience::Minutes.waits().sum();
    assert!(minutes < Duration::from_secs(600));

    let tries = 10_000;
    let waits: Vec<Duration> = Patience::Endless.waits().take(tries).collect();
    assert_eq!(waits.len(), tries);
    // Otherwise the server could replace a pod that only waits for its next try.
    let longest = waits.into_iter().max().unwrap();
    assert!(longest <= Duration::from_secs(60));
}

#[tokio::test]
async fn a_pod_tries_again_until_the_attempt_has_ended() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for status in ["500 Internal Server Error", "401 Unauthorized"] {
            let (mut stream, _) = listener.accept().await.unwrap();
            assert!(stream.read(&mut [0; 4096]).await.unwrap() > 0);
            let answer =
                format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            stream.write_all(answer.as_bytes()).await.unwrap();
        }
    });
    let connection = Connection::new(&url, Some("token"), Patience::Endless).unwrap();
    let told = connection.tell(Method::POST, "events", None::<&()>);
    let error = timeout(Duration::from_secs(20), told).await.unwrap();
    assert!(matches!(error, Err(ServerError::Unauthorized)));
    server.await.unwrap();
}

#[tokio::test]
async fn an_address_that_is_wrong_is_not_tried_again() {
    let connection = Connection::new("not an address", None, Patience::Endless).unwrap();
    let told = connection.tell(Method::POST, "events", None::<&()>);
    let error = timeout(Duration::from_secs(20), told).await.unwrap();
    assert!(matches!(error, Err(ServerError::Unreachable(_))));
}
