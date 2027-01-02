use serde::{Deserialize, Serialize};

/// Something that a flake warns about while it is evaluated.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Warning {
    /// Its first line. Nix does not say where a longer one ends.
    pub text: String,
    /// How often it was printed.
    pub times: u64,
}
