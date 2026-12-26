use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct CacheDetails {
    pub name: String,
    /// What machines use as a substituter.
    pub url: String,
    pub public: bool,
    pub public_keys: Vec<String>,
    /// Size of the compressed results.
    pub size: u64,
    /// As the admin wrote it, such as `500Gi`.
    pub max_size: Option<String>,
    /// As the admin wrote it, such as `30d`.
    pub max_age: Option<String>,
    /// Whether it can be used now.
    pub is_served: bool,
    /// Why not. Only shown to who is logged in.
    pub problem: Option<String>,
    /// The newest push of each name.
    pub pushed: Vec<PushedName>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct PushedName {
    pub name: String,
    pub pushed_by: String,
    pub pushed_at: i64,
    pub size: u64,
}
