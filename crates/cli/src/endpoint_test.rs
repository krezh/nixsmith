use super::*;

#[test]
fn names_cannot_change_the_address() {
    assert_eq!(endpoint(&["builds", "12"], &[]), "builds/12");
    assert_eq!(
        endpoint(&["caches", "main", "names", "a/b?c#d"], &[]),
        "caches/main/names/a%2Fb%3Fc%23d"
    );
    assert_eq!(
        endpoint(&["builds"], &[("branch", "a&b=c"), ("limit", "20")]),
        "builds?branch=a%26b%3Dc&limit=20"
    );
}
