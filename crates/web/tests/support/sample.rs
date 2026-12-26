//! Made-up content with every state the web UI can show.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use nixsmith_core::views::{
    Activity, BuildBar, BuildDetails, BuildRef, BuildState, BuildSummary, CacheDetails,
    DerivationDetails, Me, OutputCounts, OutputDetails, Period, PodDetails, Progress, PushedName,
    RefKind, RepoList, RepoProblem, RepoSummary, WorkState,
};

use super::world::{Log, World};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const GB: u64 = 1 << 30;

/// The build that is shown in full.
pub const BUILD: i64 = 100;
pub const TREEFMT: &str = "00000000000000000000000000000000-treefmt-check.drv";
pub const KERNEL: &str = "11111111111111111111111111111111-linux-cachyos-7.4.0.drv";
pub const MESA: &str = "22222222222222222222222222222222-mesa-26.3.1.drv";

pub fn named(name: &str) -> World {
    match name {
        "visitor" => visitor(),
        "empty" => empty(),
        "new" => new_repo(),
        "broken" => World {
            is_broken: true,
            ..full()
        },
        "failed" => failed_evaluation(),
        "problems" => problems(),
        "finished" => finished(),
        _ => full(),
    }
}

pub fn alex() -> Me {
    Me {
        name: Some("alex".into()),
        may_act: true,
    }
}

pub fn nobody() -> Me {
    Me {
        name: None,
        may_act: false,
    }
}

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    now.as_secs().cast_signed()
}

pub fn full() -> World {
    let details = details();
    World {
        me: alex(),
        repos: RepoList {
            repos: repos(),
            activity: Some(Activity {
                pods: 2,
                max_pods: 2,
                running_builds: 1,
                waiting_builds: 1,
            }),
        },
        builds: builds(),
        details: BTreeMap::from([(BUILD, details)]),
        derivations: derivations(),
        caches: caches(),
        logs: BTreeMap::from([
            (KERNEL.into(), Log::new(kernel_log(), false)),
            (MESA.into(), Log::default()),
            (TREEFMT.into(), Log::new(TREEFMT_LOG, true)),
            ("evaluation".into(), Log::new("evaluating…\n", true)),
        ]),
        is_broken: false,
        holds_older: false,
    }
}

fn visitor() -> World {
    let mut world = full();
    world.me = nobody();
    world.repos.activity = None;
    world.repos.repos.retain(|repo| repo.public);
    world.caches.retain(|cache| cache.public);
    world
}

fn empty() -> World {
    let mut world = full();
    world.repos.repos.clear();
    world.builds.clear();
    world.caches.clear();
    world.derivations.clear();
    let details = world.details.get_mut(&BUILD).unwrap();
    details.outputs.clear();
    details.shared = Progress::default();
    details.build.state = BuildState::Succeeded;
    details.build.outputs = OutputCounts::default();
    details.build.finished_at = Some(now());
    details.evaluation = period(100, 62);
    world
}

/// Nothing was pushed to it yet.
fn new_repo() -> World {
    let mut world = empty();
    let mut repo = repos().remove(0);
    repo.newest = None;
    repo.history = Vec::new();
    world.repos.repos.push(repo);
    world
}

fn failed_evaluation() -> World {
    let mut world = empty();
    let details = world.details.get_mut(&BUILD).unwrap();
    details.build.state = BuildState::Failed;
    details.build.started_at = now() - 12;
    details.build.reason = Some(
        "error: syntax error, unexpected end of file, expecting '}'
       at /nix/store/…-source/flake.nix:112:1:
          111|   };
          112|
             | ^"
        .into(),
    );
    world
}

fn problems() -> World {
    let mut world = full();
    world.repos.repos[0].problem = Some(RepoProblem {
        message: "The GitHub App does not receive push events. Turn them on under “Permissions & \
                  events” in its settings."
            .into(),
        checked_at: Some(now() - MINUTE),
    });
    let private = &mut world.caches[1];
    private.is_served = false;
    private.problem = Some("the secret private-signing has no key named “untrusted”".into());
    world
}

fn finished() -> World {
    let mut world = full();
    finish(&mut world);
    world
}

/// Everything that was still being built is done.
pub fn finish(world: &mut World) {
    let details = world.details.get_mut(&BUILD).unwrap();
    for output in &mut details.outputs {
        if !output.state.is_finished() {
            output.state = WorkState::Succeeded;
            output.progress.succeeded = output.progress.total;
            output.progress.building.clear();
            output.progress.period = Period {
                started_at: Some(now() - HOUR),
                finished_at: Some(now()),
            };
        }
    }
    details.build.state = BuildState::Failed;
    details.build.outputs.succeeded = 42;
    details.build.finished_at = Some(now());
}

