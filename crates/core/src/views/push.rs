use serde::{Deserialize, Serialize};

use crate::{PushName, StorePath};

/// Results from another machine that go into a cache.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StartPush {
    pub name: Option<PushName>,
    /// What the user asked for.
    pub roots: Vec<StorePath>,
    /// The roots and everything they refer to.
    pub paths: Vec<StorePath>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct StartedPush {
    pub id: i64,
    /// What has to be uploaded, because neither the cache nor its upstreams have it.
    pub missing: Vec<StorePath>,
}
