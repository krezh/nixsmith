/// Splits a message of Nix into parts, and says which are names that it quotes, such as `hello` in
/// `'hello' has been renamed`.
pub fn quotes(text: &str) -> Vec<(&str, bool)> {
    let mut parts = Vec::new();
    // Where the part that is not in the list yet begins.
    let mut start = 0;
    let mut from = 0;
    while let Some(quote) = text[from..].find(['\'', '`']).map(|at| from + at) {
        from = quote + 1;
        let is_start = text[..quote]
            .chars()
            .next_back()
            .is_none_or(|before| before.is_whitespace() || before == '(');
        let Some(end) = text[from..].find('\'').map(|at| from + at) else {
            break;
        };
        let name = &text[from..end];
        if is_start && !name.is_empty() && !name.contains(char::is_whitespace) {
            parts.extend([(&text[start..from], false), (name, true)]);
            start = end;
            from = end + 1;
        }
    }
    parts.push((&text[start..], false));
    parts
}

#[cfg(test)]
#[path = "quotes_test.rs"]
mod tests;
