use std::collections::BTreeMap;

/// Each workspace crate, with the workspace crates it depends on.
pub type Dependencies = BTreeMap<String, Vec<String>>;

/// Describes every crate without a rule and every dependency the rules forbid.
pub fn violations(allowed: &[(&str, &[&str])], actual: &Dependencies) -> Vec<String> {
    let mut found = Vec::new();
    for (name, dependencies) in actual {
        let Some((_, permitted)) = allowed.iter().find(|(known, _)| known == name) else {
            found.push(format!(
                "{name} has no entry in crates/structure/src/rules.rs"
            ));
            continue;
        };
        for dependency in dependencies {
            if !permitted.contains(&dependency.as_str()) {
                found.push(format!("{name} must not depend on {dependency}"));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: &[(&str, &[&str])] = &[("core", &[]), ("cache", &["core"])];

    fn actual(name: &str, dependencies: &[&str]) -> Dependencies {
        let dependencies = dependencies.iter().map(|d| d.to_string()).collect();
        BTreeMap::from([(name.to_string(), dependencies)])
    }

    #[test]
    fn allowed_dependency_passes() {
        assert!(violations(RULES, &actual("cache", &["core"])).is_empty());
    }

    #[test]
    fn forbidden_dependency_is_reported() {
        assert_eq!(
            violations(RULES, &actual("core", &["cache"])),
            ["core must not depend on cache"]
        );
    }

    #[test]
    fn crate_without_a_rule_is_reported() {
        assert_eq!(violations(RULES, &actual("new", &[])).len(), 1);
    }
}
