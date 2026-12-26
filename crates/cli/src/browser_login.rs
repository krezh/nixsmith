use std::io;
use std::process::Stdio;
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use nixsmith_client::{Connection, Patience};
use nixsmith_core::views::{ProgramSession, UseLoginCode};
use reqwest::{Method, Url};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::problem::Problem;

/// As long as the server gives a login.
const LONGEST_LOGIN: Duration = Duration::from_secs(15 * 60);
const LONGEST_REQUEST: Duration = Duration::from_secs(10);
const MAX_REQUEST: usize = 16 * 1024;

/// Lets the user log in with their browser, which then brings a code to a port on this machine.
pub async fn log_in(server: &str, open_browser: bool) -> Result<ProgramSession, Problem> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await;
    let listener = listener.map_err(Problem::Listen)?;
    let port = listener.local_addr().map_err(Problem::Listen)?.port();
    let (state, secret) = (random()?, random()?);
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&secret));
    let url = format!("{server}/auth/cli?port={port}&state={state}&challenge={challenge}");
    eprintln!("Log in with your browser on this machine:\n{url}");
    if open_browser {
        open(&url);
    }
    let code = timeout(LONGEST_LOGIN, wait_for_code(&listener, &state)).await;
    let code = code.map_err(|_| Problem::Login("it took too long"))??;
    let connection = Connection::new(server, None, Patience::None)?;
    let used = UseLoginCode { code, secret };
    Ok(connection
        .ask(Method::POST, "auth/cli", Some(&used))
        .await?)
}

fn random() -> Result<String, Problem> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

/// Does nothing if there is no browser, since the address is also printed.
fn open(url: &str) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let browser = Command::new(program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    drop(browser);
}

/// Browsers also open connections that they do not use, so several are read at once.
async fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String, Problem> {
    let mut requests = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted.map_err(Problem::Listen)?;
                let state = state.to_owned();
                requests.spawn(async move {
                    timeout(LONGEST_REQUEST, answer(stream, &state)).await
                });
            }
            // Matched here only roughly, since a pattern that fails would stop waiting for the others.
            Some(request) = requests.join_next() => {
                if let Ok(Ok(Ok(Some(result)))) = request {
                    return result;
                }
            }
        }
    }
}

/// Nothing if the request is not the end of this login.
async fn answer(mut stream: TcpStream, state: &str) -> io::Result<Option<Result<String, Problem>>> {
    let mut request = Vec::new();
    while !request.windows(4).any(|end| end == b"\r\n\r\n") && request.len() < MAX_REQUEST {
        if stream.read_buf(&mut request).await? == 0 {
            return Ok(None);
        }
    }
    let result = read_result(&String::from_utf8_lossy(&request), state);
    let (status, text) = match &result {
        Some(Ok(_)) => ("200 OK", "The command line program has your login."),
        Some(Err(_)) => ("200 OK", "The login did not work. Your terminal says why."),
        None => ("404 Not Found", "This is not the login that was started."),
    };
    let page = format!("<!doctype html><title>Nixsmith</title><p>{text} You can close this page.");
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{page}",
        page.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(result)
}

fn read_result(request: &str, state: &str) -> Option<Result<String, Problem>> {
    let target = request.strip_prefix("GET ")?.split(' ').next()?;
    let url = Url::parse("http://127.0.0.1").ok()?.join(target).ok()?;
    let value = |name: &str| {
        let mut pairs = url.query_pairs();
        pairs.find_map(|(found, value)| (found == name).then(|| value.into_owned()))
    };
    if value("state")? != state {
        return None;
    }
    if let Some(code) = value("code") {
        return Some(Ok(code));
    }
    Some(Err(Problem::Login(match value("error")?.as_str() {
        "expired" => "it took too long",
        "refused" => "the login provider refused it",
        "not-set-up" => "this server has no login",
        _ => "the login provider did not answer. Try again later",
    })))
}

#[cfg(test)]
#[path = "browser_login_test.rs"]
mod tests;
