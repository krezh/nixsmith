use super::*;

#[test]
fn amounts_are_read_like_kubernetes_does() {
    for (text, expected) in [
        ("7", 7),
        ("+7", 7),
        ("2Ki", 2048),
        ("3M", 3_000_000),
        ("1.5Gi", 1536 << 20),
        (".5Gi", 512 << 20),
        ("1.Gi", 1 << 30),
        ("0.1", 1),
        ("1500m", 2),
        ("2E", 2_000_000_000_000_000_000),
        ("2e9", 2_000_000_000),
        ("1.5E3", 1500),
        ("5000e-3", 5),
    ] {
        assert_eq!(bytes(text), Some(expected), "{text}");
    }
}

#[test]
fn anything_else_is_no_amount() {
    for text in [
        "", ".", "x", "Gi", "-1Gi", "1.2.3", "1 Gi", "1gi", "1e", "1e99", "99Ei",
    ] {
        assert_eq!(bytes(text), None, "{text}");
    }
}
