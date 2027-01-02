use super::*;

fn names(text: &str) -> Vec<&str> {
    let parts = quotes(text);
    let all: String = parts.iter().map(|(part, _)| *part).collect();
    assert_eq!(all, text);
    let names = parts.into_iter().filter(|(_, is_name)| *is_name);
    names.map(|(name, _)| name).collect()
}

#[test]
fn names_in_quotes_are_found() {
    let renamed = "'fonts.old' has been renamed to/replaced by 'fonts.new'";
    assert_eq!(names(renamed), ["fonts.old", "fonts.new"]);
    let option = "mars: The option `services.ä.enable' (see 'docs') is gone.";
    assert_eq!(names(option), ["services.ä.enable", "docs"]);
}

#[test]
fn other_quotes_stay_as_they_are() {
    assert_eq!(names("It doesn't use 'hello' and can't"), ["hello"]);
    assert!(names("an 'open one, and '' and 'two words'").is_empty());
    assert!(names("").is_empty());
}
