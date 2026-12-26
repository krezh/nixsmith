use std::fmt::Debug;
use std::hash::Hash;

use futures::stream::{BoxStream, select_all};
use futures::{FutureExt, StreamExt};
use k8s_openapi::api::core::v1::Secret;
use kube::core::PartialObjectMeta;
use kube::runtime::reflector::{Store, reflector, store};
use kube::runtime::{WatchStreamExt, watcher};
use kube::{Api, Client, Resource};
use serde::de::DeserializeOwned;

use crate::{BuilderPolicy, Cache, GitHost, Repository, Resources};

/// Has an item for each change and each error, and then goes on by itself.
pub type ChangeStream = BoxStream<'static, Result<(), Box<watcher::Error>>>;

/// Watches the secrets in the client's own namespace, without their contents.
pub fn watch_secrets(client: &Client) -> ChangeStream {
    let secrets: Api<PartialObjectMeta<Secret>> = Api::default_namespaced(client.clone());
    changes_of(secrets, watcher::Config::default())
}

pub(crate) fn changes_of<K>(api: Api<K>, config: watcher::Config) -> ChangeStream
where
    K: Resource<DynamicType = ()> + Clone + Debug + DeserializeOwned + Send + 'static,
{
    watcher(api, config)
        .default_backoff()
        .map(|event| event.map(drop).map_err(Box::new))
        .boxed()
}

/// An up-to-date copy of every resource. Only follows the cluster while the stream is polled.
pub struct Watched {
    git_hosts: Store<GitHost>,
    caches: Store<Cache>,
    repositories: Store<Repository>,
    builder_policies: Store<BuilderPolicy>,
}

impl Watched {
    /// Every resource, or nothing while the first listing is incomplete.
    pub fn resources(&self) -> Option<Resources> {
        let complete = is_ready(&self.git_hosts)
            && is_ready(&self.caches)
            && is_ready(&self.repositories)
            && is_ready(&self.builder_policies);
        complete.then(|| Resources {
            git_hosts: self.git_hosts.state(),
            caches: self.caches.state(),
            repositories: self.repositories.state(),
            builder_policies: self.builder_policies.state(),
        })
    }
}

/// Watches the resources in the client's own namespace.
pub fn watch(client: &Client) -> (Watched, ChangeStream) {
    let (git_hosts, a) = watch_kind(client);
    let (caches, b) = watch_kind(client);
    let (repositories, c) = watch_kind(client);
    let (builder_policies, d) = watch_kind(client);
    let watched = Watched {
        git_hosts,
        caches,
        repositories,
        builder_policies,
    };
    (watched, select_all([a, b, c, d]).boxed())
}

fn watch_kind<K>(client: &Client) -> (Store<K>, ChangeStream)
where
    K: Resource<DynamicType = (), Scope = k8s_openapi::NamespaceResourceScope>
        + Clone
        + Debug
        + DeserializeOwned
        + Send
        + Sync
        + 'static,
    K::DynamicType: Eq + Hash + Clone,
{
    let api: Api<K> = Api::default_namespaced(client.clone());
    let (reader, writer) = store();
    let changes = reflector(writer, watcher(api, watcher::Config::default()))
        .default_backoff()
        .map(|event| event.map(drop).map_err(Box::new))
        .boxed();
    (reader, changes)
}

fn is_ready<K>(store: &Store<K>) -> bool
where
    K: Resource<DynamicType = ()> + Clone + 'static,
{
    matches!(store.wait_until_ready().now_or_never(), Some(Ok(())))
}
