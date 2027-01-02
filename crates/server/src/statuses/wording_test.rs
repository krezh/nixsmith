use nixsmith_core::views::OutputCounts;

use super::*;

const URL: &str = "https://nixsmith.example";

fn build(state: BuildState, total: u64, failed: u64) -> BuildSummary {
    BuildSummary {
        id: 7,
        repo: "flake".into(),
        commit: "a".repeat(40),
        title: None,
        refs: vec![],
        started_by: None,
        state,
        reason: None,
        started_at: 0,
        finished_at: None,
        outputs: OutputCounts {
            total,
            failed,
            ..OutputCounts::default()
        },
        warnings: 0,
    }
}

fn output(attribute: &str, state: WorkState, reason: Option<&str>) -> OutputResult {
    OutputResult {
        attribute: attribute.into(),
        state,
        reason: reason.map(Into::into),
        has_derivation: true,
    }
}

fn first(attributes: &[&str], total: u64) -> FirstOutputs {
    FirstOutputs {
        first: attributes.iter().map(|a| (*a).into()).collect(),
        total,
    }
}

fn overall_of(build: BuildSummary) -> (StatusState, String) {
    let result = CommitResult {
        build,
        outputs: vec![],
        to_build: None,
        built: FirstOutputs::default(),
        sent: vec![],
    };
    let [status] = wanted(&result, URL).try_into().unwrap();
    assert_eq!(status.context(), "nixsmith");
    assert_eq!(status.url, format!("{URL}/builds/7"));
    (status.state, status.description)
}

#[test]
fn every_state_of_a_build_has_a_status() {
    let with_reason = |state, reason: &str| BuildSummary {
        reason: Some(reason.into()),
        ..build(state, 0, 0)
    };
    for (build, state, text) in [
        (
            build(BuildState::Queued, 0, 0),
            StatusState::Pending,
            "Waiting for a free pod",
        ),
        (
            build(BuildState::Evaluating, 0, 0),
            StatusState::Pending,
            "Evaluating the flake",
        ),
        // Says nothing about how many are built already.
        (
            build(BuildState::Building, 43, 1),
            StatusState::Pending,
            "Building 43 outputs",
        ),
        (
            build(BuildState::Succeeded, 43, 0),
            StatusState::Success,
            "43 outputs",
        ),
        (
            with_reason(BuildState::Failed, "the flake has no outputs\nmore"),
            StatusState::Failure,
            "The flake has no outputs",
        ),
        (
            with_reason(BuildState::Cancelled, "Cancelled by alex"),
            StatusState::Error,
            "Cancelled by alex",
        ),
        (
            with_reason(BuildState::Cancelled, "a newer commit replaced this one"),
            StatusState::Error,
            "Cancelled: a newer commit replaced this one",
        ),
        (
            with_reason(BuildState::NotAllowed, "The author is not part of the team"),
            StatusState::Error,
            "Not built: The author is not part of the team",
        ),
    ] {
        assert_eq!(overall_of(build), (state, text.into()));
    }
}

#[test]
fn failed_outputs_link_to_their_logs() {
    let mut unread = output("checks.x86_64-linux.b", WorkState::Failed, None);
    unread.has_derivation = false;
    let result = CommitResult {
        build: build(BuildState::Failed, 43, 25),
        outputs: vec![
            output(
                "packages.x86_64-linux.\"a b\"",
                WorkState::DependencyFailed,
                Some("glibc failed"),
            ),
            unread,
        ],
        to_build: None,
        built: first(&["nixosConfigurations.mars"], 1),
        sent: vec![],
    };
    let statuses = wanted(&result, URL);
    assert_eq!(
        statuses[0].description,
        "b, a b and 23 more failed, 23 of them not listed here, built mars"
    );
    assert_eq!(
        statuses[1],
        CommitStatus {
            output: Some("packages.x86_64-linux.\"a b\"".into()),
            state: StatusState::Failure,
            description: "Glibc failed".into(),
            url: format!("{URL}/builds/7/logs?output=packages.x86_64-linux.%22a%20b%22"),
        }
    );
    assert_eq!(statuses[2].description, "Failed");
    assert_eq!(statuses[2].url, format!("{URL}/builds/7"));
}

#[test]
fn what_was_built_is_named() {
    let mars = "nixosConfigurations.mars";
    let hello = "packages.x86_64-linux.hello";
    let mut result = CommitResult {
        build: build(BuildState::Building, 45, 0),
        outputs: vec![],
        to_build: None,
        built: FirstOutputs::default(),
        sent: vec![],
    };
    result.build.outputs.in_cache = 43;
    let text = |result: &CommitResult| wanted(result, URL).remove(0).description;
    // The caches are not asked yet.
    assert_eq!(text(&result), "Building 45 outputs");
    result.to_build = Some(first(&[mars, hello], 2));
    let expected = "Building mars and hello, 43 from the cache";
    assert_eq!(text(&result), expected);

    result.build.state = BuildState::Succeeded;
    result.build.finished_at = Some(14 * 60);
    result.built = first(&[mars, hello], 2);
    let expected = "Built mars and hello in 14 min, 43 from the cache";
    assert_eq!(text(&result), expected);
    result.built = FirstOutputs::default();
    result.build.outputs.in_cache = 45;
    assert_eq!(text(&result), "45 outputs, all from the cache");

    result.build.state = BuildState::Failed;
    result.build.outputs.failed = 1;
    result.build.outputs.in_cache = 43;
    result.built = first(&[mars], 1);
    let reason = "builder failed with exit code 2.\nLast 2 log lines:\n> x.c:1: error: no\n> end";
    result.outputs = vec![output(hello, WorkState::Failed, Some(reason))];
    let expected = "hello failed, built mars, 43 from the cache";
    assert_eq!(text(&result), expected);
    assert_eq!(wanted(&result, URL)[1].description, "x.c:1: error: no");
}

#[test]
fn outputs_that_failed_before_are_updated() {
    let sent = status(Some("gone"), StatusState::Failure, "Failed", URL.into());
    let result = |state, output_state| CommitResult {
        build: build(state, 2, 0),
        outputs: vec![output("known", output_state, None)],
        to_build: None,
        built: FirstOutputs::default(),
        sent: vec![sent.clone()],
    };
    for (state, output_state, known, gone) in [
        (
            BuildState::Building,
            WorkState::Waiting,
            StatusState::Pending,
            StatusState::Pending,
        ),
        (
            BuildState::Succeeded,
            WorkState::Succeeded,
            StatusState::Success,
            StatusState::Success,
        ),
        (
            BuildState::Cancelled,
            WorkState::Cancelled,
            StatusState::Error,
            StatusState::Error,
        ),
    ] {
        let statuses = wanted(&result(state, output_state), URL);
        let states: Vec<_> = statuses[1..].iter().map(|status| status.state).collect();
        assert_eq!(states, [known, gone]);
    }
}

#[test]
fn a_long_text_is_cut() {
    let long = "ä".repeat(MAX_DESCRIPTION + 1);
    let cut = status(None, StatusState::Failure, &long, URL.into()).description;
    assert_eq!(cut.chars().count(), MAX_DESCRIPTION);
    assert!(cut.ends_with("ä…"));
}
