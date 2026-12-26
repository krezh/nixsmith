/// The oldest supported major version.
const OLDEST: i32 = 18;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Nixsmith needs PostgreSQL {OLDEST} or newer, but the server runs version {found}")]
pub struct UnsupportedPostgres {
    pub found: i32,
}

/// Takes PostgreSQL's `server_version_num`, such as 180007 for 18.7.
pub fn check_version(version_number: i32) -> Result<(), UnsupportedPostgres> {
    let found = version_number / 10_000;
    if found < OLDEST {
        return Err(UnsupportedPostgres { found });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_versions_pass() {
        assert_eq!(check_version(180_000), Ok(()));
        assert_eq!(check_version(190_000), Ok(()));
    }

    #[test]
    fn older_versions_are_refused_with_a_clear_message() {
        let error = check_version(170_011).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Nixsmith needs PostgreSQL 18 or newer, but the server runs version 17"
        );
    }
}
