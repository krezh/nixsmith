use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use kube::CustomResourceExt;

use super::{BuilderPolicy, Cache, GitHost, Repository};

/// The definitions to install in a cluster.
pub fn definitions() -> [CustomResourceDefinition; 4] {
    [
        BuilderPolicy::crd(),
        Cache::crd(),
        GitHost::crd(),
        Repository::crd(),
    ]
}
