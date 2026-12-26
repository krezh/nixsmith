use std::process::Command;

use nixsmith_structure::{ALLOWED, Dependencies, violations};
use serde_json::Value;

fn workspace_dependencies() -> Dependencies {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--offline", "--format-version=1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo metadata runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).expect("valid metadata");
    let packages = metadata["packages"].as_array().expect("packages");
    packages
        .iter()
        .map(|package| {
            let local = package["dependencies"]
                .as_array()
                .expect("dependencies")
                .iter()
                .filter(|dependency| dependency["path"].is_string())
                .map(name)
                .collect();
            (name(package), local)
        })
        .collect()
}

fn name(value: &Value) -> String {
    value["name"].as_str().expect("name").to_string()
}

#[test]
fn crates_depend_only_on_what_the_rules_allow() {
    let found = violations(ALLOWED, &workspace_dependencies());
    assert!(found.is_empty(), "{}", found.join("\n"));
}
