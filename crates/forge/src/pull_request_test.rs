use serde_json::{Value, json};

use super::*;

fn read(head: Value, state: &str) -> Option<PullRequest> {
    let body = json!({
        "number": 7, "title": "Change it", "state": state, "user": {"login": "alex"},
        "head": head, "base": {"ref": "main", "sha": "b", "repo": {"id": 1}},
    });
    let read: HostPullRequest = serde_json::from_value(body).unwrap();
    read.open()
}

#[test]
fn only_a_branch_of_the_same_repo_is_not_a_fork() {
    for (reference, repo, expected) in [
        ("feature", json!({"id": 1}), false),
        ("feature", json!({"id": 2}), true),
        ("feature", Value::Null, true),
        ("refs/pull/7/head", json!({"id": 1}), true),
    ] {
        let head = json!({"ref": reference, "sha": "a", "repo": repo});
        assert_eq!(read(head, "open").unwrap().is_from_fork, expected);
    }
}

#[test]
fn a_closed_one_and_one_without_contents_are_left_out() {
    let head = |sha: &str| json!({"ref": "feature", "sha": sha, "repo": {"id": 1}});
    assert_eq!(read(head("a"), "closed"), None);
    assert_eq!(read(head(""), "open"), None);
}

#[test]
fn only_known_rights_allow_writing() {
    for (permission, expected) in [
        ("owner", true),
        ("admin", true),
        ("write", true),
        ("read", false),
        ("none", false),
        ("something new", false),
    ] {
        let permission = permission.into();
        assert_eq!(Access { permission }.can_write(), expected);
    }
}
