use serde_json::json;

use super::*;

fn read(settings: Value) -> NamedCaches {
    NamedCaches::from_settings(serde_json::from_value(settings).unwrap())
}

#[test]
fn lists_and_texts_name_caches() {
    let named = read(json!({
        "substituters": "https://a https://b",
        "extra-substituters": ["https://c"],
        "extra-trusted-public-keys": ["a:x", "c:z"],
        "sandbox": false,
    }));
    assert_eq!(named.urls, ["https://a", "https://b", "https://c"]);
    assert_eq!(named.public_keys, ["a:x", "c:z"]);
}

/// Nix does not use these either.
#[test]
fn caches_that_are_only_allowed_are_not_used() {
    let named = read(json!({"extra-trusted-substituters": ["https://a"]}));
    assert_eq!(named, NamedCaches::default());
}
