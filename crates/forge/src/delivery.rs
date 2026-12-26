use aws_lc_rs::hmac::{HMAC_SHA256, Key, verify};
use reqwest::header::{HeaderMap, HeaderValue};
use serde::Deserialize;

use crate::{RepoRef, WebhookSecret, hex};

/// An event that a git host sent. Forgejo and Gitea use GitHub's headers and names too, so there
/// is one reader for all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    Push(Push),
    PullRequest(PullRequestEvent),
    /// Something that Nixsmith does not need.
    Other,
}

/// A branch that was created, moved or deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Push {
    pub repo: RepoRef,
    pub default_branch: String,
    pub branch: String,
    /// Nothing if the branch is new.
    pub before: Option<String>,
    /// Nothing if the branch was deleted.
    pub commit: Option<String>,
    /// The message of the commit.
    pub message: Option<String>,
    /// The user who pushed.
    pub author: Option<String>,
}

/// A pull request that was opened, changed or closed. Events can arrive late, so this only says
/// what to ask the host about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequestEvent {
    pub repo: RepoRef,
    pub default_branch: String,
    pub number: i64,
    /// Its newest commit at that time. Nothing if it was closed.
    pub commit: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("the event is not readable: {0}")]
pub struct BadDelivery(#[from] serde_json::Error);

const SIGNATURE: &str = "x-hub-signature-256";
const EVENT: &str = "x-github-event";
const ID: &str = "x-github-delivery";

/// Whether there is anything to check, so that other bodies need not be read at all.
pub fn has_signature(headers: &HeaderMap) -> bool {
    headers.contains_key(SIGNATURE)
}

/// Checks the signature in constant time. Nothing in the body may be used before this.
pub fn is_signed(secrets: &[WebhookSecret], headers: &HeaderMap, body: &[u8]) -> bool {
    let signature = headers.get(SIGNATURE).and_then(|value| value.to_str().ok());
    let signature = signature.and_then(|value| value.strip_prefix("sha256="));
    let Some(signature) = signature.and_then(hex::decode) else {
        return false;
    };
    secrets.iter().any(|secret| {
        let key = Key::new(HMAC_SHA256, secret.expose().as_bytes());
        verify(&key, body, &signature).is_ok()
    })
}

/// The same for a delivery that the host sends again.
pub fn delivery_id(headers: &HeaderMap) -> Option<&str> {
    headers.get(ID)?.to_str().ok()
}

pub fn read_delivery(headers: &HeaderMap, body: &[u8]) -> Result<Delivery, BadDelivery> {
    match headers.get(EVENT).map(HeaderValue::as_bytes) {
        Some(b"push") => read_push(body),
        Some(b"pull_request") => read_pull_request(body),
        _ => Ok(Delivery::Other),
    }
}

fn read_pull_request(body: &[u8]) -> Result<Delivery, BadDelivery> {
    let event: PullRequestBody = serde_json::from_slice(body)?;
    // Forgejo and Gitea have another word for new commits than GitHub.
    let matters = [
        "opened",
        "reopened",
        "edited",
        "closed",
        "synchronize",
        "synchronized",
    ];
    if !matters.contains(&event.action.as_str()) {
        return Ok(Delivery::Other);
    }
    let PullRequestState { state, head } = event.pull_request;
    Ok(Delivery::PullRequest(PullRequestEvent {
        repo: RepoRef {
            owner: event.repository.owner.login,
            name: event.repository.name,
        },
        default_branch: event.repository.default_branch,
        number: event.number,
        commit: (state == "open").then_some(head.sha),
    }))
}

fn read_push(body: &[u8]) -> Result<Delivery, BadDelivery> {
    let push: PushBody = serde_json::from_slice(body)?;
    // Tags are not built.
    let Some(branch) = push.reference.strip_prefix("refs/heads/") else {
        return Ok(Delivery::Other);
    };
    Ok(Delivery::Push(Push {
        repo: RepoRef {
            owner: push.repository.owner.login,
            name: push.repository.name,
        },
        default_branch: push.repository.default_branch,
        branch: branch.into(),
        before: commit(push.before),
        commit: commit(push.after),
        message: push.head_commit.map(|commit| commit.message),
        author: push.sender.map(|sender| sender.login),
    }))
}

/// Zeros stand for no commit.
fn commit(id: String) -> Option<String> {
    id.bytes().any(|byte| byte != b'0').then_some(id)
}

#[derive(Deserialize)]
struct PushBody {
    #[serde(rename = "ref")]
    reference: String,
    before: String,
    after: String,
    repository: Repository,
    head_commit: Option<HeadCommit>,
    sender: Option<Owner>,
}

#[derive(Deserialize)]
struct PullRequestBody {
    action: String,
    number: i64,
    pull_request: PullRequestState,
    repository: Repository,
}

#[derive(Deserialize)]
struct PullRequestState {
    state: String,
    head: Head,
}

#[derive(Deserialize)]
struct Head {
    sha: String,
}

#[derive(Deserialize)]
struct HeadCommit {
    message: String,
}

#[derive(Deserialize)]
struct Repository {
    name: String,
    owner: Owner,
    default_branch: String,
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::hmac::sign;
    use serde_json::json;

    use super::*;
    use crate::WebhookKey;

    fn headers(event: &str, signature: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(EVENT, event.parse().unwrap());
        headers.insert(SIGNATURE, signature.parse().unwrap());
        headers
    }

    #[test]
    fn only_a_signature_with_a_known_secret_counts() {
        let key = WebhookKey::new(&"k".repeat(32)).unwrap();
        let [old, new, other] = [0, 1, 2].map(|n| key.secret("git", "http://git", Some(1), n));
        let hmac = Key::new(HMAC_SHA256, old.expose().as_bytes());
        let signature = format!("sha256={}", hex::encode(sign(&hmac, b"body").as_ref()));
        let signed = headers("push", &signature);
        assert!(is_signed(&[new, old.clone()], &signed, b"body"));
        assert!(!is_signed(&[other], &signed, b"body"));
        assert!(!is_signed(&[], &signed, b"body"));
        assert!(!is_signed(std::slice::from_ref(&old), &signed, b"changed"));
        for broken in ["", "sha256=", "sha256=0", "sha256=zz", &signature[7..]] {
            assert!(!is_signed(
                std::slice::from_ref(&old),
                &headers("push", broken),
                b"body"
            ));
        }
        assert!(!is_signed(&[old], &HeaderMap::new(), b"body"));
    }

    /// The example of GitHub's documentation.
    #[test]
    fn signatures_are_those_of_github() {
        let secret = Key::new(HMAC_SHA256, b"It's a Secret to Everybody");
        let expected = "757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17";
        let expected = hex::decode(expected).unwrap();
        assert!(verify(&secret, b"Hello, World!", &expected).is_ok());
    }

    #[test]
    fn pushes_to_branches_are_read_and_tags_are_not() {
        let zeros = "0".repeat(40);
        let commit = "a".repeat(40);
        let read = |reference: &str, before: &str, after: &str| {
            let body = json!({
                "ref": reference, "before": before, "after": after,
                "repository": {"name": "r", "owner": {"login": "o"}, "default_branch": "main"},
            });
            read_delivery(&headers("push", "x"), body.to_string().as_bytes()).unwrap()
        };
        let Delivery::Push(push) = read("refs/heads/feature/x", &zeros, &commit) else {
            panic!("not a push")
        };
        assert_eq!((push.branch.as_str(), push.before), ("feature/x", None));
        assert_eq!(push.commit, Some(commit.clone()));
        let Delivery::Push(deleted) = read("refs/heads/x", &commit, &zeros) else {
            panic!("not a push")
        };
        assert_eq!(deleted.commit, None);
        assert_eq!(read("refs/tags/v1", &zeros, &commit), Delivery::Other);
        let ping = read_delivery(&headers("ping", "x"), b"{}").unwrap();
        assert_eq!(ping, Delivery::Other);
    }

    #[test]
    fn only_changes_that_matter_for_a_pull_request_are_read() {
        let read = |action: &str, state: &str| {
            let body = json!({
                "action": action, "number": 7,
                "pull_request": {"state": state, "head": {"sha": "a"}},
                "repository": {"name": "r", "owner": {"login": "o"}, "default_branch": "main"},
            });
            let headers = headers("pull_request", "x");
            match read_delivery(&headers, body.to_string().as_bytes()).unwrap() {
                Delivery::PullRequest(event) => Some((event.number, event.commit)),
                _ => None,
            }
        };
        for action in ["opened", "synchronize", "synchronized", "reopened"] {
            assert_eq!(read(action, "open"), Some((7, Some("a".into()))));
        }
        assert_eq!(read("closed", "closed"), Some((7, None)));
        assert_eq!(read("labeled", "open"), None);
    }
}
