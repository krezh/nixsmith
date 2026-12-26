use gloo_net::http::{Request, Response};
use nixsmith_core::views::{BuildSummary, StartBuild};
use serde::de::DeserializeOwned;

/// Why the server's answer cannot be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// It does not exist, or needs a login.
    NotFound,
    /// The session has ended.
    LoginNeeded,
    /// The server said why.
    Refused(String),
    /// No answer, or not one that this page understands.
    NoAnswer,
}

impl Problem {
    pub fn text(&self) -> String {
        match self {
            Self::NotFound => "This does not exist any more.".into(),
            Self::LoginNeeded => "Your login has ended. Log in again.".into(),
            Self::Refused(reason) => nixsmith_core::words::sentence(reason),
            Self::NoAnswer => "The server did not answer. Try again.".into(),
        }
    }
}

pub fn url(path: &str) -> String {
    format!("/api/v1/{path}")
}

pub async fn read<T: DeserializeOwned>(path: &str) -> Result<T, Problem> {
    let response = Request::get(&url(path)).send().await;
    let response = check(response).await?;
    response.json().await.map_err(|_| Problem::NoAnswer)
}

pub async fn read_text(path: &str) -> Result<String, Problem> {
    let response = check(Request::get(&url(path)).send().await).await?;
    response.text().await.map_err(|_| Problem::NoAnswer)
}

pub async fn start_build(start: &StartBuild) -> Result<BuildSummary, Problem> {
    let request = Request::post(&url("builds")).json(start);
    let response = request.map_err(|_| Problem::NoAnswer)?.send().await;
    let response = check(response).await?;
    response.json().await.map_err(|_| Problem::NoAnswer)
}

/// `cancel` or `retry`.
pub async fn act(build: i64, action: &str) -> Result<(), Problem> {
    let request = Request::post(&url(&format!("builds/{build}/{action}")));
    check(request.send().await).await.map(drop)
}

async fn check(response: Result<Response, gloo_net::Error>) -> Result<Response, Problem> {
    let response = response.map_err(|_| Problem::NoAnswer)?;
    match response.status() {
        200..=299 => Ok(response),
        404 => Err(Problem::NotFound),
        401 => Err(Problem::LoginNeeded),
        400..=499 => {
            let reason = response.text().await.unwrap_or_default();
            Err(Problem::Refused(reason.trim().into()))
        }
        _ => Err(Problem::NoAnswer),
    }
}

/// Makes a name safe inside an address.
pub fn escape(name: &str) -> String {
    js_sys::encode_uri_component(name).into()
}
