//! The same checks for every git host: a real Forgejo and Gitea, and a mocked GitHub.

mod support;

use axum::body::Bytes;
use nixsmith_core::{CommitStatus, StatusState};
use nixsmith_forge::{
    Delivery, HostError, PullRequest, PullRequestEvent, Push, RepoRef, WantedWebhook, WebhookKey,
    WebhookSecret, delivery_id, is_signed, read_delivery,
};
use reqwest::StatusCode;
use reqwest::header::HeaderMap;
use support::{Inbox, TestHost, forgejo, github};

fn repo() -> RepoRef {
    RepoRef {
        owner: "nixsmith".into(),
        name: "flake".into(),
    }
}

fn secret(rotation: u32) -> WebhookSecret {
    let key = WebhookKey::new(&"k".repeat(32)).unwrap();
    key.secret("git", "http://git", 1, rotation)
}

fn wanted(address: &str, rotation: u32, known: Option<&str>) -> WantedWebhook {
    WantedWebhook {
        address: address.into(),
        secret: secret(rotation),
        known_id: known.map(Into::into),
        has_secret: known.is_some(),
        pull_requests: false,
    }
}

/// Waits for a push. The very first one of the repo does not count, because it can arrive at any
/// time, also after later ones.
async fn next_push(inbox: &Inbox) -> (String, HeaderMap, Bytes, Push) {
    loop {
        let (path, headers, body) = inbox.receive().await;
        let Delivery::Push(push) = read_delivery(&headers, &body).unwrap() else {
            panic!("not a push")
        };
        if push.before.is_some() {
            return (path, headers, body, push);
        }
    }
}

async fn check(test: &impl TestHost) {
    let host = test.host();
    let (repo, inbox) = (repo(), Inbox::start().await);
    let others = test.webhooks().await;
    let [first, second] = ["/webhooks/one", "/webhooks/two"].map(|path| inbox.address(path));

    // Creating it, and again without knowing about the first.
    let mut id = String::new();
    for _ in 0..2 {
        let new = wanted(&first, 0, None);
        id = host.ensure_webhook(&repo, &new).await.unwrap();
        assert_eq!(test.webhooks().await.len(), others.len() + 1);
    }

    // A push arrives, signed, and its branch and commit are those of `heads`.
    let before = host.heads(&repo).await.unwrap();
    assert_eq!(before.default_branch, "main");
    test.push("main").await;
    let (path, headers, body, push) = next_push(&inbox).await;
    assert_eq!(path, "/webhooks/one");
    assert!(is_signed(&[secret(0)], &headers, &body));
    assert!(!is_signed(&[secret(1)], &headers, &body));
    assert!(delivery_id(&headers).is_some());
    assert!(push.repo.is_same(&repo));
    assert_eq!(
        (push.branch.as_str(), push.default_branch.as_str()),
        ("main", "main")
    );
    assert_eq!(push.before.as_ref(), Some(&before.branches[0].commit));
    let heads = host.heads(&repo).await.unwrap();
    let main = heads.branches.iter().find(|branch| branch.name == "main");
    assert_eq!(push.commit.as_ref(), Some(&main.unwrap().commit));
    assert_eq!(push.author.as_deref(), Some("nixsmith"));

    // Looking up a branch or a commit.
    let commit = host.resolve(&repo, "main").await.unwrap();
    assert_eq!(Some(&commit.id), push.commit.as_ref());
    assert_eq!(
        Some(commit.message.trim()),
        push.message.as_deref().map(str::trim)
    );
    assert!(!commit.message.trim().is_empty());
    assert_eq!(host.resolve(&repo, &commit.id).await.unwrap(), commit);
    let unknown = "f".repeat(40);
    for missing in ["missing", "feature/missing", "../flake", unknown.as_str()] {
        let error = host.resolve(&repo, missing).await.unwrap_err();
        assert!(matches!(error, HostError::NotFound(_)), "{error}");
    }

    // Another address, and whatever someone changed by hand.
    let moved = wanted(&second, 0, Some(&id));
    assert_eq!(host.ensure_webhook(&repo, &moved).await.unwrap(), id);
    test.break_webhook(&id).await;
    assert_eq!(host.ensure_webhook(&repo, &moved).await.unwrap(), id);
    test.push("main").await;
    assert_eq!(next_push(&inbox).await.0, "/webhooks/two");
    assert_eq!(test.webhooks().await.len(), others.len() + 1);

    // Another secret.
    let mut rotated = wanted(&second, 1, Some(&id));
    rotated.has_secret = false;
    let id = host.ensure_webhook(&repo, &rotated).await.unwrap();
    assert_eq!(test.webhooks().await.len(), others.len() + 1);
    test.push("main").await;
    let (_, headers, body, _) = next_push(&inbox).await;
    assert!(is_signed(&[secret(1)], &headers, &body));
    assert!(!is_signed(&[secret(0)], &headers, &body));

    // Deleted by hand.
    host.remove_webhook(&repo, &id).await.unwrap();
    assert_eq!(test.webhooks().await, others);
    let known = wanted(&second, 1, Some(&id));
    let id = host.ensure_webhook(&repo, &known).await.unwrap();
    assert_eq!(test.webhooks().await.len(), others.len() + 1);

    // Removing it, twice. Those of others are still as they were.
    host.remove_webhook(&repo, &id).await.unwrap();
    host.remove_webhook(&repo, &id).await.unwrap();
    assert_eq!(test.webhooks().await, others);

    let missing = RepoRef {
        name: "missing".into(),
        ..repo
    };
    let error = host.heads(&missing).await.unwrap_err();
    assert!(matches!(error, HostError::NotFound(_)), "{error}");
}

