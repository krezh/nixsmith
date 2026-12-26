/// Makes any text fit for one part of an address.
pub fn percent_encode(text: &str) -> String {
    let letters = text.bytes().map(|byte| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' => char::from(byte).into(),
        _ => format!("%{byte:02X}"),
    });
    letters.collect()
}

#[cfg(test)]
#[path = "percent_test.rs"]
mod tests;
