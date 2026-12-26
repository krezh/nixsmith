use super::*;

#[test]
fn attributes_are_shown_by_name_and_kind() {
    let shown = |attribute| {
        let output = OutputName::read(attribute);
        (output.name, output.kind, output.system.unwrap_or_default())
    };
    let linux = || "x86_64-linux".to_owned();
    for (attribute, expected) in [
        ("packages.x86_64-linux.hello", ("hello", "Package", linux())),
        ("checks.x86_64-linux.treefmt", ("treefmt", "Check", linux())),
        (
            r#"packages.x86_64-linux."python3.14""#,
            ("python3.14", "Package", linux()),
        ),
        (
            "nixosConfigurations.mars",
            ("mars", "NixOS system", String::new()),
        ),
        ("other", ("other", "", String::new())),
    ] {
        let (name, kind, system) = expected;
        assert_eq!(shown(attribute), (name.to_owned(), kind, system));
    }
}
