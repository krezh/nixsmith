use nixsmith_core::views::{BuildState, BuildSummary, OutputCounts, Progress, WaitsFor};

use super::*;

fn output(attribute: &str, state: WorkState, log: Option<&str>) -> OutputDetails {
    OutputDetails {
        attribute: attribute.into(),
        system: None,
        state,
        reason: None,
        was_in_cache: false,
        derivation: log.map(Into::into),
        failed_derivation: None,
        progress: Progress::default(),
        waits_for: WaitsFor::default(),
    }
}

fn build(outputs: Vec<OutputDetails>) -> BuildDetails {
    BuildDetails {
        build: BuildSummary {
            id: 1,
            repo: "nixos-config".into(),
            commit: "a".repeat(40),
            title: None,
            refs: vec![],
            started_by: None,
            state: BuildState::Building,
            reason: None,
            started_at: 0,
            finished_at: None,
            outputs: OutputCounts::default(),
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
fn an_output_can_be_called_by_its_short_name() {
    let details = build(vec![
        output("nixosConfigurations.mars", WorkState::Building, Some("t")),
        output("packages.x86_64-linux.tool", WorkState::Building, Some("p")),
        output("checks.x86_64-linux.tool", WorkState::Building, Some("c")),
        output("checks.x86_64-linux.bad", WorkState::Waiting, None),
    ]);
    let choose = |wanted| choose_log(&details, Some(wanted));
    assert_eq!(choose("mars").unwrap(), "t");
    assert_eq!(choose("checks.x86_64-linux.tool").unwrap(), "c");
    assert_eq!(choose("evaluation").unwrap(), "evaluation");
    let derivation = format!("{}-x.drv", "0".repeat(32));
    let full = format!("/nix/store/{derivation}");
    assert_eq!(choose(&full).unwrap(), derivation);
    for (wanted, part) in [
        ("tool", "several outputs"),
        ("other", "no output called other"),
        ("bad", "could not be evaluated"),
    ] {
        let problem = choose(wanted).unwrap_err().to_string();
        assert!(problem.contains(part), "{problem}");
    }
}

#[test]
fn without_a_choice_the_log_says_what_failed() {
    let mut failed = output("checks.x.b", WorkState::DependencyFailed, Some("b"));
    failed.failed_derivation = Some("library".into());
    let fine = output("checks.x.a", WorkState::Succeeded, Some("a"));
    let unread = output("checks.x.c", WorkState::Failed, None);
    let choose = |outputs| choose_log(&build(outputs), None);
    let all = vec![fine.clone(), unread.clone(), failed];
    assert_eq!(choose(all).unwrap(), "library");
    assert_eq!(choose(vec![fine.clone(), unread]).unwrap(), "evaluation");
    assert_eq!(choose(vec![]).unwrap(), "evaluation");
    let problem = choose(vec![fine]).unwrap_err().to_string();
    assert_eq!(problem, "which log? evaluation, or one of: checks.x.a");
}
