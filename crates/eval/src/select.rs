/// The function that tells nix-eval-jobs which outputs to evaluate.
pub fn select(kinds: &[String], systems: &[String]) -> String {
    let function = include_str!("select.nix");
    let (kinds, systems) = (list(kinds), list(systems));
    format!("({function}) {{ kinds = {kinds}; systems = {systems}; }}")
}

fn list(items: &[String]) -> String {
    let items: Vec<String> = items.iter().map(|item| string(item)).collect();
    format!("[ {} ]", items.join(" "))
}

fn string(text: &str) -> String {
    let text = text.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", text.replace('$', "\\$"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_cannot_leave_its_string() {
        assert_eq!(string(r#"a"b\c${d}"#), r#""a\"b\\c\${d}""#);
        assert_eq!(list(&["a".into(), "b".into()]), r#"[ "a" "b" ]"#);
    }
}
