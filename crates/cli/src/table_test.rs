use super::*;

#[test]
fn columns_line_up_and_empty_ones_are_left_out() {
    let rows = [
        ["Built", "", "köln", "all\nof it"],
        ["Not built", "", "x", ""],
    ];
    let rows = rows.map(|row| row.map(String::from));
    assert_eq!(table(&rows), "Built      köln  all of it\nNot built  x\n");
}
