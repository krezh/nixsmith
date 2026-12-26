use nixsmith_store::{BuildTimes, Database, Error};

use crate::metrics_text::MetricsText;

/// What the database knows is the same for every replica.
pub async fn collect(database: &Database, max_pods: usize, leads: bool) -> Result<String, Error> {
    let mut text = MetricsText::default();

    let name = "nixsmith_build_info";
    text.describe(name, "gauge", "The version of this server.");
    text.value(name, &[("version", env!("CARGO_PKG_VERSION"))], 1);

    let name = "nixsmith_leader";
    let help = "Whether this server is the one that runs the builds.";
    text.describe(name, "gauge", help);
    text.value(name, &[], u8::from(leads));

    let name = "nixsmith_builds";
    text.describe(name, "gauge", "Builds that have not ended.");
    for (state, builds) in database.count_builds().await? {
        text.value(name, &[("state", &state)], builds);
    }

    let name = "nixsmith_steps";
    let help = "Parts of builds that have not ended. Those that are ready wait for a pod.";
    text.describe(name, "gauge", help);
    for (state, steps) in database.count_steps().await? {
        text.value(name, &[("state", &state)], steps);
    }

    let name = "nixsmith_pods";
    text.describe(name, "gauge", "Pods that evaluate or build.");
    for (kind, pods) in database.count_pods().await? {
        text.value(name, &[("kind", &kind)], pods);
    }

    let name = "nixsmith_pods_limit";
    let help = "How many pods may exist at the same time.";
    text.describe(name, "gauge", help);
    text.value(name, &[], max_pods);

    let name = "nixsmith_ended_pods_total";
    text.describe(name, "counter", "Pods that ended.");
    for (kind, state, pods) in database.ended_pods().await? {
        text.value(name, &[("kind", &kind), ("state", &state)], pods);
    }

    let name = "nixsmith_cache_size_bytes";
    let help = "Size of the compressed results in a cache.";
    text.describe(name, "gauge", help);
    let mut sizes: Vec<_> = database.cache_sizes().await?.into_iter().collect();
    sizes.sort_by(|(a, _), (b, _)| a.0.cmp(&b.0));
    for (cache, size) in sizes {
        text.value(name, &[("cache", &cache.0)], size);
    }

    add_build_times(&mut text, &database.build_times().await?);
    Ok(text.finish())
}

fn add_build_times(text: &mut MetricsText, times: &[BuildTimes]) {
    let name = "nixsmith_build_duration_seconds";
    let help = "How long builds took that ended, with the time they waited.";
    text.describe(name, "histogram", help);
    for time in times {
        let labels = [("repo", time.repo.as_str()), ("state", &time.state)];
        let is_last = time.up_to.is_infinite();
        let up_to = if is_last {
            "+Inf".into()
        } else {
            time.up_to.to_string()
        };
        let [repo, state] = labels;
        let bucket = [repo, state, ("le", &up_to)];
        text.value(&format!("{name}_bucket"), &bucket, time.builds);
        if is_last {
            text.value(&format!("{name}_sum"), &labels, time.seconds);
            text.value(&format!("{name}_count"), &labels, time.builds);
        }
    }
}
