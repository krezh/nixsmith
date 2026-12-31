use std::collections::BTreeMap;

use evix::{Derivation as Found, EvalError};

use super::*;

const PATH: &str = "16bpk6zklr5cx1c0547pbcvmizhv8b1r-kvm.drv";
/// Made by Nix.
const NEEDS_KVM: &str = r#"Derive([("out","/nix/store/bx1f5npl4rbcijh05mq3wfz7hv1sh7qw-kvm","","")],[],[],"x86_64-linux","/bin/sh",["-c","echo > $out"],[("builder","/bin/sh"),("name","kvm"),("out","/nix/store/bx1f5npl4rbcijh05mq3wfz7hv1sh7qw-kvm"),("requiredSystemFeatures","kvm"),("system","x86_64-linux")])"#;

fn read(event: Event, features: &[&str]) -> Result<Option<Output>, EvaluationError> {
    let features: Vec<String> = features.iter().map(ToString::to_string).collect();
    let offer = Offer {
        systems: &["x86_64-linux".into()],
        features: &features,
        memory: 3072,
    };
    offer.output(event, |_| Ok(NEEDS_KVM.into()))
}

fn output(event: Event) -> Option<Output> {
    read(event, &[]).unwrap()
}

fn path(names: &[&str]) -> Vec<String> {
    let names = ["flake"].iter().chain(names);
    names.map(ToString::to_string).collect()
}

fn found(names: &[&str], system: &str) -> Event {
    Event::Derivation(Found {
        attr: String::new(),
        attr_path: path(names),
        name: "kvm".into(),
        system: system.into(),
        drv_path: format!("/nix/store/{PATH}"),
        outputs: BTreeMap::new(),
        meta: None,
        input_drvs: BTreeMap::new(),
        constituents: None,
        gc_root_error: None,
    })
}

fn failed(names: &[&str], error: &str) -> Event {
    Event::Error(EvalError {
        attr: String::new(),
        attr_path: path(names),
        error: error.into(),
        fatal: false,
    })
}

#[test]
fn a_working_output_has_its_derivation() {
    let names = ["packages", "x86_64-linux", "kvm"];
    let expected = Output::Found {
        attribute: "packages.x86_64-linux.kvm".into(),
        derivation: PATH.parse().unwrap(),
    };
    let event = || found(&names, "x86_64-linux");
    assert_eq!(read(event(), &["kvm"]).unwrap(), Some(expected));
    let skipped = output(event());
    assert!(matches!(skipped, Some(Output::Skipped { reason, .. }) if reason.ends_with("kvm")));
}

#[test]
fn a_made_up_derivation_only_fails_its_output() {
    let offer = Offer {
        systems: &["x86_64-linux".into()],
        features: &[],
        memory: 3072,
    };
    let missing = |_: &StorePath| Err(io::ErrorKind::NotFound.into());
    let event = found(&["packages", "x86_64-linux", "kvm"], "x86_64-linux");
    let output = offer.output(event, missing).unwrap();
    assert!(matches!(output, Some(Output::Failed { .. })));
}

#[test]
fn errors_belong_to_their_output() {
    for (names, attribute) in [
        (&["packages"][..], "packages"),
        (
            &["nixosConfigurations", "mars.example"],
            "nixosConfigurations.\"mars.example\"",
        ),
        // Not the same as one name with a dot.
        (
            &["nixosConfigurations", "\"a", "b\""],
            r#"nixosConfigurations."\"a"."b\"""#,
        ),
    ] {
        let expected = Output::Failed {
            attribute: attribute.into(),
            reason: "error: no".into(),
        };
        assert_eq!(output(failed(names, "error: no")), Some(expected));
    }
}

#[test]
fn an_error_of_the_flake_itself_is_none_of_an_output() {
    for (error, expected) in [
        ("Unknown error: error: no", "error: no"),
        (
            "Unknown error: \u{1b}[31;1merror:\u{1b}[0m\n       … while it runs\n\n       \
             \u{1b}[31;1merror:\u{1b}[0m no\n       at flake.nix:2:1",
            "error: no\n       at flake.nix:2:1",
        ),
    ] {
        let error = read(failed(&[], error), &[]).unwrap_err();
        assert!(matches!(error, EvaluationError::Flake(reason) if reason == expected));
    }
}

#[test]
fn other_systems_are_skipped() {
    for event in [
        failed(&["checks", "riscv64-linux"], "skipped"),
        failed(&["checks", "riscv64-linux", "x"], "skipped"),
        found(&["nixosConfigurations", "mars"], "riscv64-linux"),
    ] {
        let skipped = output(event);
        assert!(
            matches!(skipped, Some(Output::Skipped { reason, .. }) if reason.contains("riscv64"))
        );
    }
}

fn reason(error: &str) -> String {
    match output(failed(&["packages", "x86_64-linux", "x"], error)) {
        Some(Output::Failed { reason, .. }) => reason,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_error_is_shown_the_way_nix_writes_it() {
    let thrown = "Unknown error: error:\n       … while it runs\n\n       error: broken";
    assert_eq!(reason(thrown), &thrown["Unknown error: ".len()..]);
    let overflow = "Evaluation error: [nix::StackOverflowError] stack overflow";
    assert_eq!(reason(overflow), "stack overflow");
    let no_package = "Unknown error: error:\n       … while it runs\n\n       \
                      \u{1b}[31;1merror:\u{1b}[0m it is not a package";
    assert_eq!(reason(no_package), "It is not a package");
}

#[test]
fn too_little_memory_is_told_apart_from_other_problems() {
    let crash = "worker local failed: Premature end of file (status: signal: 6 (SIGABRT))\n\
                 worker stderr:\n\
                 fatal runtime error: Rust cannot catch foreign exceptions, aborting";
    let expected = "Its evaluation needs more than 3072 MiB of memory";
    assert_eq!(reason(crash), expected);
    assert_eq!(reason("Unknown error: std::bad_alloc"), expected);
    let in_context = "reading .name: Unknown error: std::bad_alloc";
    assert_eq!(reason(in_context), expected);
    let in_rust = "worker local failed: gone\nworker stderr:\nmemory allocation of 9 bytes failed";
    assert_eq!(reason(in_rust), expected);
    let other = "worker local failed: gone\nworker stderr:\ntrace: std::bad_alloc\nstack overflow";
    assert_eq!(reason(other), other);
    // A flake can write anything.
    let written = "Unknown error: error: std::bad_alloc";
    assert_eq!(reason(written), "error: std::bad_alloc");
}
