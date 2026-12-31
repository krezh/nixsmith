/// The expression whose outputs are evaluated.
pub fn select(flake: &str, kinds: &[String], systems: &[String]) -> String {
    let function = include_str!("select.nix");
    let (flake, kinds, systems) = (string(flake), list(kinds), list(systems));
    format!("({function}) {{ flake = {flake}; kinds = {kinds}; systems = {systems}; }}")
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
