use nixsmith_core::views::{BuildSummary, OutputCounts, Progress, WaitsFor};

use super::*;

fn output(attribute: &str, state: WorkState) -> OutputDetails {
    OutputDetails {
        attribute: attribute.into(),
        system: None,
        state,
        reason: None,
        was_in_cache: false,
        derivation: None,
        failed_derivation: None,
        progress: Progress::default(),
        waits_for: WaitsFor::default(),
    }
}

fn details(state: BuildState, outputs: Vec<OutputDetails>) -> BuildDetails {
    BuildDetails {
        build: BuildSummary {
            id: 7,
            repo: "nixos-config".into(),
            commit: "a41f09c5be77202b1f6b2d3e01c4aa93ad1f8b88".into(),
            title: Some("Update \u{1b}[31minputs".into()),
            refs: vec![],
            started_by: Some("alex".into()),
            state,
            reason: None,
            started_at: 0,
            finished_at: Some(60),
            outputs: OutputCounts {
                total: outputs.len() as u64,
                succeeded: 1,
                failed: 1,
                ..OutputCounts::default()
            },
            warnings: 0,
        },
        evaluation: None,
        warnings: Vec::new(),
        shared: Progress::default(),
        shared_derivations: Vec::new(),
        derivations_in_caches: None,
        outputs,
    }
}

#[test]
fn what_failed_comes_last() {
    let mut failed = output("checks.x86_64-linux.treefmt", WorkState::Failed);
    failed.reason = Some("it is not formatted\nmore".into());
    let mut done = output("nixosConfigurations.mars", WorkState::Succeeded);
    done.was_in_cache = true;
    let details = details(BuildState::Failed, vec![failed, done]);
    let text = describe(&details, "https://ci.example.org", 0);
    let expected = "Update inputs\n\
        nixos-config a41f09c, started by alex. 1 of 2 outputs failed, after 1 min\n\
        https://ci.example.org/builds/7\n\n\
        Built   mars     NixOS system  from the cache\n\
        Failed  treefmt  Check         It is not formatted\n";
    assert_eq!(text, expected);
}

#[test]
fn a_flake_that_cannot_be_read_says_why() {
    let mut details = details(BuildState::Failed, vec![]);
    details.build.reason = Some("error: syntax error\n  at flake.nix\n".into());
    let text = describe(&details, "https://ci.example.org", 0);
    assert!(text.contains("Failed after 1 min\n"), "{text}");
    let end = "\n\nerror: syntax error\n  at flake.nix\n";
    assert!(text.ends_with(end), "{text}");
}
