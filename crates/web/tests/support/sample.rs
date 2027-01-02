//! Made-up content with every state the web UI can show.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use nixsmith_core::views::{
    Activity, BuildBar, BuildDetails, BuildRef, BuildState, BuildSummary, CacheDetails,
    DerivationDetails, Me, OutputCounts, OutputDetails, Period, PodDetails, Progress, PushedName,
    RefKind, RepoList, RepoProblem, RepoSummary, WaitsFor, Warning, WorkState,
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
pub const GAMESCOPE: &str = "33333333333333333333333333333333-gamescope-3.16.9.drv";
pub const HELLO: &str = "33333333333333333333333333333333-hello-2.12.drv";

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
        "evaluating" => evaluating(),
        "one" => one_system(),
        "busy" => busy(),
        "downloading" => downloading(),
        "cached" => cached(),
        "warnings" => warned(),
        "sharing" => super::sharing::sharing(),
        "unshared" => super::sharing::broken(),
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

pub fn now() -> i64 {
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
            (
                GAMESCOPE.into(),
                Log::new("Running phase: buildPhase\n", false),
            ),
            (HELLO.into(), Log::new("checking for GNU hello\n", true)),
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

fn evaluating() -> World {
    let mut world = empty();
    let details = world.details.get_mut(&BUILD).unwrap();
    details.build.state = BuildState::Evaluating;
    details.build.started_at = now() - 72;
    details.build.finished_at = None;
    details.evaluation = Some(Period {
        started_at: Some(now() - 72),
        finished_at: None,
    });
    let text = "copying 41 inputs from the cache\nevaluating nixosConfigurations.mars\n";
    world
        .logs
        .insert("evaluation".into(), Log::new(text, false));
    world
}

/// Nothing has failed, and only one system is being built.
fn one_system() -> World {
    let mut world = full();
    let details = world.details.get_mut(&BUILD).unwrap();
    for output in &mut details.outputs {
        if matches!(output.state, WorkState::Failed | WorkState::Waiting) {
            output.state = WorkState::Succeeded;
            output.was_in_cache = true;
            output.reason = None;
            output.failed_derivation = None;
        }
    }
    let laptop = &mut details.outputs[2];
    laptop.state = WorkState::Waiting;
    laptop.progress = Progress::default();
    details.build.outputs = outputs(43, 41, 25, 0);
    world
}

/// Several systems and packages at once.
fn busy() -> World {
    let mut world = full();
    let details = world.details.get_mut(&BUILD).unwrap();
    let [first, second] = [
        details.outputs[1].progress.clone(),
        details.outputs[2].progress.clone(),
    ];
    for (index, progress) in [(3, first), (4, second)] {
        details.outputs[index].state = WorkState::Building;
        details.outputs[index].progress = progress;
    }
    for name in ["hello", "figlet", "tmux"] {
        build_package(&mut world, name);
    }
    world
}

/// A system and a package whose pods still get what they need, and a system whose pod builds
/// something else for it first.
fn downloading() -> World {
    let mut world = busy();
    let details = world.details.get_mut(&BUILD).unwrap();
    for output in &mut details.outputs {
        let name = output.attribute.rsplit('.').next().unwrap();
        if matches!(name, "mars" | "laptop" | "figlet") {
            output.state = WorkState::Waiting;
        }
        if matches!(name, "laptop" | "figlet") {
            output.progress = Progress {
                total: output.progress.total,
                pods: vec![pod("worker-1", 97, (0.4, 8), 0)],
                ..Progress::default()
            };
        }
        if matches!(name, "installer" | "tmux") {
            output.state = WorkState::Waiting;
            output.progress = Progress {
                total: output.progress.total,
                ..Progress::default()
            };
        }
    }
    world
}

/// Starts to build one that was built already.
pub fn build_package(world: &mut World, name: &str) {
    let details = world.details.get_mut(&BUILD).unwrap();
    let mut outputs = details.outputs.iter_mut();
    let attribute = format!("packages.x86_64-linux.{name}");
    let output = outputs
        .find(|output| output.attribute == attribute)
        .unwrap();
    let path = output.derivation.clone().unwrap();
    output.state = WorkState::Building;
    output.progress = running(1, 0, &[&path], pod("worker-1", 72, (0.4, 8), 0));
    let log = Log::new(
        format!("Running phase: buildPhase\nbuilding {name}\n"),
        false,
    );
    world.logs.insert(path, log);
}

/// Everything was in a cache already.
fn cached() -> World {
    let mut world = one_system();
    let details = world.details.get_mut(&BUILD).unwrap();
    for output in &mut details.outputs {
        output.state = WorkState::Succeeded;
        output.was_in_cache = true;
        output.progress = Progress::default();
    }
    details.shared = Progress::default();
    details.build.state = BuildState::Succeeded;
    details.build.outputs = outputs(43, 43, 43, 0);
    details.build.finished_at = Some(now());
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

/// The flake still uses old names.
fn warned() -> World {
    let mut world = finished();
    let warnings = [
        (
            "'fonts.mono' has been renamed to/replaced by 'fonts.monospace'",
            5,
        ),
        (
            "'system' has been renamed to/replaced by 'stdenv.hostPlatform.system'",
            1400,
        ),
        (
            "The option `services.xserver.displayManager.gdm.enable' defined in \
             `/nix/store/00000000000000000000000000000000-source/modules/desktop/login.nix' has \
             been renamed to `services.displayManager.gdm.enable'.",
            3,
        ),
        ("'mesa.drivers' is deprecated, use 'mesa' instead", 2),
        (
            "laptop: system.stateVersion is not set, defaulting to 27.05",
            1,
        ),
    ];
    let warnings = warnings.map(|(text, times)| Warning {
        text: text.into(),
        times,
    });
    let details = world.details.get_mut(&BUILD).unwrap();
    details.warnings = warnings.into();
    details.build.warnings = 5;
    let build = details.build.clone();
    world.builds[0] = build;
    world.builds[4].warnings = 1;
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
            for step in &mut output.progress.steps {
                step.state = WorkState::Succeeded;
                step.finished_at.get_or_insert(now());
            }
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
        warnings: 0,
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

/// Its `.drv` file, with a made-up version.
fn recipe(attribute: &str) -> String {
    let name = attribute.rsplit('.').next().unwrap();
    let name = match attribute.split('.').next().unwrap() {
        "nixosConfigurations" => format!("nixos-system-{name}-26.11.20261215.a1b2c3d"),
        "packages" if name == "hello" => "hello-2.12".into(),
        "packages" => format!("{name}-1.{}", name.len()),
        _ => name.into(),
    };
    format!("{}-{name}.drv", "3".repeat(32))
}

fn step(path: &str, state: WorkState, started: i64) -> DerivationDetails {
    let is_known = state != WorkState::Waiting;
    DerivationDetails {
        derivation: path.into(),
        name: path[33..].trim_end_matches(".drv").into(),
        state,
        node: is_known.then(|| "worker-2".into()),
        started_at: is_known.then(|| now() - started),
        finished_at: (state == WorkState::Succeeded).then(|| now() - started + MINUTE),
    }
}

fn path(digit: &str, name: &str) -> String {
    format!("{}-{name}.drv", digit.repeat(32))
}

fn running(total: u64, succeeded: u64, paths: &[&str], pod: PodDetails) -> Progress {
    let steps = paths.iter().zip(1..);
    let steps = steps.map(|(path, index)| step(path, WorkState::Building, 72 / index));
    let steps: Vec<DerivationDetails> = steps.collect();
    Progress {
        total,
        succeeded,
        building: steps.iter().map(|step| step.name.clone()).collect(),
        steps,
        period: Period {
            started_at: Some(pod.started_at),
            finished_at: None,
        },
        pods: vec![pod],
        ..Progress::default()
    }
}

/// What was built for `mars` before the kernel.
fn earlier() -> Vec<DerivationDetails> {
    vec![
        step(
            &path("6", "glibc-locales-2.42"),
            WorkState::Succeeded,
            42 * MINUTE,
        ),
        step(
            &path("5", "systemd-259.1"),
            WorkState::Succeeded,
            41 * MINUTE,
        ),
        step(
            &path("4", "firmware-20261215"),
            WorkState::Succeeded,
            40 * MINUTE,
        ),
    ]
}

fn output(attribute: &str, state: WorkState) -> OutputDetails {
    OutputDetails {
        attribute: attribute.into(),
        system: Some("x86_64-linux".into()),
        state,
        reason: None,
        was_in_cache: false,
        derivation: Some(recipe(attribute)),
        failed_derivation: None,
        progress: Progress::default(),
        waits_for: WaitsFor::default(),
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
    let mut mars = output("nixosConfigurations.mars", WorkState::Building);
    let on = pod("worker-2", 41 * MINUTE, (9.2, 16), 2);
    mars.progress = running(361, 352, &[KERNEL, MESA], on);
    mars.progress.steps.splice(0..0, earlier());
    let mut laptop = output("nixosConfigurations.laptop", WorkState::Building);
    let on = PodDetails {
        number: 2,
        previous_problem: Some("the pod was lost with its node".into()),
        ..pod("worker-1", 19 * MINUTE, (2.1, 8), 0)
    };
    laptop.progress = running(314, 81, &[GAMESCOPE], on);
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
        warnings: Vec::new(),
        shared: Progress {
            total: 421,
            succeeded: 421,
            period: period(82 * MINUTE, 15 * MINUTE).unwrap(),
            ..Progress::default()
        },
        shared_derivations: Vec::new(),
        derivations_in_caches: Some(6212),
        outputs,
    }
}

fn derivations() -> Vec<DerivationDetails> {
    use WorkState::{Building, Waiting};
    let mut all = earlier();
    all.extend([
        step(KERNEL, Building, 38 * MINUTE),
        step(MESA, Building, 10 * MINUTE),
        step(&path("7", "linux-cachyos-7.4.0-modules"), Waiting, 0),
        step(&path("8", "initrd-linux-7.4.0"), Waiting, 0),
        step(&path("9", "nixos-system-mars"), Waiting, 0),
    ]);
    all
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