fn period(started: i64, finished: i64) -> Option<Period> {
    Some(Period {
        started_at: Some(now() - started),
        finished_at: Some(now() - finished),
    })
}

fn build(id: i64, state: BuildState, title: &str, commit: &str, times: (i64, i64)) -> BuildSummary {
    let is_running = matches!(
        state,
        BuildState::Queued | BuildState::Evaluating | BuildState::Building
    );
    BuildSummary {
        id,
        repo: "nixos-config".into(),
        commit: format!("{commit}{}", "0".repeat(33)),
        title: Some(title.into()),
        refs: vec![reference(RefKind::Branch, "main", "alex")],
        started_by: None,
        state,
        reason: None,
        started_at: now() - times.0 - times.1,
        finished_at: (!is_running).then(|| now() - times.0),
        outputs: OutputCounts::default(),
    }
}

fn reference(kind: RefKind, name: &str, author: &str) -> BuildRef {
    BuildRef {
        kind,
        name: name.into(),
        author: Some(author.into()),
        is_current: true,
    }
}

fn outputs(total: u64, succeeded: u64, in_cache: u64, failed: u64) -> OutputCounts {
    OutputCounts {
        total,
        succeeded,
        in_cache,
        failed,
        skipped: 0,
    }
}

fn builds() -> Vec<BuildSummary> {
    use BuildState::{Building, Cancelled, Failed, NotAllowed, Queued, Succeeded};
    let mut running = build(
        BUILD,
        Building,
        "Update flake inputs",
        "a41f09c",
        (0, 84 * MINUTE),
    );
    running.outputs = outputs(43, 39, 23, 1);
    let mut waiting = build(99, Queued, "Try the new kernel", "77be012", (0, 5 * MINUTE));
    waiting.refs = vec![reference(RefKind::PullRequest, "218", "alex")];
    let mut stranger = build(
        98,
        NotAllowed,
        "Improve wallpaper module",
        "c0d9e55",
        (HOUR, 0),
    );
    stranger.refs = vec![reference(RefKind::PullRequest, "217", "passer-by")];
    stranger.reason = Some("The author is not part of the team".into());
    let mut failed = build(
        97,
        Failed,
        "Reformat panel",
        "5be7720",
        (3 * HOUR, 31 * MINUTE),
    );
    failed.outputs = outputs(43, 42, 10, 1);
    let mut done = build(
        96,
        Succeeded,
        "Add cowsay",
        "e01c4aa",
        (5 * HOUR, 26 * MINUTE),
    );
    done.outputs = outputs(43, 43, 0, 0);
    let mut replaced = build(
        95,
        Cancelled,
        "Add cowsay",
        "93ad1f8",
        (6 * HOUR, 4 * MINUTE),
    );
    replaced.refs = vec![reference(RefKind::Branch, "cowsay", "alex")];
    replaced.reason = Some("a newer commit replaced this one".into());
    let mut hello = build(94, Succeeded, "Update hello", "1f6b2d3", (DAY, 48 * MINUTE));
    hello.outputs = outputs(42, 42, 0, 0);
    let mut pinned = build(
        93,
        Succeeded,
        "Pin talosctl",
        "b8820ce",
        (2 * DAY, 2 * MINUTE),
    );
    pinned.outputs = outputs(42, 42, 41, 0);
    vec![
        running, waiting, stranger, failed, done, replaced, hello, pinned,
    ]
}

/// 28 bars that look the same every time.
fn history(seed: f64, last: BuildState) -> Vec<BuildBar> {
    let bars = (0..28).map(|index| {
        let x = ((f64::from(index) * 7.3 + seed).sin() * 1e3).abs() % 1.0;
        let state = match index {
            27 => last,
            _ if x > 0.86 => BuildState::Failed,
            _ => BuildState::Succeeded,
        };
        let started_at = now() - 3 * DAY + i64::from(index) * HOUR;
        BuildBar {
            id: i64::from(index),
            state,
            started_at,
            finished_at: Some(started_at + (x * x * 3000.0) as i64),
        }
    });
    bars.collect()
}

