use std::fmt::Debug;

use k8s_openapi::NamespaceResourceScope;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use k8s_openapi::jiff::Timestamp;
use kube::api::{Patch, PatchParams};
use kube::{Api, Client, Resource, ResourceExt};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::{Cache, NewCondition, Repository, update_conditions};

/// Writes the conditions to the repository's status, if they changed.
pub async fn set_repository_status(
    client: &Client,
    repository: &Repository,
    new: &[NewCondition],
) -> Result<(), kube::Error> {
    let existing = repository
        .status
        .as_ref()
        .map_or(&[][..], |status| &status.conditions);
    let Some(conditions) = updated(repository, existing, new) else {
        return Ok(());
    };
    write(client, repository, json!({"conditions": conditions})).await
}

/// Writes the conditions and public keys to the cache's status, if they changed.
pub async fn set_cache_status(
    client: &Client,
    cache: &Cache,
    new: &[NewCondition],
    public_keys: &[String],
) -> Result<(), kube::Error> {
    let status = cache.status.clone().unwrap_or_default();
    let conditions = updated(cache, &status.conditions, new);
    if conditions.is_none() && status.public_keys == public_keys {
        return Ok(());
    }
    let conditions = conditions.unwrap_or(status.conditions);
    let status = json!({"conditions": conditions, "publicKeys": public_keys});
    write(client, cache, status).await
}

fn updated<K: Resource>(
    resource: &K,
    existing: &[Condition],
    new: &[NewCondition],
) -> Option<Vec<Condition>> {
    let generation = resource.meta().generation;
    update_conditions(existing, new, generation, Time(Timestamp::now()))
}

/// Writes nothing if the resource changed since it was read. Its new version arrives as a change.
async fn write<K>(client: &Client, resource: &K, status: Value) -> Result<(), kube::Error>
where
    K: Resource<DynamicType = (), Scope = NamespaceResourceScope>
        + Clone
        + Debug
        + DeserializeOwned,
{
    let api: Api<K> = Api::default_namespaced(client.clone());
    let patch = Patch::Merge(json!({
        "metadata": {"resourceVersion": resource.resource_version()},
        "status": status,
    }));
    let name = resource.name_any();
    match api
        .patch_status(&name, &PatchParams::default(), &patch)
        .await
    {
        Err(kube::Error::Api(response)) if matches!(response.code, 404 | 409) => Ok(()),
        result => result.map(drop),
    }
}
