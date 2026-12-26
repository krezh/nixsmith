use nixsmith_core::views::LogLines;
use reqwest::Method;

use super::log_choice::choose_log;
use super::show::read;
use crate::access::Access;
use crate::endpoint::endpoint;
use crate::events::Events;
use crate::output::{LogPrinter, say};
use crate::problem::Problem;

pub async fn log(
    access: &Access,
    build: i64,
    output: Option<&str>,
    follow: bool,
) -> Result<(), Problem> {
    let details = read(access, build).await?;
    let name = choose_log(&details, output)?;
    if output.is_none() {
        say(&format!("The log of {name}:"));
    }
    let id = build.to_string();
    let parts = ["builds", &id, "logs", &name];
    let missing = format!("A log of {name}");
    if follow {
        let address = endpoint(&parts, &[("follow", "true")]);
        return follow_log(Events::new(access.api()?, address), &missing).await;
    }
    let api = access.api()?;
    let request = api.request(Method::GET, &endpoint(&parts, &[]));
    let response = api.open(request).await;
    let mut response = response.map_err(Problem::about(missing))?;
    let mut printer = LogPrinter::new();
    let mut is_empty = true;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| Problem::Server(e.into()))?
    {
        is_empty &= chunk.is_empty();
        printer.add(&chunk)?;
    }
    if is_empty {
        eprintln!("The log is empty.");
    }
    printer.finish()
}

async fn follow_log(mut events: Events, missing: &str) -> Result<(), Problem> {
    let mut printer = LogPrinter::new();
    let mut has_lines = false;
    loop {
        let event = events.next().await.map_err(Problem::about(missing))?;
        match event.name.as_str() {
            "lines" => {
                let lines: LogLines = serde_json::from_str(&event.data)
                    .map_err(|error| Problem::Server(error.into()))?;
                if lines.is_start && has_lines {
                    eprintln!("The pod was lost. This is the log of the next one:");
                }
                has_lines = true;
                printer.add(lines.text.as_bytes())?;
            }
            "end" => return printer.finish(),
            _ => {}
        }
    }
}
