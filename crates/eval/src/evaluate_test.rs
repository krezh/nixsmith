use std::cell::Cell;

use tokio::io::repeat;

use super::*;

const LONG: u64 = 40 * 1024 * 1024;

fn evaluation() -> Evaluation {
    Evaluation {
        flake: String::new(),
        kinds: vec![],
        systems: vec!["x86_64-linux".into()],
        features: vec![],
        workers: 1,
        memory: 1,
    }
}

#[tokio::test]
async fn a_very_long_line_is_passed_on_in_pieces() {
    let (passed_on, longest) = (Cell::new(0), Cell::new(0));
    let log = |text: &str| {
        passed_on.set(passed_on.get() + text.len());
        longest.set(longest.get().max(text.len()));
    };
    let printed = repeat(b'x').take(LONG).chain(&b"\nerror: it failed\n"[..]);
    let last = pass_on(printed, &log).await.unwrap();
    assert_eq!(passed_on.get() as u64, LONG + 18);
    assert!(longest.get() <= MAX_PRINTED);
    // The end is where Nix says what the problem is.
    assert!(last.ends_with("x\nerror: it failed\n"));
    assert!(last.len() <= 2 * MAX_PRINTED);
}

#[tokio::test]
async fn an_endless_error_makes_the_flake_unusable() {
    let result = read_outputs(repeat(b'x').take(LONG), &evaluation()).await;
    let EvaluationError::Flake(problem) = result.unwrap_err() else {
        panic!("another pod would get the same");
    };
    assert_eq!(
        problem,
        "The name or error of an output is larger than 16 MiB"
    );
}

#[tokio::test]
async fn each_line_is_an_output() {
    let lines = r#"{"attr":"a","attrPath":["a"],"error":"no"}

{"attr":"b","attrPath":["b"],"error":"no"}"#;
    let outputs = read_outputs(lines.as_bytes(), &evaluation()).await.unwrap();
    let failed = |name: &str| Output::Failed {
        attribute: name.into(),
        reason: "no".into(),
    };
    assert_eq!(outputs.unwrap(), [failed("a"), failed("b")]);
}

#[tokio::test]
async fn half_a_line_is_not_a_problem_of_its_own() {
    let outputs = read_outputs(&br#"{"attr":"#[..], &evaluation()).await;
    assert!(outputs.unwrap().is_err());
}
