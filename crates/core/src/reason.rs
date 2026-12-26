const MAX_REASON: usize = 32 * 1024;

/// Leaves out colors, and what PostgreSQL cannot store.
pub fn plain_text(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("\u{1b}[") {
        plain.push_str(before);
        let end = after.find(|letter: char| letter.is_ascii_alphabetic());
        rest = end.map_or("", |end| &after[end + 1..]);
    }
    plain.push_str(rest);
    plain.retain(|letter| letter != '\0');
    plain
}

/// Makes an error of Nix fit to be stored and shown. Keeps the end, which is where Nix puts the
/// actual problem.
pub fn shorten_reason(text: &str) -> String {
    let mut plain = plain_text(text);
    if plain.len() > MAX_REASON {
        let start = plain.ceil_char_boundary(plain.len() - MAX_REASON);
        plain.replace_range(..start, "… ");
    }
    plain.trim().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_reason_keeps_its_end() {
        let text = shorten_reason(&format!("{}the problem\n", "ä".repeat(MAX_REASON)));
        assert!(text.len() <= MAX_REASON + 8 && text.ends_with("the problem"));
    }

    #[test]
    fn colors_are_left_out() {
        let text = "\u{1b}[31;1merror:\u{1b}[0m it \0failed \u{1b}[";
        assert_eq!(shorten_reason(text), "error: it failed");
    }
}