fn repos() -> Vec<RepoSummary> {
    use BuildState::{Building, Failed, Succeeded};
    let repo = |name: &str, host: &str, public, seed, newest: BuildSummary| RepoSummary {
        name: name.into(),
        owner: "alex".into(),
        repo: name.into(),
        host: Some(host.into()),
        url: Some(format!("https://git.example.org/alex/{name}")),
        cache: "main".into(),
        public,
        default_branch: Some("main".into()),
        branches: None,
        problem: None,
        history: history(seed, newest.state),
        newest: Some(newest),
    };
    let running = builds().remove(0);
    let mut nixsmith = build(
        80,
        Succeeded,
        "Build steps in pods",
        "0a1b2c3",
        (40 * MINUTE, 9 * MINUTE),
    );
    nixsmith.outputs = outputs(12, 12, 0, 0);
    let mut containers = build(
        70,
        Failed,
        "Bump base image",
        "1a2b3c4",
        (3 * HOUR, 20 * MINUTE),
    );
    containers.outputs = outputs(18, 17, 0, 1);
    let mut tools = build(
        60,
        Succeeded,
        "Add backup check",
        "2a3b4c5",
        (DAY + HOUR, MINUTE),
    );
    tools.outputs = outputs(6, 6, 6, 0);
    assert_eq!(running.state, Building);
    vec![
        repo("nixos-config", "GitHub", true, 1.0, running),
        repo("nixsmith", "Forgejo", false, 4.0, nixsmith),
        repo("containers", "GitHub", true, 9.0, containers),
        repo("homelab-tools", "Forgejo", false, 13.0, tools),
    ]
}

fn pod(node: &str, started: i64, memory: (f64, u64), growths: u32) -> PodDetails {
    PodDetails {
        node: Some(node.into()),
        is_running: true,
        started_at: now() - started,
        memory_limit: Some(memory.1 * GB),
        memory_used: Some((memory.0 * GB as f64) as u64),
        memory_growths: growths,
        number: 1,
        previous_problem: None,
    }
}

fn output(attribute: &str, state: WorkState) -> OutputDetails {
    OutputDetails {
        attribute: attribute.into(),
        system: Some("x86_64-linux".into()),
        state,
        reason: None,
        was_in_cache: false,
        derivation: Some(format!("{}-{attribute}.drv", "3".repeat(32))),
        failed_derivation: None,
        progress: Progress::default(),
    }
}

fn unfinished() -> [OutputDetails; 4] {
    let mut treefmt = output("checks.x86_64-linux.treefmt", WorkState::Failed);
    treefmt.reason = Some("the formatting check found a difference in panel".into());
    treefmt.failed_derivation = Some(TREEFMT.into());
    treefmt.progress = Progress {
        total: 1,
        failed: 1,
        period: period(HOUR + 14, HOUR).unwrap(),
        pods: vec![PodDetails {
            is_running: false,
            ..pod("worker-1", HOUR, (0.2, 8), 0)
        }],
        ..Progress::default()
    };
    let running = |total, succeeded, name: &str, pod: PodDetails| Progress {
        total,
        succeeded,
        building: vec![name.into()],
        period: Period {
            started_at: Some(pod.started_at),
            finished_at: None,
        },
        pods: vec![pod],
        ..Progress::default()
    };
    let mut mars = output("nixosConfigurations.mars", WorkState::Building);
    let on = pod("worker-2", 41 * MINUTE, (9.2, 16), 2);
    mars.progress = running(361, 352, "linux-cachyos-7.4.0", on);
    let mut laptop = output("nixosConfigurations.laptop", WorkState::Building);
    let on = PodDetails {
        number: 2,
        previous_problem: Some("the pod was lost with its node".into()),
        ..pod("worker-1", 19 * MINUTE, (2.1, 8), 0)
    };
    laptop.progress = running(314, 81, "gamescope-3.16.9", on);
    let mut installer = output("nixosConfigurations.installer", WorkState::Waiting);
    installer.progress.total = 38;
    [treefmt, mars, laptop, installer]
}

fn details() -> BuildDetails {
    let mut outputs = unfinished().to_vec();
    let built = [
        ("nixosConfigurations.venus", 43),
        ("packages.x86_64-linux.hello", 31),
        ("packages.x86_64-linux.cowsay", 26),
        ("packages.x86_64-linux.figlet", 18),
        ("packages.x86_64-linux.panel", 12),
        ("packages.x86_64-linux.panel-tracy", 12),
        ("packages.x86_64-linux.tracy", 9),
        ("packages.x86_64-linux.ripgrep", 8),
        ("packages.x86_64-linux.tmux", 6),
        ("packages.x86_64-linux.talosctl", 5),
        ("packages.x86_64-linux.fluxcd", 4),
        ("packages.x86_64-linux.restic", 4),
        ("packages.x86_64-linux.imagemagick", 3),
        ("packages.x86_64-linux.yamlfmt", 2),
        ("devShells.x86_64-linux.default", 2),
    ];
    outputs.extend(built.map(|(attribute, minutes)| {
        let mut output = output(attribute, WorkState::Succeeded);
        output.progress = Progress {
            total: 1,
            succeeded: 1,
            period: period(HOUR, HOUR - minutes * MINUTE).unwrap(),
            ..Progress::default()
        };
        output
    }));
    let cached = "bat btop curl direnv eza fd fzf gh git-cliff helix jq just kubectl lazygit lsd \
                  nil nixfmt ripgrep-all shellcheck starship tealdeer wget yq treefmt-config";
    outputs.extend(cached.split_whitespace().map(|name| {
        let attribute = format!("packages.x86_64-linux.{name}");
        OutputDetails {
            was_in_cache: true,
            ..output(&attribute, WorkState::Succeeded)
        }
    }));
    BuildDetails {
        build: builds().remove(0),
        evaluation: period(84 * MINUTE, 82 * MINUTE),
        shared: Progress {
            total: 421,
            succeeded: 421,
            period: period(82 * MINUTE, 15 * MINUTE).unwrap(),
            ..Progress::default()
        },
        derivations_in_caches: Some(6212),
        outputs,
    }
}

