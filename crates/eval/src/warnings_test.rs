use super::*;

fn read<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<(String, u64)> {
    let mut warnings = Warnings::default();
    for line in lines {
        warnings.read(line);
    }
    let found = warnings.found().into_iter();
    found.map(|warning| (warning.text, warning.times)).collect()
}

#[test]
fn each_is_there_once() {
    let found = read([
        "fetching 'github:a/b'...",
        "evaluation warning: 'old' has been renamed to 'new'",
        "\u{1b}[35;1mevaluation warning:\u{1b}[0m mars: it is deprecated\n",
        "warning: Git tree is dirty",
        "trace: evaluation warning: only looks like one",
        "evaluation warning: 'old' has been renamed to 'new'",
        "evaluation warning:",
    ]);
    let expected = [
        ("'old' has been renamed to 'new'".to_owned(), 2),
        ("mars: it is deprecated".to_owned(), 1),
    ];
    assert_eq!(found, expected);
}

#[test]
fn a_flood_has_a_limit() {
    let long = format!("evaluation warning: {}", "ä".repeat(LONGEST));
    let many: Vec<String> = (0..MOST * 2)
        .map(|number| format!("evaluation warning: {number}"))
        .collect();
    let found = read(
        [long.as_str()]
            .into_iter()
            .chain(many.iter().map(String::as_str)),
    );
    assert_eq!(found.len(), MOST);
    assert!(found[0].0.len() <= LONGEST);
}
