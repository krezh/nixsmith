use std::time::Duration;

use reqwest::{Client, Method, RequestBuilder, Response, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::time::sleep;
use tracing::warn;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Without any data in this time, a connection counts as broken.
const READ_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("the server does not accept the token, or not any more")]
    Unauthorized,
    #[error("the server refused a request: {reason}")]
    Refused { status: StatusCode, reason: String },
    #[error("the server did not answer")]
    Unreachable(#[from] reqwest::Error),
    #[error("the server gave an unusable answer")]
    Answer(#[from] serde_json::Error),
    #[error("could not read what to send")]
    Read(#[from] std::io::Error),
}

/// What to do while the server cannot be reached or has a problem of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Patience {
    /// Give up at once, because someone is waiting.
    None,
    /// Try again for about five minutes. The server may be restarting.
    Minutes,
    /// Try again for as long as the program runs. For pods, which have a time limit, and whose work
    /// would otherwise be lost.
    Endless,
}

impl Patience {
    /// The time before each new try.
    fn waits(self) -> impl Iterator<Item = Duration> {
        let (waits, last): (&[u64], _) = match self {
            Self::None => (&[], None),
            Self::Minutes => (&[1, 2, 5, 10, 30, 60, 90, 120], None),
            // The server replaces a pod that it does not hear from for two minutes.
            Self::Endless => (&[1, 2, 5, 10], Some(30)),
        };
        let last = last.into_iter().cycle();
        waits.iter().copied().chain(last).map(Duration::from_secs)
    }
}

/// Sends requests to one part of the server's API.
#[derive(Clone)]
pub struct Connection {
    http: Client,
    url: String,
    token: Option<String>,
    patience: Patience,
}

impl Connection {
    pub fn new(url: &str, token: Option<&str>, patience: Patience) -> Result<Self, ServerError> {
        let http = Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()?;
        Ok(Self {
            http,
            url: url.trim_end_matches('/').into(),
            token: token.map(Into::into),
            patience,
        })
    }

    pub async fn get<T: DeserializeOwned>(&self, endpoint: &str) -> Result<T, ServerError> {
        self.ask(Method::GET, endpoint, None::<&()>).await
    }

    /// Reads an answer. A request without a body has nothing.
    pub async fn ask<T: DeserializeOwned>(
        &self,
        method: Method,
        endpoint: &str,
        body: Option<&(impl Serialize + ?Sized)>,
    ) -> Result<T, ServerError> {
        let request = || self.json(method.clone(), endpoint, body);
        let answer = self.send(request).await?;
        Ok(serde_json::from_slice(&answer)?)
    }

    /// For requests whose answer says nothing more.
    pub async fn tell(
        &self,
        method: Method,
        endpoint: &str,
        body: Option<&(impl Serialize + ?Sized)>,
    ) -> Result<(), ServerError> {
        let request = || self.json(method.clone(), endpoint, body);
        self.send(request).await.map(drop)
    }

    pub fn request(&self, method: Method, endpoint: &str) -> RequestBuilder {
        let request = self
            .http
            .request(method, format!("{}/{endpoint}", self.url));
        match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    fn json(
        &self,
        method: Method,
        endpoint: &str,
        body: Option<&(impl Serialize + ?Sized)>,
    ) -> Result<RequestBuilder, ServerError> {
        let request = self.request(method, endpoint);
        Ok(match body {
            Some(body) => request
                .header("content-type", "application/json")
                .body(serde_json::to_vec(body)?),
            None => request,
        })
    }

    /// The function is called again for each try, since a stream can only be read once.
    pub async fn send(
        &self,
        request: impl Fn() -> Result<RequestBuilder, ServerError>,
    ) -> Result<Vec<u8>, ServerError> {
        let mut waits = self.patience.waits();
        loop {
            let error = match read(request()?).await {
                // A request that cannot be made does not get better.
                Err(ServerError::Unreachable(error)) if !error.is_builder() => error,
                answer => return answer,
            };
            let Some(wait) = waits.next() else {
                return Err(error.into());
            };
            let error = &error as &dyn std::error::Error;
            warn!(error, "the server did not answer, retrying");
            sleep(wait).await;
        }
    }

    /// Tries once, and leaves reading the answer to the caller.
    pub async fn open(&self, request: RequestBuilder) -> Result<Response, ServerError> {
        open(request).await
    }
}

async fn open(request: RequestBuilder) -> Result<Response, ServerError> {
    let response = request.send().await?;
    let status = response.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err(ServerError::Unauthorized);
    }
    if status.is_client_error() {
        let reason = response.text().await?.trim().into();
        return Err(ServerError::Refused { status, reason });
    }
    Ok(response.error_for_status()?)
}

async fn read(request: RequestBuilder) -> Result<Vec<u8>, ServerError> {
    Ok(open(request).await?.bytes().await?.into())
}

#[cfg(test)]
#[path = "connection_test.rs"]
mod tests;
