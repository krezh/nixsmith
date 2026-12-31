use serde_json::json;

use super::*;

fn read(settings: Value) -> FlakeConfig {
    FlakeConfig::from_json(serde_json::from_value(settings).unwrap())
}

#[test]
fn lists_and_texts_name_caches() {
    let config = read(json!({
        "substituters": "https://a https://b",
        "extra-substituters": ["https://c", "ssh-ng://d", "local?root=/work"],
        "extra-trusted-public-keys": ["a:x", "c:z"],
    }));
    let mut caches = config.caches();
    caches.sort_unstable();
    assert_eq!(caches, ["https://a", "https://b", "https://c"]);
    assert_eq!(config.public_keys(), ["a:x", "c:z"]);
}

/// Nix does not use these either.
#[test]
fn caches_that_are_only_allowed_are_not_used() {
    let config = read(json!({"extra-trusted-substituters": ["https://a"]}));
    assert!(config.caches().is_empty());
}

#[test]
fn only_harmless_settings_are_used() {
    let config = read(json!({
        "access-tokens": "github.com=a",
        "allow-import-from-derivation": "false\nsandbox = false",
        "cores = 1\ninclude": "/etc/passwd",
        "experimental-features": ["pipe-operators"],
        "sandbox": false,
    }));
    let expected = [
        ("allow-import-from-derivation", "false sandbox = false"),
        ("extra-experimental-features", "pipe-operators"),
    ];
    let expected = expected.map(|(name, value)| (name.to_owned(), value.to_owned()));
    assert_eq!(config.settings, expected);
    assert_eq!(
        config.ignored,
        ["access-tokens", "cores = 1\ninclude", "sandbox"]
    );
}
