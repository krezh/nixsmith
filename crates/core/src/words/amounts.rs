//! Numbers, times and sizes in words.

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

pub fn duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let two = |big: i64, big_unit: &str, small: i64, small_unit: &str| match small {
        0 => format!("{big} {big_unit}"),
        small => format!("{big} {big_unit} {small} {small_unit}"),
    };
    match seconds {
        _ if seconds < MINUTE => format!("{seconds} s"),
        _ if seconds < HOUR => format!("{} min", seconds / MINUTE),
        _ if seconds < DAY => two(seconds / HOUR, "h", seconds % HOUR / MINUTE, "min"),
        _ => two(seconds / DAY, "d", seconds % DAY / HOUR, "h"),
    }
}

/// Like `duration`, but with the seconds of the first hour, for what runs now.
pub fn stopwatch(seconds: i64) -> String {
    match seconds {
        MINUTE..HOUR => format!("{} min {} s", seconds / MINUTE, seconds % MINUTE),
        _ => duration(seconds),
    }
}

pub fn ago(seconds: i64) -> String {
    match seconds {
        _ if seconds < MINUTE => "just now".into(),
        _ if seconds < HOUR => format!("{} min ago", seconds / MINUTE),
        _ if seconds < DAY => format!("{} h ago", seconds / HOUR),
        _ if seconds < 2 * DAY => "yesterday".into(),
        _ => format!("{} days ago", seconds / DAY),
    }
}

pub fn size(bytes: u64) -> String {
    let unit = unit_of(bytes);
    format!("{} {}", in_unit(bytes, unit), UNITS[unit])
}

/// Such as `9.2 of 16 GB`.
pub fn share(used: u64, limit: u64) -> String {
    let unit = unit_of(limit);
    let (used, limit) = (in_unit(used, unit), in_unit(limit, unit));
    format!("{used} of {limit} {}", UNITS[unit])
}

fn unit_of(bytes: u64) -> usize {
    let mut unit = 0;
    while unit + 1 < UNITS.len() && bytes >> (10 * (unit + 1)) > 0 {
        unit += 1;
    }
    unit
}

fn in_unit(bytes: u64, unit: usize) -> String {
    let amount = bytes as f64 / (1_u64 << (10 * unit)) as f64;
    if amount < 10.0 {
        let text = format!("{amount:.1}");
        return text.strip_suffix(".0").map(Into::into).unwrap_or(text);
    }
    format!("{amount:.0}")
}

/// With commas, such as `6,212`.
pub fn number(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.char_indices() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Such as `1 output` or `43 outputs`.
pub fn count(amount: u64, what: &str) -> String {
    let s = if amount == 1 { "" } else { "s" };
    format!("{} {what}{s}", number(amount))
}

pub fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// Sizes as Kubernetes has them, such as `500Gi`.
pub fn limit(size: &str) -> String {
    let end = size.find(|c: char| !c.is_ascii_digit() && c != '.');
    let (amount, unit) = size.split_at(end.unwrap_or(size.len()));
    match unit.trim_end_matches('i') {
        unit @ ("K" | "M" | "G" | "T" | "P") => format!("{amount} {unit}B"),
        "" => amount.parse().map_or_else(|_| amount.into(), self::size),
        _ => size.into(),
    }
}

/// Ages as the admin writes them, such as `30d`.
pub fn age(age: &str) -> String {
    let (amount, unit) = age.split_at(age.len().saturating_sub(1));
    let unit = match unit {
        "d" => "day",
        "h" => "hour",
        "w" => "week",
        _ => return age.into(),
    };
    amount
        .parse()
        .map_or_else(|_| age.into(), |amount| count(amount, unit))
}

#[cfg(test)]
#[path = "amounts_test.rs"]
mod tests;
