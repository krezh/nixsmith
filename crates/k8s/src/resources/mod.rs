// Clippy mistakes table columns of the same type for duplicates.
#![allow(clippy::duplicated_attributes)]

mod builder_policy;
mod cache;
mod definitions;
mod git_host;
mod reference;
mod repository;

pub use builder_policy::{BuilderPolicy, BuilderPolicySpec, PodLimits};
pub use cache::{Cache, CacheSpec, CacheStatus, Retention, Upstream};
pub use definitions::definitions;
pub use git_host::{GitHost, GitHostSpec, GitHostType};
pub use reference::Reference;
pub use repository::{
    OutputKind, PullRequestAuthors, PullRequests, Repository, RepositorySpec, RepositoryStatus,
};
