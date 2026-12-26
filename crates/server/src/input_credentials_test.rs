use super::*;

fn problem(secret: Option<&[(&str, &str)]>) -> Option<InputProblem> {
    let secret = secret.map(|entries| {
        let entries = entries.iter();
        entries
            .map(|(key, value)| ((*key).into(), (*value).into()))
            .collect()
    });
    credentials("inputs", secret).err()
}

#[test]
fn a_secret_needs_something_that_nix_can_use() {
    let empty = || Some(InputProblem::Empty("inputs".into()));
    assert_eq!(problem(None), Some(InputProblem::NotFound("inputs".into())));
    assert_eq!(problem(Some(&[])), empty());
    assert_eq!(problem(Some(&[("token", "x"), ("netrc", " \n")])), empty());
    assert_eq!(problem(Some(&[("netrc", "machine git")])), None);
    assert_eq!(problem(Some(&[("access-tokens", "github.com=x")])), None);
}

#[test]
fn the_condition_names_the_secret() {
    let missing = condition(Some(&InputProblem::NotFound("inputs".into())));
    assert_eq!((missing.status, missing.reason), (false, "SecretNotFound"));
    assert!(missing.message.contains("\"inputs\" does not exist"));
    assert!(condition(None).status);
}
