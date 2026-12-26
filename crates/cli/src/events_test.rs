use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use nixsmith_client::Patience;
use tokio::net::TcpListener;

use super::*;

#[test]
fn events_are_read_once_they_are_whole() {
    let mut received = b":\n\nevent: lines\nid: a:7\ndata: {\"a\": 1}\n\nevent: end\nda".to_vec();
    assert_eq!(take_event(&mut received), Some(Event::default()));
    let lines = Event {
        name: "lines".into(),
        data: "{\"a\": 1}".into(),
        id: Some("a:7".into()),
    };
    assert_eq!(take_event(&mut received), Some(lines));
    assert_eq!(take_event(&mut received), None);
    received.extend_from_slice(b"ta: 1\ndata: 2\n\n");
    let end = take_event(&mut received).unwrap();
    assert_eq!((end.name.as_str(), end.data.as_str()), ("end", "1\n2"));
    assert!(received.is_empty());
}

#[tokio::test]
async fn a_closed_connection_goes_on_after_the_last_event() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let ids = seen.clone();
    let answer = move |headers: HeaderMap| async move {
        let id = headers.get("last-event-id").cloned();
        let mut ids = ids.lock().unwrap();
        ids.push(id.map(|id| id.to_str().unwrap().to_owned()));
        match ids.len() {
            // The second one is cut off, and the server restarts after it.
            1 => "event: lines\nid: a:1\ndata: 1\n\nevent: li".into_response(),
            2 => StatusCode::BAD_GATEWAY.into_response(),
            3 => "event: end\ndata: {}\n\n".into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().route("/log", get(answer));
    tokio::spawn(async move { axum::serve(listener, router).await });

    let connection = Connection::new(&url, None, Patience::None).unwrap();
    let mut events = Events::new(connection, "log".into());
    assert_eq!(events.next().await.unwrap().data, "1");
    assert_eq!(events.next().await.unwrap().name, "end");
    let last = Some("a:1".to_owned());
    assert_eq!(*seen.lock().unwrap(), [None, last.clone(), last]);
    // A refusal is final.
    let error = events.next().await.unwrap_err();
    assert!(matches!(error, ServerError::Refused { status, .. } if status == 404));
}
