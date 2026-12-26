use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nixsmith_core::MemoryReport;
use nixsmith_worker::Server;
use tokio::time::{Instant, sleep};
use tracing::{info, warn};

const CGROUPS: &str = "/sys/fs/cgroup";
/// Compilers can take hundreds of megabytes more within a second.
const CHECK: Duration = Duration::from_millis(500);
/// Nodes answer within about a second, and the next request may be for less.
const ASK_AGAIN: Duration = Duration::from_secs(3);
/// How often the web UI gets a new number.
const REPORT: Duration = Duration::from_secs(15);

/// Asks for more memory before the builds run out of it. The limit of the running pod then grows,
/// if its node has room. Never ends.
pub async fn watch_memory(server: &Server, max: u64) {
    let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let cgroup = own_cgroup(&cgroup);
    let mut known = None;
    let mut asked: Option<Instant> = None;
    let mut reported: Option<Instant> = None;
    loop {
        sleep(CHECK).await;
        let Usage { used, limit } = match Usage::read(&cgroup) {
            Ok(Some(usage)) => usage,
            Ok(None) => return std::future::pending().await,
            Err(error) => {
                warn!(%error, "cannot see how much memory is used, so it stays the same");
                return std::future::pending().await;
            }
        };
        let has_grown = known.is_some_and(|known| limit > known);
        if has_grown {
            info!(limit, "the pod has more memory");
            asked = None;
        }
        known = Some(limit);
        let may_ask = asked.is_none_or(|asked| asked.elapsed() >= ASK_AGAIN);
        let needs_more = may_ask && needs_more(used, limit, max);
        let is_due = reported.is_none_or(|reported| reported.elapsed() >= REPORT);
        if !needs_more && !has_grown && !is_due {
            continue;
        }
        reported = Some(Instant::now());
        if needs_more {
            if asked.is_none() {
                info!(used, limit, "asking for more memory");
            }
            asked = Some(Instant::now());
        }
        let report = MemoryReport {
            limit,
            used,
            needs_more,
        };
        if let Err(error) = server.report_memory(report).await {
            warn!(%error, "could not report the memory");
        }
    }
}

/// Most containers see their own cgroup as the root, but privileged ones see those of the node.
fn own_cgroup(membership: &str) -> PathBuf {
    let path = membership
        .lines()
        .find_map(|line| line.strip_prefix("0::/"));
    Path::new(CGROUPS).join(path.unwrap_or_default())
}

fn needs_more(used: u64, limit: u64, max: u64) -> bool {
    limit < max && used >= limit / 4 * 3
}

#[derive(Debug, PartialEq, Eq)]
struct Usage {
    used: u64,
    limit: u64,
}

impl Usage {
    /// Nothing if there is no limit.
    fn read(cgroup: &Path) -> io::Result<Option<Self>> {
        let read = |name: &str| std::fs::read_to_string(cgroup.join(name));
        let Ok(limit) = read("memory.max")?.trim().parse() else {
            return Ok(None);
        };
        let current: u64 = read("memory.current")?.trim().parse().unwrap_or_default();
        Ok(Some(Self {
            used: current.saturating_sub(file_cache(&read("memory.stat")?)),
            limit,
        }))
    }
}

/// Contents of files, which the kernel drops when it needs the memory. They fill up every pod
/// sooner or later.
fn file_cache(statistics: &str) -> u64 {
    let lines = statistics.lines().filter_map(|line| line.split_once(' '));
    let cache = lines.filter(|(name, _)| matches!(*name, "active_file" | "inactive_file"));
    cache
        .filter_map(|(_, bytes)| bytes.parse::<u64>().ok())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cgroup_is_found_in_every_kind_of_container() {
        assert_eq!(own_cgroup("0::/\n"), Path::new("/sys/fs/cgroup/"));
        let privileged = own_cgroup("0::/kubepods.slice/pod1/worker\n");
        assert_eq!(
            privileged,
            Path::new("/sys/fs/cgroup/kubepods.slice/pod1/worker")
        );
    }

    #[test]
    fn contents_of_files_do_not_count() {
        let statistics = "anon 500\nfile 330\nactive_file 200\ninactive_file 100\nshmem 30\n";
        assert_eq!(file_cache(statistics), 300);
    }

    #[test]
    fn more_is_needed_from_three_quarters_on() {
        assert!(!needs_more(299, 400, 800));
        assert!(needs_more(300, 400, 800));
        assert!(!needs_more(800, 800, 800));
    }
}
