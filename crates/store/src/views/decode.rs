use serde::de::DeserializeOwned;
use serde::de::value::{Error, StrDeserializer};

/// Reads a state as the database stores it. The names are those of the API.
pub fn decode<T: DeserializeOwned>(text: &str) -> Result<T, sqlx::Error> {
    let text: StrDeserializer<'_, Error> = StrDeserializer::new(text);
    T::deserialize(text).map_err(|error| sqlx::Error::Decode(Box::new(error)))
}

pub trait Unsigned {
    fn unsigned(self) -> u64;
}

impl Unsigned for i64 {
    fn unsigned(self) -> u64 {
        self.max(0).unsigned_abs()
    }
}

#[cfg(test)]
mod tests {
    use nixsmith_core::views::{BuildState, WorkState};

    use super::*;

    #[test]
    fn states_are_read_as_stored() {
        assert_eq!(
            decode::<BuildState>("not_allowed").unwrap(),
            BuildState::NotAllowed
        );
        let state = decode::<WorkState>("dependency_failed").unwrap();
        assert_eq!(state, WorkState::DependencyFailed);
        assert!(decode::<WorkState>("unknown").is_err());
    }
}
