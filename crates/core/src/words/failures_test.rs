use super::*;

fn with_log(log: &str) -> String {
    format!("builder failed with exit code 2.\nLast 9 log lines:\n{log}")
}

#[test]
fn the_error_in_the_log_says_what_went_wrong() {
    for (log, expected) in [
        (
            "> compiling\n> main.c:41:5: error: no such function\n> make: *** [main.o] Error 1",
            "main.c:41:5: error: no such function",
        ),
        (
            "> running 2 tests\n> test reads ... FAILED\n> test result",
            "test reads ... FAILED",
        ),
        (
            "> error[E0425]: not found\n> more",
            "error[E0425]: not found",
        ),
        (
            "> checking\n> 0 errors\n> cards.rs differs\n>",
            "cards.rs differs",
        ),
    ] {
        assert_eq!(failure(&with_log(log)), expected);
    }
}

#[test]
fn without_a_log_the_reason_is_what_nix_says() {
    assert_eq!(failure("glibc failed"), "Glibc failed");
    assert_eq!(failure(&with_log(">")), "Builder failed with exit code 2.");
}
