use serde::{Deserialize, Serialize};

use crate::{Sha256Hash, StorePath};

/// What Nix records about a store path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathInfo {
    pub path: StorePath,
    pub nar_hash: Sha256Hash,
    pub nar_size: u64,
    /// May include the path itself.
    pub references: Vec<StorePath>,
    /// How the path follows from its contents, if it does.
    pub ca: Option<String>,
}

/// Names a file in S3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(transparent)]
pub struct ObjectId(pub uuid::Uuid);

/// The server's answer to an uploaded NAR.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadedNar {
    pub object: ObjectId,
    pub nar_hash: Sha256Hash,
    pub nar_size: u64,
}

/// Makes an uploaded NAR available as a store path.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewPath {
    pub object: ObjectId,
    pub nar_hash: Sha256Hash,
    pub nar_size: u64,
    pub references: Vec<StorePath>,
    #[serde(default)]
    pub ca: Option<String>,
}