fn derivations() -> Vec<DerivationDetails> {
    let derivation = |path: &str, state, started: i64| DerivationDetails {
        derivation: path.into(),
        name: path[33..].trim_end_matches(".drv").into(),
        state,
        node: (state != WorkState::Waiting).then(|| "worker-2".into()),
        started_at: (state != WorkState::Waiting).then(|| now() - started),
        finished_at: (state == WorkState::Succeeded).then(|| now() - started + MINUTE),
    };
    let path = |digit: &str, name: &str| format!("{}-{name}.drv", digit.repeat(32));
    use WorkState::{Building, Succeeded, Waiting};
    vec![
        derivation(&path("4", "firmware-20261215"), Succeeded, 40 * MINUTE),
        derivation(&path("5", "systemd-259.1"), Succeeded, 41 * MINUTE),
        derivation(&path("6", "glibc-locales-2.42"), Succeeded, 42 * MINUTE),
        derivation(KERNEL, Building, 38 * MINUTE),
        derivation(MESA, Building, 10 * MINUTE),
        derivation(&path("7", "linux-cachyos-7.4.0-modules"), Waiting, 0),
        derivation(&path("8", "initrd-linux-7.4.0"), Waiting, 0),
        derivation(&path("9", "nixos-system-mars"), Waiting, 0),
    ]
}

fn caches() -> Vec<CacheDetails> {
    let cache = |name: &str, public, size, pushed| CacheDetails {
        name: name.into(),
        url: format!("https://ci.example.org/cache/{name}"),
        public,
        public_keys: vec![format!("{name}-1:Vd0…Jk4=")],
        size: size * GB,
        max_size: None,
        max_age: None,
        is_served: true,
        problem: None,
        pushed,
    };
    let pushed = |name: &str, by: &str, time, size| PushedName {
        name: name.into(),
        pushed_by: by.into(),
        pushed_at: now() - time,
        size: size * GB,
    };
    let names = vec![
        pushed("mars", "alex", 2 * HOUR, 41),
        pushed("laptop", "ci", DAY + HOUR, 18),
    ];
    let main = CacheDetails {
        max_size: Some("500Gi".into()),
        max_age: Some("30d".into()),
        ..cache("main", true, 412, names)
    };
    vec![main, cache("private", false, 36, Vec::new())]
}

const TREEFMT_LOG: &str = "Running phase: buildPhase
Check failed: formatting differs in crates/panel/tests/cards.rs
@@ -257,9 +257,7 @@ fn clearing_closes_down_to_the_empty_state()
-    let cards = stage
-        .cards()
-        .collect::<Vec<_>>();
+    let cards = stage.cards().collect::<Vec<_>>();
error: builder failed with exit code 1
";

const FILES: [&str; 11] = [
    "drivers/gpu/drm/amd/display/dc/core/dc_stream.o",
    "fs/btrfs/extent-tree.o",
    "net/ipv6/addrconf.o",
    "drivers/net/wireless/ath/ath12k/mac.o",
    "sound/pci/hda/patch_realtek.o",
    "kernel/sched/ext.o",
    "drivers/usb/host/xhci-ring.o",
    "mm/memcontrol.o",
    "fs/bcachefs/btree_iter.o",
    "drivers/nvme/host/core.o",
    "arch/x86/kvm/vmx/vmx.o",
];

fn kernel_log() -> String {
    let mut log = "Running phase: buildPhase\n".to_owned();
    for index in 0..34 {
        let tool = if index % 7 == 5 { "LD [M] " } else { "CC [M] " };
        log += &format!("  {tool} {}\n", FILES[index * 5 % FILES.len()]);
    }
    log
}
