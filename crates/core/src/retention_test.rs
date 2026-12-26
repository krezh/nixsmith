use super::*;

#[test]
fn ages_and_sizes_are_read_as_the_admin_writes_them() {
    assert_eq!(parse_age("12h"), Some(Duration::from_secs(12 * 3600)));
    assert_eq!(parse_age("30d"), Some(Duration::from_secs(30 * 86400)));
    assert_eq!(parse_age("2w"), parse_age("14d"));
    assert_eq!(parse_size("1Mi"), Some(1 << 20));
    assert_eq!(parse_size("500Gi"), Some(500 << 30));
    assert_eq!(parse_size("2Ti"), Some(2 << 40));
}

#[test]
fn nothing_else_is_a_limit() {
    // A limit of zero would remove everything at once.
    for age in ["", "d", "0d", "-1d", "+1d", "30", "30 d", "1.5d", "30m"] {
        assert_eq!(parse_age(age), None, "{age}");
    }
    for size in ["", "0Gi", "5G", "5", "Gi", "99999999999999999999Ti"] {
        assert_eq!(parse_size(size), None, "{size}");
    }
}