/// Waits for an event about a pull request that says this about its newest commit.
async fn next_event(inbox: &Inbox, number: i64, is_open: bool) -> PullRequestEvent {
    loop {
        let (headers, body) = inbox.next().await;
        assert!(is_signed(&[secret(0)], &headers, &body));
        let delivery = read_delivery(&headers, &body).unwrap();
        if let Delivery::PullRequest(event) = delivery
            && (event.number, event.commit.is_some()) == (number, is_open)
        {
            return event;
        }
    }
}

async fn check_pull_requests(test: &impl TestHost) {
    let host = test.host();
    let (repo, inbox) = (repo(), Inbox::start().await);
    let hook = WantedWebhook {
        pull_requests: true,
        ..wanted(&inbox.address("/webhooks/one"), 0, None)
    };
    host.ensure_webhook(&repo, &hook).await.unwrap();
    for (user, expected) in [
        ("nixsmith", true),
        ("outsider", false),
        ("nobody[bot]", false),
    ] {
        let can_write = host.can_write(&repo, user).await.unwrap();
        assert_eq!(can_write, expected, "{user}");
    }
    assert_eq!(host.pull_requests(&repo).await.unwrap(), []);

    // One from a branch of the repo.
    let own = test.open_pull_request().await;
    let event = next_event(&inbox, own, true).await;
    assert!(event.repo.is_same(&repo));
    assert_eq!(event.default_branch, "main");
    let found = host.pull_request(&repo, own).await.unwrap().unwrap();
    assert_eq!(Some(&found.commit), event.commit.as_ref());
    let expected = PullRequest {
        number: own,
        title: "Change it".into(),
        author: Some("nixsmith".into()),
        commit: found.commit.clone(),
        target_branch: "main".into(),
        is_from_fork: false,
    };
    assert_eq!(found, expected);

    // One from a fork.
    let other = test.open_from_fork().await;
    let event = next_event(&inbox, other, true).await;
    let from_fork = host.pull_request(&repo, other).await.unwrap().unwrap();
    assert_eq!(Some(&from_fork.commit), event.commit.as_ref());
    assert_eq!(from_fork.author.as_deref(), Some("outsider"));
    assert!(from_fork.is_from_fork);
    let mut all = host.pull_requests(&repo).await.unwrap();
    all.sort_by_key(|found| found.number);
    assert_eq!(all, [found.clone(), from_fork.clone()]);

    // Which commits are on a branch of the repo.
    let main = host.heads(&repo).await.unwrap().branches;
    let main = main.iter().find(|branch| branch.name == "main").unwrap();
    test.push("main").await;
    for (commit, expected) in [
        (&main.commit, true),
        (&from_fork.commit, false),
        (&found.commit, false),
        (&"e".repeat(40), false),
    ] {
        // The stand-in for GitHub does not know which commits exist.
        if commit.starts_with('e') && host.product() == "GitHub" {
            continue;
        }
        let is_on_main = host.is_on_branch(&repo, "main", commit).await.unwrap();
        assert_eq!(is_on_main, expected, "{commit}");
    }

    test.close(own).await;
    next_event(&inbox, own, false).await;
    assert_eq!(host.pull_request(&repo, own).await.unwrap(), None);
    assert_eq!(host.pull_requests(&repo).await.unwrap(), [from_fork]);
    assert_eq!(host.pull_request(&repo, 999).await.unwrap(), None);
}

