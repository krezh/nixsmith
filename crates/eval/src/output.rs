use std::collections::BTreeSet;

use nixsmith_core::{StorePath, shorten_reason};
use serde::Deserialize;

/// A flake output, and what evaluating it gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Found {
        attribute: String,
        derivation: StorePath,
    },
    Failed {
        attribute: String,
        reason: String,
    },
    Skipped {
        attribute: String,
        reason: String,
    },
}

/// A line of nix-eval-jobs.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Line {
    attr: String,
    attr_path: Vec<String>,
    error: Option<String>,
    drv_path: Option<StorePath>,
    system: Option<String>,
    #[serde(default)]
    required_system_features: BTreeSet<String>,
}

impl Line {
    pub fn into_output(self, systems: &[String], features: &[String]) -> Output {
        let attribute = self.attr;
        // Outputs for other systems were not evaluated at all.
        let system = self.system.or_else(|| match self.attr_path.as_slice() {
            [kind, system, ..] if kind != "nixosConfigurations" => Some(system.clone()),
            _ => None,
        });
        if let Some(system) = system.filter(|system| !systems.contains(system)) {
            let reason = format!("No builder supports the system {system}");
            return Output::Skipped { attribute, reason };
        }
        let mut required = self.required_system_features.iter();
        if let Some(feature) = required.find(|feature| !features.contains(feature)) {
            let reason = format!("No builder offers the feature {feature}");
            return Output::Skipped { attribute, reason };
        }
        match (self.drv_path, self.error) {
            (Some(derivation), None) => Output::Found {
                attribute,
                derivation,
            },
            (_, error) => Output::Failed {
                attribute,
                reason: shorten_reason(error.as_deref().unwrap_or("It has no derivation")),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(line: &str) -> Output {
        let line: Line = serde_json::from_str(line).unwrap();
        line.into_output(&["x86_64-linux".into()], &["big-parallel".into()])
    }

    #[test]
    fn a_working_output_has_its_derivation() {
        let line = r#"{"attr":"packages.x86_64-linux.good","attrPath":["packages","x86_64-linux","good"],"constituents":[],"drvPath":"/nix/store/glabp2d1af1qvw92r9p8xb94r7j8hggx-good.drv","globConstituents":false,"name":"good","namedConstituents":[],"outputs":{"out":"/nix/store/03cvb3bv554f6lnmcz6jkb89zq2izrcs-good"},"requiredSystemFeatures":["big-parallel"],"stats":{"allocBytes":1312,"wallMs":0},"storeDir":"/nix/store","system":"x86_64-linux"}"#;
        let expected = Output::Found {
            attribute: "packages.x86_64-linux.good".into(),
            derivation: "glabp2d1af1qvw92r9p8xb94r7j8hggx-good.drv".parse().unwrap(),
        };
        assert_eq!(output(line), expected);
        let skipped = output(&line.replace("[\"big-parallel\"]", "[\"kvm\"]"));
        assert!(matches!(skipped, Output::Skipped { reason, .. } if reason.ends_with("kvm")));
    }

    #[test]
    fn errors_belong_to_their_output() {
        for path in [r#"["packages"]"#, r#"["nixosConfigurations","mars"]"#] {
            let line = format!(r#"{{"attr":"x","attrPath":{path},"error":"error: no"}}"#);
            let reason = "error: no".into();
            let attribute = "x".into();
            assert_eq!(output(&line), Output::Failed { attribute, reason });
        }
    }

    #[test]
    fn other_systems_are_skipped() {
        for path in [
            r#"["checks","riscv64-linux"]"#,
            r#"["checks","riscv64-linux","x"]"#,
        ] {
            let line = format!(r#"{{"attr":"x","attrPath":{path},"error":"skipped"}}"#);
            let skipped = output(&line);
            assert!(
                matches!(skipped, Output::Skipped { reason, .. } if reason.contains("riscv64"))
            );
        }
    }
}
