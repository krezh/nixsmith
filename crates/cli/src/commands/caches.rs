use nixsmith_core::views::CacheDetails;
use nixsmith_core::words;

use crate::access::Access;
use crate::output::{now, print, print_json};
use crate::problem::Problem;
use crate::table::table;

pub async fn caches(access: &Access, json: bool) -> Result<(), Problem> {
    let caches: Vec<CacheDetails> = access.api()?.get("caches").await?;
    if json {
        return print_json(&caches);
    }
    if caches.is_empty() {
        return print("There are no caches that you may see.\n");
    }
    let now = now();
    let texts: Vec<String> = caches.iter().map(|cache| describe(cache, now)).collect();
    print(&texts.join("\n"))
}

fn describe(cache: &CacheDetails, now: i64) -> String {
    let size = words::size(cache.size);
    let size = match &cache.max_size {
        Some(limit) => format!("{size} of {}", words::limit(limit)),
        None => size,
    };
    let access = if cache.public { "public" } else { "private" };
    let mut rows = vec![
        ["Address".into(), cache.url.clone()],
        ["Keys".into(), cache.public_keys.join(" ")],
        ["Size".into(), size],
    ];
    if !cache.is_served {
        let problem = cache.problem.as_deref().map(words::sentence);
        rows.push(["Not served".into(), problem.unwrap_or_default()]);
    }
    for push in &cache.pushed {
        let about = format!(
            "{}, {}, by {}, {}",
            push.name,
            words::size(push.size),
            push.pushed_by,
            words::ago(now - push.pushed_at)
        );
        rows.push(["Pushed".into(), about]);
    }
    let table = table(&rows);
    let lines = table.lines().map(|line| format!("  {line}\n"));
    format!("{}, {access}\n{}", cache.name, lines.collect::<String>())
}
