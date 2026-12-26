/// Reads an amount of memory in every form that Kubernetes accepts, such as `16Gi`, `1.5G` and
/// `2e9`. Rounds up to whole bytes, as Kubernetes does. A negative amount makes no sense here.
pub(crate) fn bytes(text: &str) -> Option<u64> {
    let text = text.strip_prefix('+').unwrap_or(text);
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.');
    let (number, unit) = text.split_at(end.unwrap_or(text.len()));
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let digits: u128 = format!("{whole}{fraction}").parse().ok()?;
    let (factor, divisor) = factor(unit)?;
    let decimals = 10_u128.checked_pow(u32::try_from(fraction.len()).ok()?)?;
    let amount = digits.checked_mul(factor)?;
    let amount = amount.div_ceil(divisor.checked_mul(decimals)?);
    u64::try_from(amount).ok()
}

/// What to multiply with, and then to divide by.
fn factor(unit: &str) -> Option<(u128, u128)> {
    let power = |power| Some((10_u128.checked_pow(power)?, 1));
    let binary = |power| Some((1024_u128.pow(power), 1));
    let part = |power| Some((1, 10_u128.checked_pow(power)?));
    match unit {
        "n" => part(9),
        "u" => part(6),
        "m" => part(3),
        "" => power(0),
        "k" => power(3),
        "M" => power(6),
        "G" => power(9),
        "T" => power(12),
        "P" => power(15),
        "E" => power(18),
        "Ki" => binary(1),
        "Mi" => binary(2),
        "Gi" => binary(3),
        "Ti" => binary(4),
        "Pi" => binary(5),
        "Ei" => binary(6),
        _ => {
            let exponent: i32 = unit.strip_prefix(['e', 'E'])?.parse().ok()?;
            match exponent {
                0.. => power(exponent.unsigned_abs()),
                _ => part(exponent.unsigned_abs()),
            }
        }
    }
}

#[cfg(test)]
#[path = "quantity_test.rs"]
mod tests;
