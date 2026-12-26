use serde::{Deserialize, Serialize};

/// Who is asking.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Me {
    /// Nothing without login.
    pub name: Option<String>,
    /// Whether they may start, cancel and retry builds, and push.
    pub may_act: bool,
}
