use super::*;

#[test]
fn times_are_short() {
    let durations = [-3, 38, 60, 59 * 60, 3600, 84 * 60, 86_400, 100_000].map(duration);
    let expected = [
        "0 s",
        "38 s",
        "1 min",
        "59 min",
        "1 h",
        "1 h 24 min",
        "1 d",
        "1 d 3 h",
    ];
    assert_eq!(durations, expected);
    let running = [38, 72, 3600].map(stopwatch);
    assert_eq!(running, ["38 s", "1 min 12 s", "1 h"]);
    let times = [-5, 59, 40 * 60, 3 * 3600, 100_000, 3 * 86_400].map(ago);
    let expected = [
        "just now",
        "just now",
        "40 min ago",
        "3 h ago",
        "yesterday",
        "3 days ago",
    ];
    assert_eq!(times, expected);
}

#[test]
fn sizes_have_the_unit_that_fits() {
    let sizes = [0, 1023, 1024, 9_878_424_781, 442_381_631_488].map(size);
    assert_eq!(sizes, ["0 B", "1023 B", "1 KB", "9.2 GB", "412 GB"]);
    let sixteen = 16 << 30;
    assert_eq!(share(9_878_424_781, sixteen), "9.2 of 16 GB");
    assert_eq!(share(200 << 20, sixteen), "0.2 of 16 GB");
    let limits = ["500Gi", "1.5Ti", "20G", "1073741824", "lots"].map(limit);
    assert_eq!(limits, ["500 GB", "1.5 TB", "20 GB", "1 GB", "lots"]);
}

#[test]
fn numbers_can_be_read() {
    assert_eq!(
        [7, 421, 6212, 1_234_567].map(number)[2..],
        ["6,212", "1,234,567"]
    );
    assert_eq!(
        [1, 43].map(|n| count(n, "output")),
        ["1 output", "43 outputs"]
    );
    assert_eq!(
        ["30d", "1w", "2m", ""].map(age),
        ["30 days", "1 week", "2m", ""]
    );
    assert_eq!(sentence("a newer commit"), "A newer commit");
}
