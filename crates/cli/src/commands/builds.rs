use nixsmith_core::views::{BuildPage, BuildSummary};
use nixsmith_core::words;

use crate::access::Access;
use crate::arguments::Filter;
use crate::endpoint::endpoint;
use crate::output::{now, print, print_json};
use crate::problem::Problem;
use crate::table::table;

pub async fn builds(access: &Access, filter: &Filter, json: bool) -> Result<(), Problem> {
    let states = filter.state.join(",");
    let pull_request = filter.pull_request.map(|number| number.to_string());
    let before = filter.before.map(|build| build.to_string());
    let limit = filter.limit.to_string();
    let query = [
        ("repo", filter.repo.as_deref()),
        ("branch", filter.branch.as_deref()),
        ("pull_request", pull_request.as_deref()),
        ("state", Some(states.as_str()).filter(|s| !s.is_empty())),
        ("search", filter.search.as_deref()),
        ("before", before.as_deref()),
        ("limit", Some(limit.as_str())),
    ];
    let query: Vec<(&str, &str)> = query
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
        .collect();
    let page: BuildPage = access.api()?.get(&endpoint(&["builds"], &query)).await?;
    if json {
        return print_json(&page);
    }
    if page.builds.is_empty() {
        return print("There are no such builds.\n");
    }
    let now = now();
    let rows: Vec<_> = page.builds.iter().map(|build| row(build, now)).collect();
    print(&table(&rows))?;
    if let Some(next) = page.next {
        eprintln!("There are older ones: --before {next}");
    }
    Ok(())
}

fn row(build: &BuildSummary, now: i64) -> [String; 8] {
    [
        build.id.to_string(),
        words::build_state(build.state).into(),
        build.repo.clone(),
        words::from(build),
        words::short_commit(build).into(),
        words::time(build, now),
        words::outcome(build),
        words::title(build),
    ]
}
