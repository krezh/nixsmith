use super::*;
use crate::views::OutputCounts;

fn build(state: BuildState, total: u64, succeeded: u64, failed: u64) -> BuildSummary {
    let is_running = matches!(
        state,
        BuildState::Queued | BuildState::Evaluating | BuildState::Building
    );
    BuildSummary {
        id: 1,
        repo: "nixos-config".into(),
        commit: "a41f09c5be77202b1f6b2d3e01c4aa93ad1f8b88".into(),
        title: Some("Update flake inputs".into()),
        refs: vec![BuildRef {
            kind: RefKind::Branch,
            name: "main".into(),
            author: Some("alex".into()),
            is_current: true,
        }],
        started_by: None,
        state,
        reason: None,
        started_at: 1000,
        finished_at: (!is_running).then_some(1540),
        outputs: OutputCounts {
            total,
            succeeded,
            failed,
            ..OutputCounts::default()
        },
        warnings: 0,
    }
}

#[test]
fn a_running_build_says_how_far_it_is() {
    let build = build(BuildState::Building, 43, 39, 1);
    let now = 1000 + 84 * 60;
    assert_eq!(outcome(&build), "39 of 43 outputs built, 1 failed");
    assert_eq!(time(&build, now), "1 h 24 min");
    let newest = newest(&build, now);
    assert_eq!(newest, "39 of 43 outputs, started 1 h 24 min ago");
    let summary = summary(&build, now);
    assert_eq!(
        summary,
        "39 of 43 outputs built, 1 failed, running for 1 h 24 min"
    );
}

#[test]
fn a_finished_build_says_what_came_out() {
    let now = 1540 + 40 * 60;
    let done = build(BuildState::Succeeded, 12, 12, 0);
    assert_eq!(newest(&done, now), "12 outputs in 9 min, 40 min ago");
    let mut cached = done;
    cached.outputs.in_cache = 11;
    assert_eq!(outcome(&cached), "12 outputs, 11 from the cache");
    cached.outputs.in_cache = 12;
    let words = newest(&cached, now);
    assert_eq!(words, "12 outputs, all from the cache, 40 min ago");

    let failed = build(BuildState::Failed, 18, 17, 1);
    assert_eq!(newest(&failed, now), "1 of 18 outputs failed, 40 min ago");
    let mut replaced = build(BuildState::Cancelled, 0, 0, 0);
    replaced.reason = Some("a newer commit replaced this one\nmore".into());
    assert_eq!(outcome(&replaced), "A newer commit replaced this one");
}

#[test]
fn the_top_of_a_finished_build() {
    let broken = build(BuildState::Failed, 0, 0, 0);
    assert_eq!(summary(&broken, 0), "Failed after 9 min");
    let partly = build(BuildState::Failed, 18, 17, 1);
    let words = "1 of 18 outputs failed, after 9 min";
    assert_eq!(summary(&partly, 0), words);
    let empty = build(BuildState::Succeeded, 0, 0, 0);
    assert_eq!(summary(&empty, 0), "Nothing to build");
    let mut done = build(BuildState::Succeeded, 12, 12, 0);
    assert_eq!(summary(&done, 0), "Built in 9 min, 12 outputs");
    done.outputs.in_cache = 11;
    let words = "Built in 9 min, 1 output built and 11 from the cache";
    assert_eq!(summary(&done, 0), words);
    done.outputs.in_cache = 12;
    let words = "Nothing had to be built, done in 9 min";
    assert_eq!(summary(&done, 0), words);
}

#[test]
fn titles_can_be_split() {
    for (title, expected) in [
        ("fix(cli): print it", (Some("fix(cli):"), "print it")),
        ("chore: tidy", (Some("chore:"), "tidy")),
        ("feat(api)!: new", (Some("feat(api)!:"), "new")),
        ("fix(a) [b]: c: d", (Some("fix(a) [b]:"), "c: d")),
        ("Update hello", (None, "Update hello")),
        ("größe: x", (Some("größe:"), "x")),
        ("fix(cli", (None, "fix(cli")),
        ("fix: ", (None, "fix: ")),
        (": x", (None, ": x")),
        ("", (None, "")),
    ] {
        assert_eq!(split_title(title), expected, "{title}");
    }
    for (title, expected) in [
        ("Add it (#12)", ("Add it", Some("12"))),
        ("Add it (#x)", ("Add it (#x)", None)),
        ("Add it (#)", ("Add it (#)", None)),
        ("Add it (12)", ("Add it (12)", None)),
    ] {
        assert_eq!(split_number(title), expected);
    }
}

#[test]
fn a_stack_trace_does_not_hide_the_error() {
    for (reason, expected) in [
        ("error: broken\n  at flake.nix:2:1", "Error: broken"),
        (
            "error:\n  … while it runs\n\n  error: broken\n  at x",
            "Error: broken",
        ),
        ("… of a trace\n\n  error: broken", "Error: broken"),
        ("it failed\nerror: something else", "It failed"),
        ("error:", "Error:"),
        ("", ""),
    ] {
        assert_eq!(first_line(reason), expected, "{reason}");
    }
}

#[test]
fn where_a_build_comes_from() {
    let mut build = build(BuildState::Queued, 0, 0, 0);
    assert_eq!(
        (title(&build), short_commit(&build)),
        ("Update flake inputs".into(), "a41f09c")
    );
    assert_eq!(origin(&build), " on main, pushed by alex");
    build.refs[0].kind = RefKind::PullRequest;
    build.refs[0].name = "218".into();
    assert_eq!(from(&build), "PR #218 by alex");
    assert_eq!(origin(&build), " in PR #218 by alex");
    build.refs.clear();
    build.started_by = Some("Robin".into());
    build.title = None;
    assert_eq!(from(&build), "Started by Robin");
    assert_eq!(origin(&build), ", started by Robin");
    assert_eq!(title(&build), "Commit a41f09c");
}
