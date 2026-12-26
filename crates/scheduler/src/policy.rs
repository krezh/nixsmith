/// Nix builds these itself, on any system.
const BUILTIN: &str = "builtin";
const BIG_FEATURE: &str = "big-parallel";

/// What a derivation asks for.
#[derive(Clone, Copy, Debug)]
pub struct Demands<'a> {
    /// Such as `linux-6.18.2`.
    pub name: &'a str,
    pub system: &'a str,
    pub features: &'a [String],
}

impl Demands<'_> {
    /// Why no pod can build it, or nothing if one can.
    pub fn problem(&self, systems: &[String], features: &[String]) -> Option<String> {
        if self.system != BUILTIN && !systems.iter().any(|system| system == self.system) {
            return Some(format!("no builder for {}", self.system));
        }
        let missing = self.features.iter().find(|f| !features.contains(f))?;
        Some(format!("no builder offers {missing}"))
    }

    /// `big` has names with or without a version.
    pub fn is_big(&self, big: &[String]) -> bool {
        self.features.iter().any(|feature| feature == BIG_FEATURE)
            || big
                .iter()
                .any(|big| big == self.name || big == without_version(self.name))
    }
}

/// As Nix does it: the version starts after the first dash that no letter follows.
fn without_version(name: &str) -> &str {
    let mut dashes = name.match_indices('-');
    let version = dashes.find(|(position, _)| {
        let next = name[position + 1..].chars().next();
        next.is_some_and(|next| !next.is_ascii_alphabetic())
    });
    version.map_or(name, |(position, _)| &name[..position])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demands<'a>(name: &'a str, system: &'a str, features: &'a [String]) -> Demands<'a> {
        Demands {
            name,
            system,
            features,
        }
    }

    #[test]
    fn systems_and_features_have_to_be_offered() {
        let systems = ["x86_64-linux".to_string()];
        let kvm = ["kvm".to_string()];
        let problem =
            |system, needed, offered| demands("a", system, needed).problem(&systems, offered);
        assert_eq!(problem("x86_64-linux", &kvm, &kvm), None);
        assert_eq!(problem("builtin", &[], &[]), None);
        assert!(problem("aarch64-linux", &[], &[]).is_some());
        assert!(problem("x86_64-linux", &kvm, &[]).is_some());
    }

    #[test]
    fn big_derivations_are_named_or_say_so() {
        let big = ["linux".to_string(), "llvm-tblgen-21.1.7".to_string()];
        let is_big = |name| demands(name, "x86_64-linux", &[]).is_big(&big);
        assert!(is_big("linux-6.18.2") && is_big("linux") && is_big("llvm-tblgen-21.1.7"));
        assert!(!is_big("linux-headers-6.18") && !is_big("llvm-tblgen-21.1.8"));
        let features = ["big-parallel".to_string()];
        assert!(demands("a", "x86_64-linux", &features).is_big(&[]));
    }
}
