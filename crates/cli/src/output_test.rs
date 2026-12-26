use super::*;

#[test]
fn a_failed_build_is_a_failure_even_if_nobody_reads_it() {
    assert!(!result(Err(Problem::Closed), false).unwrap());
    assert!(!result(Ok(()), false).unwrap());
    assert!(result(Err(Problem::Closed), true).unwrap());
    let full = Problem::Output(ErrorKind::StorageFull.into());
    assert!(result(Err(full), true).is_err());
}

#[test]
fn an_error_of_the_server_cannot_control_the_terminal() {
    let error = nixsmith_client::ServerError::Refused {
        status: reqwest::StatusCode::BAD_REQUEST,
        reason: "no branch \u{1b}[2J\u{1b}]52;c;AAAA\u{7}main".into(),
    };
    let mut said = Vec::new();
    say_to(&mut said, &Problem::from(error).with_causes());
    assert_eq!(said, b"no branch ]52;c;AAAAmain\n");
}

#[test]
fn nothing_can_control_the_terminal() {
    let text = "\u{1b}[31mred\u{1b}[0m\r\n\ttab \u{1b}]0;title\u{7} \u{9b}2J end\n";
    assert_eq!(safe_text(text), "red\n\ttab ]0;title 2J end\n");
}