async fn check_statuses(test: &impl TestHost) {
    let host = test.host();
    let (repo, inbox) = (repo(), Inbox::start().await);
    let hook = wanted(&inbox.address("/webhooks/one"), 0, None);
    host.ensure_webhook(&repo, &hook).await.unwrap();
    // The commit of a fork is not on any branch of the repo.
    let number = test.open_from_fork().await;
    let from_fork = host.pull_request(&repo, number).await.unwrap().unwrap();
    let on_main = host.resolve(&repo, "main").await.unwrap().id;
    for commit in [on_main, from_fork.commit] {
        let mut expected = Vec::new();
        for (output, states) in [
            (None, [StatusState::Pending, StatusState::Success]),
            (
                Some("a.\"b/c d\""),
                [StatusState::Failure, StatusState::Error],
            ),
        ] {
            let mut status = CommitStatus {
                output: output.map(Into::into),
                state: StatusState::Pending,
                description: "39 “outputs”".into(),
                url: "https://nixsmith.example/builds/1/logs?output=a.%22b%2Fc%20d%22".into(),
            };
            for state in states {
                status.state = state;
                host.set_status(&repo, &commit, &status).await.unwrap();
            }
            let state = status.state.name().into();
            expected.push([status.context(), state, status.description, status.url]);
        }
        assert_eq!(test.statuses(&commit).await, expected);
    }
}

/// What only Forgejo and Gitea have.
async fn check_reviews(test: &forgejo::Server) {
    let (host, repo, inbox) = (test.host(), repo(), Inbox::start().await);
    let address = inbox.address("/webhooks/one");
    let mut hook = wanted(&address, 0, None);
    let id = host.ensure_webhook(&repo, &hook).await.unwrap();
    // Turned on later.
    hook = wanted(&address, 0, Some(&id));
    hook.pull_requests = true;
    assert_eq!(host.ensure_webhook(&repo, &hook).await.unwrap(), id);
    let events = test.webhook_events(&address).await;
    let mut events: Vec<&str> = events
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e.as_str())
        .collect();
    events.sort_unstable();
    assert_eq!(events, ["pull_request", "pull_request_sync", "push"]);

    // The commit is in the repo itself, and so is the pull request, but its author cannot write.
    test.push_for_review().await;
    let [found] = host.pull_requests(&repo).await.unwrap().try_into().unwrap();
    assert_eq!(found.author.as_deref(), Some("outsider"));
    assert!(found.is_from_fork);
    let event = next_event(&inbox, found.number, true).await;
    assert_eq!(event.commit, Some(found.commit));
}

#[tokio::test]
async fn forgejo_works() {
    check(&forgejo::Server::start("forgejo", "webhooks").await).await;
}

