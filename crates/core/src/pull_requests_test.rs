use super::*;
use PullRequestCheck::{Allowed, IfOnTeam, Refused};
use TrustLevel::{Trusted, Untrusted};

const ALEX: Option<&str> = Some("alex");
const NO_FORKS: PullRequestCheck = Refused("Pull requests from forks are not built");

fn policy() -> PullRequestPolicy {
    PullRequestPolicy {
        enabled: true,
        only_team: true,
        extra_authors: vec!["renovate[bot]".into()],
        forks: false,
    }
}

#[test]
fn by_default_only_the_team_and_only_without_forks() {
    let policy = policy();
    assert_eq!(policy.check(ALEX, false), IfOnTeam(Trusted));
    assert_eq!(policy.check(ALEX, true), NO_FORKS);
    let unknown = policy.check(None, false);
    assert_eq!(unknown, Refused(PullRequestPolicy::NOT_ON_TEAM));
}

#[test]
fn extra_authors_count_as_the_team_but_their_forks_are_still_forks() {
    let mut policy = policy();
    let bot = Some("Renovate[bot]");
    assert_eq!(policy.check(bot, false), Allowed(Trusted));
    assert_eq!(policy.check(bot, true), NO_FORKS);
    policy.forks = true;
    assert_eq!(policy.check(bot, true), Allowed(Untrusted));
}

#[test]
fn each_rule_can_be_loosened_alone() {
    let forks = PullRequestPolicy {
        forks: true,
        ..policy()
    };
    assert_eq!(forks.check(ALEX, true), IfOnTeam(Untrusted));
    assert_eq!(forks.check(ALEX, false), IfOnTeam(Trusted));
    let anyone = PullRequestPolicy {
        only_team: false,
        ..policy()
    };
    assert_eq!(anyone.check(None, false), Allowed(Trusted));
    assert_eq!(anyone.check(ALEX, true), NO_FORKS);
}

#[test]
fn a_fork_is_never_trusted() {
    for only_team in [true, false] {
        let policy = PullRequestPolicy {
            only_team,
            forks: true,
            ..policy()
        };
        for author in [ALEX, None, Some("renovate[bot]")] {
            let check = policy.check(author, true);
            assert!(!matches!(check, Allowed(Trusted) | IfOnTeam(Trusted)));
        }
    }
}

#[test]
fn nothing_is_built_when_it_is_off() {
    let policy = PullRequestPolicy {
        enabled: false,
        only_team: false,
        forks: true,
        ..policy()
    };
    let check = policy.check(Some("renovate[bot]"), false);
    assert_eq!(check, Refused("Pull requests are not built"));
}
