use std::collections::BTreeMap;

use openidconnect::AdditionalClaims;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Everything a provider says about someone beyond the standard, such as their groups.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ExtraClaims(BTreeMap<String, Value>);

impl AdditionalClaims for ExtraClaims {}

impl ExtraClaims {
    /// Nothing if the provider does not say. Some leave out a list with only one group in it.
    pub fn groups(&self, claim: &str) -> Option<Vec<&str>> {
        match self.0.get(claim)? {
            Value::Array(groups) => Some(groups.iter().filter_map(Value::as_str).collect()),
            Value::String(group) => Some(vec![group]),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "claims_test.rs"]
mod tests;