#[tokio::test]
async fn gitea_works() {
    check(&forgejo::Server::start("gitea", "webhooks").await).await;
}

#[tokio::test]
async fn github_works() {
    check(&github::Server::start().await).await;
}

#[tokio::test]
async fn pull_requests_of_forgejo_work() {
    check_pull_requests(&forgejo::Server::start("forgejo", "pulls").await).await;
}

#[tokio::test]
async fn pull_requests_of_gitea_work() {
    check_pull_requests(&forgejo::Server::start("gitea", "pulls").await).await;
}

#[tokio::test]
async fn pull_requests_of_github_work() {
    check_pull_requests(&github::Server::start().await).await;
}

#[tokio::test]
async fn a_push_for_review_counts_as_a_fork_on_forgejo() {
    check_reviews(&forgejo::Server::start("forgejo", "reviews").await).await;
}

#[tokio::test]
async fn a_push_for_review_counts_as_a_fork_on_gitea() {
    check_reviews(&forgejo::Server::start("gitea", "reviews").await).await;
}

#[tokio::test]
async fn statuses_of_forgejo_work() {
    check_statuses(&forgejo::Server::start("forgejo", "statuses").await).await;
}

#[tokio::test]
async fn statuses_of_gitea_work() {
    check_statuses(&forgejo::Server::start("gitea", "statuses").await).await;
}

#[tokio::test]
async fn statuses_of_github_work() {
    check_statuses(&github::Server::start().await).await;
}

#[tokio::test]
async fn a_host_can_ask_for_fewer_requests() {
    let server = github::Server::start().await;
    let status = CommitStatus {
        output: None,
        state: StatusState::Success,
        description: "1 output".into(),
        url: "https://nixsmith.example/builds/1".into(),
    };
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    let used_up = |left: &str| {
        vec![
            ("x-ratelimit-remaining", left.to_owned()),
            ("x-ratelimit-reset", (now + 600).to_string()),
        ]
    };
    for (code, headers, expected) in [
        (403, vec![("retry-after", "90".into())], Some(90)),
        (429, vec![], Some(60)),
        (403, used_up("0"), Some(600)),
        (403, used_up("7"), None),
        (500, vec![("retry-after", "90".into())], None),
    ] {
        server.refuse(StatusCode::from_u16(code).unwrap(), headers);
        let host = server.host();
        let error = host.set_status(&repo(), &"a".repeat(40), &status).await;
        match (error.unwrap_err(), expected) {
            (HostError::Busy(wait), Some(expected)) => {
                assert!(expected - wait.as_secs() < 10, "{wait:?}");
            }
            (HostError::Refused { status, .. }, None) => assert_eq!(status, code),
            (error, _) => panic!("{code}: {error}"),
        }
    }
}

#[tokio::test]
async fn github_only_sends_the_wanted_events() {
    let server = github::Server::start().await;
    let mut hook = wanted("http://nixsmith", 0, None);
    let id = server.host().ensure_webhook(&repo(), &hook).await.unwrap();
    assert_eq!(server.webhook_events("http://nixsmith"), ["push"]);
    // Turned on later.
    hook = wanted("http://nixsmith", 0, Some(&id));
    hook.pull_requests = true;
    let changed = server.host().ensure_webhook(&repo(), &hook).await;
    assert_eq!(changed.unwrap(), id);
    let events = server.webhook_events("http://nixsmith");
    assert_eq!(events, ["push", "pull_request"]);
}

#[tokio::test]
async fn an_app_that_may_not_manage_webhooks_is_reported() {
    let server = github::Server::start().await;
    server.deny("repository_hooks");
    let wanted = wanted("http://nixsmith", 0, None);
    let error = server.host().ensure_webhook(&repo(), &wanted).await;
    let error = error.unwrap_err();
    assert!(matches!(error, HostError::NotAllowed(_)), "{error}");
    assert!(error.to_string().contains("\"Webhooks\""), "{error}");
}
