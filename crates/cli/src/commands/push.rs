use std::collections::HashSet;

use nixsmith_client::{Patience, closure, upload_closure};
use nixsmith_core::views::{StartPush, StartedPush};
use nixsmith_core::words::{count, number};
use nixsmith_core::{PushName, StorePath};
use reqwest::Method;
use serde::Serialize;

use crate::access::Access;
use crate::arguments::Push;
use crate::endpoint::endpoint;
use crate::output::{print, print_json};
use crate::problem::Problem;
use crate::results::find_result;

/// What a push did.
#[derive(Serialize)]
struct Pushed {
    id: i64,
    cache: String,
    name: Option<PushName>,
    roots: Vec<StorePath>,
    /// Everything that belongs to it.
    paths: usize,
    /// Those that were not in the cache before.
    uploaded: usize,
}

pub async fn push(access: &Access, arguments: Push) -> Result<(), Problem> {
    let Push {
        cache,
        results,
        name,
        forget: forgotten,
        json,
    } = arguments;
    if let Some(name) = forgotten {
        return forget(access, &cache, &name).await;
    }
    let mut roots = Vec::new();
    for result in &results {
        for path in find_result(result).await? {
            if !roots.contains(&path) {
                roots.push(path);
            }
        }
    }
    let mut paths = closure(&roots).await?;
    let start = StartPush {
        name,
        roots,
        paths: paths.iter().map(|(path, _)| path.clone()).collect(),
    };
    let address = endpoint(&["caches", &cache, "pushes"], &[]);
    let started = access.api()?;
    let started = started.ask(Method::POST, &address, Some(&start)).await;
    let StartedPush { id, missing } =
        started.map_err(Problem::about(format!("The cache {cache}")))?;

    let missing: HashSet<StorePath> = missing.into_iter().collect();
    paths.retain(|(path, _)| missing.contains(path));
    let uploaded = paths.len();
    let destination = endpoint(&["cache", &cache], &[]);
    let destination = access.connect(&destination, Patience::Minutes)?;
    let mut arrived = 0;
    upload_closure(&destination, paths, |path| {
        arrived += 1;
        eprintln!(
            "{} of {}: {}",
            number(arrived),
            number(uploaded as u64),
            path.name()
        );
    })
    .await?;

    let address = endpoint(
        &["caches", &cache, "pushes", &id.to_string(), "complete"],
        &[],
    );
    let api = access.connect("api/v1", Patience::Minutes)?;
    api.tell(Method::POST, &address, None::<&()>).await?;
    let pushed = Pushed {
        id,
        cache,
        name: start.name,
        roots: start.roots,
        paths: start.paths.len(),
        uploaded,
    };
    match json {
        true => print_json(&pushed),
        false => print(&describe(&pushed)),
    }
}

fn describe(pushed: &Pushed) -> String {
    let name = pushed.name.as_ref();
    let name = name.map(|name| format!(" as {name}")).unwrap_or_default();
    let new = match pushed.uploaded {
        0 => "everything was there already".into(),
        new => format!("{} new", number(new as u64)),
    };
    let paths = count(pushed.paths as u64, "path");
    format!("Pushed {paths} to {}{name}, {new}.\n", pushed.cache)
}

async fn forget(access: &Access, cache: &str, name: &PushName) -> Result<(), Problem> {
    let address = endpoint(&["caches", cache, "names", name.as_str()], &[]);
    let forgotten = access.api()?;
    let forgotten = forgotten.tell(Method::DELETE, &address, None::<&()>).await;
    forgotten.map_err(Problem::about(format!("A push called {name} in {cache}")))?;
    print(&format!(
        "Forgot {name}. Clean-up may now remove what was pushed to {cache} with that name.\n"
    ))
}
