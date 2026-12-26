use std::time::Duration;

const HOUR: u64 = 60 * 60;
const MIB: u64 = 1024 * 1024;

/// When clean-up may remove what no branch and no named push needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Retention {
    /// Since it was last used.
    pub max_age: Option<Duration>,
    /// Of the whole cache, in bytes.
    pub max_size: Option<u64>,
}

/// A number of hours, days or weeks, such as `30d`.
pub fn parse_age(text: &str) -> Option<Duration> {
    let hours = parse(text, &[("h", 1), ("d", 24), ("w", 7 * 24)])?;
    hours.checked_mul(HOUR).map(Duration::from_secs)
}

/// A size as Kubernetes has them, such as `500Gi`.
pub fn parse_size(text: &str) -> Option<u64> {
    parse(
        text,
        &[("Mi", MIB), ("Gi", 1024 * MIB), ("Ti", 1024 * 1024 * MIB)],
    )
}

fn parse(text: &str, units: &[(&str, u64)]) -> Option<u64> {
    let (number, factor) = units
        .iter()
        .find_map(|(unit, factor)| Some((text.strip_suffix(unit)?, factor)))?;
    if !number.bytes().all(|letter| letter.is_ascii_digit()) {
        return None;
    }
    let number: u64 = number.parse().ok()?;
    number.checked_mul(*factor).filter(|amount| *amount > 0)
}

#[cfg(test)]
#[path = "retention_test.rs"]
mod tests;
