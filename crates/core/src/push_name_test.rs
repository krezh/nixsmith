use super::*;

#[test]
fn names_are_short_and_plain() {
    for name in ["mars", "nixosConfigurations.mars", "team/mars-2", "a@b:c+d"] {
        assert_eq!(name.parse::<PushName>().unwrap().as_str(), name);
    }
    let long = "x".repeat(LONGEST + 1);
    for name in ["", ".", "..", "two words", "tab\t", "ä", &long] {
        assert_eq!(name.parse::<PushName>(), Err(InvalidPushName), "{name}");
    }
}
