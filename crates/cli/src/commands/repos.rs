use nixsmith_core::views::{RepoList, RepoSummary};
use nixsmith_core::words;

use crate::access::Access;
use crate::output::{now, print, print_json, say};
use crate::problem::Problem;
use crate::table::table;

pub async fn repos(access: &Access, json: bool) -> Result<(), Problem> {
    let list: RepoList = access.api()?.get("repos").await?;
    if json {
        return print_json(&list);
    }
    if list.repos.is_empty() {
        return print("There are no repos that you may see.\n");
    }
    let now = now();
    let rows: Vec<_> = list.repos.iter().map(|repo| row(repo, now)).collect();
    print(&table(&rows))?;
    for repo in &list.repos {
        if let Some(problem) = &repo.problem {
            let problem = words::sentence(&problem.message);
            say(&format!("{}: {problem}", repo.name));
        }
    }
    Ok(())
}

fn row(repo: &RepoSummary, now: i64) -> [String; 4] {
    let newest = repo.newest.as_ref();
    let state = newest.map_or("No builds", |build| words::build_state(build.state));
    let about = newest.map(|build| words::newest(build, now));
    [
        repo.name.clone(),
        state.into(),
        newest.map(|build| build.id.to_string()).unwrap_or_default(),
        about.unwrap_or_default(),
    ]
}
