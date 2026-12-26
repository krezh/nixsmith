//! Git hosts: webhooks, branches and access to repos.

mod client;
mod commit;
mod delivery;
mod error;
mod forgejo;
mod git_host;
mod github;
mod hex;
mod pull_request;
mod webhook_key;

pub use delivery::{
    BadDelivery, Delivery, PullRequestEvent, Push, delivery_id, has_signature, is_signed,
    read_delivery,
};
pub use error::HostError;
pub use forgejo::Forgejo;
pub use git_host::{Branch, Commit, GitAccess, GitHost, Heads, RepoRef, WantedWebhook};
pub use github::{App, GitHub, InvalidApp};
pub use pull_request::PullRequest;
pub use webhook_key::{WebhookKey, WebhookSecret};
