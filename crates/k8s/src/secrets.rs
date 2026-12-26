use std::collections::BTreeMap;

use k8s_openapi::ByteString;
use k8s_openapi::api::core::v1::Secret;
use kube::{Api, Client};

/// The text values of a secret by key, or nothing if it does not exist. Never log these.
pub async fn read_secret(
    client: &Client,
    name: &str,
) -> Result<Option<BTreeMap<String, String>>, kube::Error> {
    let api: Api<Secret> = Api::default_namespaced(client.clone());
    let secret = api.get_opt(name).await?;
    Ok(secret.map(|secret| {
        let data = secret.data.unwrap_or_default();
        data.into_iter()
            .filter_map(|(key, ByteString(value))| Some((key, String::from_utf8(value).ok()?)))
            .collect()
    }))
}
