use std::time::Duration;

use nixsmith_client::{Connection, ServerError};
use reqwest::{Method, Response};
use tokio::time::sleep;

const RECONNECT: Duration = Duration::from_secs(1);
/// Connections that may fail one after the other.
const MAX_FAILURES: u32 = 10;

/// Something that the server says while it is being followed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    pub data: String,
    id: Option<String>,
}

/// Follows something on the server. Connects again after a lost connection, and also regularly
/// because the server ends every connection after a while.
pub struct Events {
    connection: Connection,
    endpoint: String,
    response: Option<Response>,
    received: Vec<u8>,
    last_id: Option<String>,
    failures: u32,
}

impl Events {
    pub fn new(connection: Connection, endpoint: String) -> Self {
        Self {
            connection,
            endpoint,
            response: None,
            received: Vec::new(),
            last_id: None,
            failures: 0,
        }
    }

    pub async fn next(&mut self) -> Result<Event, ServerError> {
        loop {
            while let Some(event) = take_event(&mut self.received) {
                if event.id.is_some() {
                    self.last_id.clone_from(&event.id);
                }
                // The server also sends comments, which keep the connection open.
                if !event.data.is_empty() {
                    self.failures = 0;
                    return Ok(event);
                }
            }
            let problem = match self.receive().await {
                Ok(true) => continue,
                Ok(false) => None,
                Err(ServerError::Unreachable(error)) => Some(error),
                Err(error) => return Err(error),
            };
            self.response = None;
            self.received.clear();
            if let Some(error) = problem {
                self.failures += 1;
                if self.failures > MAX_FAILURES {
                    return Err(error.into());
                }
            }
            sleep(RECONNECT).await;
        }
    }

    /// Returns false when the server has closed the connection.
    async fn receive(&mut self) -> Result<bool, ServerError> {
        let response = match &mut self.response {
            Some(response) => response,
            None => {
                let mut request = self.connection.request(Method::GET, &self.endpoint);
                if let Some(id) = &self.last_id {
                    request = request.header("last-event-id", id);
                }
                self.response.insert(self.connection.open(request).await?)
            }
        };
        let chunk = response.chunk().await?;
        self.received.extend(chunk.iter().flatten());
        Ok(chunk.is_some())
    }
}

/// Removes the first whole event from what was received. A packet can end anywhere.
fn take_event(received: &mut Vec<u8>) -> Option<Event> {
    let end = received.windows(2).position(|two| two == b"\n\n")?;
    let text: Vec<u8> = received.drain(..end + 2).collect();
    let mut event = Event::default();
    for line in String::from_utf8_lossy(&text).lines() {
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => event.name = value.into(),
            "id" => event.id = Some(value.into()),
            "data" => {
                if !event.data.is_empty() {
                    event.data.push('\n');
                }
                event.data.push_str(value);
            }
            _ => {}
        }
    }
    Some(event)
}

#[cfg(test)]
#[path = "events_test.rs"]
mod tests;
