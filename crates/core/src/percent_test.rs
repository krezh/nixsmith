use super::*;

#[test]
fn nothing_special_is_left() {
    assert_eq!(percent_encode("a/ä \"b\"+c"), "a%2F%C3%A4%20%22b%22%2Bc");
}
