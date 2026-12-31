use crate::CacheName;

/// A cache as the admin defined it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheSettings {
    pub name: CacheName,
    pub public: bool,
}

/// A repo as the admin defined it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoSettings {
    pub resource_name: String,
    pub git_host: String,
    pub owner: String,
    pub name: String,
    pub cache: CacheName,
    pub public_read: bool,
    pub accept_flake_config: bool,
}
