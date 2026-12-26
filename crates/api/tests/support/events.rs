use std::time::Duration;

use reqwest::{RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use tokio::time::timeout;

/// Server-sent events, as a browser reads them.
pub struct Events {
    response: Response,
    /// A packet can end in the middle of a character.
    received: Vec<u8>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Received {
    pub name: String,
    pub id: String,
    pub data: String,
}

impl Received {
    pub fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_str(&self.data).unwrap()
    }
}

impl Events {
    pub async fn open(request: RequestBuilder) -> Self {
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        Self {
            response,
            received: vec![],
        }
    }

    /// Nothing once the server has closed the connection.
    pub async fn next(&mut self) -> Option<Received> {
        loop {
            let end = self.received.windows(2).position(|two| two == b"\n\n");
            if let Some(end) = end {
                let rest = self.received.split_off(end + 2);
                let event = String::from_utf8(std::mem::replace(&mut self.received, rest)).unwrap();
                let mut read = Received::default();
                for line in event.lines().filter(|line| !line.is_empty()) {
                    let (field, value) = line.split_once(':').unwrap();
                    let value = value.strip_prefix(' ').unwrap_or(value).to_owned();
                    match field {
                        "event" => read.name = value,
                        "id" => read.id = value,
                        "data" => read.data = value,
                        _ => {}
                    }
                }
                // Browsers ignore events without data.
                if !read.data.is_empty() {
                    return Some(read);
                }
                continue;
            }
            let chunk = timeout(Duration::from_secs(10), self.response.chunk());
            let chunk = chunk.await.expect("an event").unwrap()?;
            self.received.extend_from_slice(&chunk);
        }
    }
}
