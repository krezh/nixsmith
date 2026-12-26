use nixsmith_core::views::{BuildState, BuildSummary, RepoList, StartBuild};
use nixsmith_core::words;
use reqwest::Method;

use super::show::describe;
use super::wait::wait_for;
use crate::access::Access;
use crate::endpoint::endpoint;
use crate::output::{now, print, print_json, result, safe_text, say};
use crate::problem::Problem;

pub async fn start(
    access: &Access,
    repo: String,
    reference: Option<String>,
    wait: bool,
    json: bool,
) -> Result<bool, Problem> {
    let reference = match reference {
        Some(reference) => reference,
        None => default_branch(access, &repo).await?,
    };
    let start = StartBuild { repo, reference };
    let started = access.api()?;
    let started = started.ask(Method::POST, "builds", Some(&start)).await;
    let started = started.map_err(Problem::about(format!("The repo {}", start.repo)))?;
    finish(access, "Started", started, wait, json).await
}

async fn default_branch(access: &Access, repo: &str) -> Result<String, Problem> {
    let list: RepoList = access.api()?.get("repos").await?;
    let found = list.repos.into_iter().find(|found| found.name == repo);
    let found = found.ok_or_else(|| Problem::NotFound(format!("The repo {repo}")))?;
    found.default_branch.ok_or_else(|| {
        Problem::Choice("the default branch is not known yet. Say which branch to build".into())
    })
}

pub async fn cancel(access: &Access, build: i64, json: bool) -> Result<(), Problem> {
    let cancelled = act(access, build, "cancel").await?;
    finish(access, "Cancelled", cancelled, false, json)
        .await
        .map(drop)
}

pub async fn retry(access: &Access, build: i64, wait: bool, json: bool) -> Result<bool, Problem> {
    let retried = act(access, build, "retry").await?;
    finish(access, "Trying again", retried, wait, json).await
}

async fn act(access: &Access, build: i64, action: &str) -> Result<BuildSummary, Problem> {
    let address = endpoint(&["builds", &build.to_string(), action], &[]);
    let answer = access.api()?;
    let answer = answer.ask(Method::POST, &address, None::<&()>).await;
    answer.map_err(Problem::about(format!("Build {build}")))
}

/// Says what was done, and waits for the result if asked to.
async fn finish(
    access: &Access,
    done: &str,
    build: BuildSummary,
    wait: bool,
    json: bool,
) -> Result<bool, Problem> {
    let title = safe_text(&words::title(&build));
    let text = format!(
        "{done}: build {}, {title}\n{}/builds/{}",
        build.id, access.server, build.id
    );
    if !wait {
        match json {
            true => print_json(&build)?,
            false => print(&format!("{text}\n"))?,
        }
        return Ok(true);
    }
    say(&text);
    let details = wait_for(access, build.id).await?;
    let printed = match json {
        true => print_json(&details.build),
        false => print(&format!("\n{}", describe(&details, &access.server, now()))),
    };
    result(printed, details.build.state == BuildState::Succeeded)
}
