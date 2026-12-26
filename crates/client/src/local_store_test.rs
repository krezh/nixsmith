use super::*;

fn path(letter: char) -> StorePath {
    let hash = letter.to_string().repeat(32);
    format!("{hash}-x").parse().unwrap()
}

#[test]
fn references_come_first() {
    let info = |references: &str| LocalPath {
        ca: None,
        nar_hash: Sha256Hash([0; 32]),
        references: references.chars().map(path).collect(),
    };
    // The last one refers to itself.
    let found = BTreeMap::from([
        (path('a'), info("bc")),
        (path('b'), info("d")),
        (path('c'), info("bd")),
        (path('d'), info("d")),
    ]);
    let order: Vec<StorePath> = sort(&found).into_iter().map(|(path, _)| path).collect();
    assert_eq!(order, ['d', 'b', 'c', 'a'].map(path));
}

#[test]
fn nix_and_lix_say_the_same() {
    let hash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    let (a, b) = (path('a').full(), path('b').full());
    let info = format!(r#""narHash": "{hash}", "references": ["{b}"], "narSize": 1"#);
    let nix = format!(r#"{{"{a}": {{"ca": null, {info}}}}}"#);
    let lix = format!(r#" [{{"path": "{a}", "valid": true, {info}}}]"#);
    let expected = LocalPath {
        ca: None,
        nar_hash: Sha256Hash([0; 32]),
        references: vec![path('b')],
    };
    for json in [nix, lix] {
        let found = read(json.as_bytes()).unwrap();
        assert_eq!(found, BTreeMap::from([(path('a'), expected.clone())]));
    }
}
