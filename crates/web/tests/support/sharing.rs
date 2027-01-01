//! A build of which several outputs need the same things.

use nixsmith_core::views::{
    BuildDetails, BuildState, DerivationDetails, Progress, SharedDerivation, WaitsFor, WorkState,
};

use super::sample::{self, BUILD, now};
use super::world::{Log, World};

const NAMES: [&str; 20] = [
    "linux-cachyos-7.4.0",
    "mesa-26.3.1",
    "systemd-259.1",
    "qt6-qtbase-6.11.2",
    "pipewire-1.8.0",
    "gamescope-3.17.0",
    "networkmanager-1.56",
    "xwayland-26.1",
    "bluez-5.88",
    "qt6-qtdeclarative-6.11.2",
    "wireplumber-0.6.1",
    "polkit-128",
    "glibc-locales-2.43",
    "zlib-ng-2.3.2",
    "openssl-3.6.1",
    "curl-8.19.0",
    "llvm-22.1.0",
    "libdrm-2.4.131",
    "wayland-1.25.0",
    "pcre2-10.47",
];

/// Three are being built, nine wait and eight are built.
pub fn sharing() -> World {
    let mut world = sample::named("one");
    let details = world.details.get_mut(&BUILD).unwrap();
    // `mars`, `laptop`, `installer` and `venus`.
    for output in &mut details.outputs[1..5] {
        output.state = WorkState::Waiting;
        output.was_in_cache = false;
        output.progress = Progress::default();
    }
    let states = (0..NAMES.len()).map(|index| match index {
        0..3 => WorkState::Building,
        3..12 => WorkState::Waiting,
        _ => WorkState::Succeeded,
    });
    let shared = NAMES.iter().zip(states).zip(0..);
    details.shared_derivations = shared
        .map(|((name, state), index)| SharedDerivation {
            details: derivation(name, state, index),
            needed_by: match index % 3 {
                0 => vec![1, 2],
                1 => vec![1, 2, 4],
                _ => vec![1, 2, 3, 4],
            },
        })
        .collect();
    count(details);
    for name in &NAMES[..3] {
        world.logs.insert(path(name), log(name));
    }
    world
}

/// One of them is built, and the one that waits longest is started.
pub fn go_on(world: &mut World, built: &str) {
    let details = world.details.get_mut(&BUILD).unwrap();
    set(details, built, WorkState::Succeeded);
    let mut waiting = details.shared_derivations.iter();
    let next = waiting.find(|shared| shared.details.state == WorkState::Waiting);
    if let Some(next) = next.map(|next| next.details.name.clone()) {
        set(details, &next, WorkState::Building);
        world.logs.insert(path(&next), log(&next));
    }
    count(world.details.get_mut(&BUILD).unwrap());
}

/// One of them failed, so the systems and two others are not built.
pub fn broken() -> World {
    let mut world = sharing();
    let details = world.details.get_mut(&BUILD).unwrap();
    for name in NAMES {
        let state = match name {
            "mesa-26.3.1" => WorkState::Failed,
            "gamescope-3.17.0" | "xwayland-26.1" => WorkState::DependencyFailed,
            _ => WorkState::Succeeded,
        };
        set(details, name, state);
    }
    for output in &mut details.outputs[1..5] {
        output.state = WorkState::DependencyFailed;
        output.failed_derivation = Some(path("mesa-26.3.1"));
    }
    details.build.state = BuildState::Failed;
    details.build.finished_at = Some(now());
    count(details);
    let text = "si_pipe.c:1184:9: error: implicit declaration of function\n";
    world.logs.insert(path("mesa-26.3.1"), Log::new(text, true));
    world
}

pub fn path(name: &str) -> String {
    format!("{}-{name}.drv", "7".repeat(32))
}

fn log(name: &str) -> Log {
    let lines = (1..40).map(|index| format!("[{index}/1874] Compiling {name}/{index}.c\n"));
    Log::new(lines.collect::<String>(), false)
}

fn derivation(name: &str, state: WorkState, index: i64) -> DerivationDetails {
    let has_started = state != WorkState::Waiting;
    DerivationDetails {
        derivation: path(name),
        name: name.into(),
        state,
        node: None,
        started_at: has_started.then(|| now() - 400 + index * 9),
        finished_at: state.is_finished().then(|| now() - 200),
    }
}

fn set(details: &mut BuildDetails, name: &str, state: WorkState) {
    let mut all = details.shared_derivations.iter_mut();
    let found = all.find(|shared| shared.details.name == name).unwrap();
    found.details = derivation(name, state, 1);
}

/// Everything that follows from the states.
fn count(details: &mut BuildDetails) {
    let all = &details.shared_derivations;
    let those = |is_wanted: fn(WorkState) -> bool| {
        let all = all.iter().map(|shared| &shared.details);
        all.filter(move |shared| is_wanted(shared.state))
    };
    let building = those(|state| state == WorkState::Building);
    let failed = those(|s| matches!(s, WorkState::Failed | WorkState::DependencyFailed));
    let missing = || those(|s| matches!(s, WorkState::Waiting | WorkState::Building));
    details.shared = Progress {
        total: all.len() as u64,
        succeeded: those(|state| state == WorkState::Succeeded).count() as u64,
        failed: failed.count() as u64,
        building: building.map(|shared| shared.name.clone()).collect(),
        period: nixsmith_core::views::Period {
            started_at: Some(now() - 720),
            finished_at: (missing().count() == 0).then(now),
        },
        ..Progress::default()
    };
    let waits_for = WaitsFor {
        first: missing()
            .take(3)
            .map(|shared| shared.derivation.clone())
            .collect(),
        total: missing().count() as u64,
    };
    for output in &mut details.outputs[1..5] {
        output.waits_for = waits_for.clone();
    }
}
