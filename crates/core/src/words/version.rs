const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Such as `2.12` for `<hash>-hello-2.12.drv`.
pub fn version(derivation: &str) -> Option<&str> {
    let name = derivation.strip_suffix(".drv").unwrap_or(derivation);
    let mut dashes = name.match_indices('-').map(|(index, _)| index + 1);
    // The first dash is after the hash.
    dashes.next();
    let start = dashes.find(|start| name[*start..].starts_with(|c: char| c.is_ascii_digit()))?;
    Some(&name[start..])
}

/// Such as `NixOS 26.11, 21 Dec` for `<hash>-nixos-system-mars-26.11.20261221.a1b2c3d.drv`.
pub fn nixos_version(derivation: &str) -> Option<String> {
    let name = derivation.strip_suffix(".drv").unwrap_or(derivation);
    let (_, version) = name.rsplit_once('-')?;
    let mut parts = version.split('.');
    let (year, half, date) = (parts.next()?, parts.next()?, parts.next()?);
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !is_number(year) || !is_number(half) || !is_number(date) || date.len() != 8 {
        return None;
    }
    let month: usize = date[4..6].parse().ok()?;
    let month = MONTHS.get(month.checked_sub(1)?)?;
    let day: u8 = date[6..].parse().ok()?;
    Some(format!("NixOS {year}.{half}, {day} {month}"))
}

#[cfg(test)]
#[path = "version_test.rs"]
mod tests;
