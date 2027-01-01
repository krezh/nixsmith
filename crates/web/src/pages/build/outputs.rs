use std::collections::BTreeSet;

use nixsmith_core::views::{BuildDetails, OutputDetails, WorkState};
use nixsmith_core::words::OutputName;

use crate::shown_state::{Look, Shown as _};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    System,
    Check,
    Shell,
    Package,
    Other,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::System,
        Self::Check,
        Self::Shell,
        Self::Package,
        Self::Other,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::System => "Systems",
            Self::Check => "Checks",
            Self::Shell => "Dev shells",
            Self::Package => "Packages",
            Self::Other => "Other outputs",
        }
    }

    fn of(name: &OutputName) -> Self {
        match name.kind {
            "NixOS system" => Self::System,
            "Check" => Self::Check,
            "Dev shell" => Self::Shell,
            "Package" => Self::Package,
            _ => Self::Other,
        }
    }
}

/// An output with its name in parts.
#[derive(Clone, PartialEq)]
pub struct Named {
    pub details: OutputDetails,
    pub name: String,
    /// Only if the build has outputs for several.
    pub system: Option<String>,
    pub kind: Kind,
}

impl Named {
    pub fn look(&self) -> Look {
        self.details.state.shown().0
    }

    /// The styles of its state. What was built looks different from what was in a cache.
    pub fn class(&self) -> &'static str {
        match self.look() {
            Look::Done if self.details.was_in_cache => "hit",
            look => look.class(),
        }
    }

    pub fn is_running(&self) -> bool {
        self.look() == Look::Running
    }
}

/// Those with this text in their name. What needs attention comes first.
pub fn outputs(details: &BuildDetails, find: &str) -> Vec<Named> {
    let names = details.outputs.iter();
    let names: Vec<OutputName> = names.map(|o| OutputName::read(&o.attribute)).collect();
    let systems: BTreeSet<&str> = names.iter().filter_map(|n| n.system.as_deref()).collect();
    let has_several = systems.len() > 1;
    let all = details.outputs.iter().zip(&names);
    let all = all.map(|(output, name)| Named {
        details: output.clone(),
        name: name.name.clone(),
        system: name.system.clone().filter(|_| has_several),
        kind: Kind::of(name),
    });
    let mut found: Vec<Named> = all
        .filter(|named| named.details.attribute.to_lowercase().contains(find))
        .collect();
    found.sort_by_key(|named| match named.look() {
        Look::Bad => 0,
        Look::Running => 1,
        Look::Waiting => 2,
        Look::Off => 3,
        Look::Done if !named.details.was_in_cache => 4,
        Look::Done => 5,
    });
    found
}

/// The color of the line to several outputs.
pub fn look(outputs: &[Named]) -> Look {
    let has = |look| outputs.iter().any(|output| output.look() == look);
    let order = [Look::Bad, Look::Running, Look::Waiting, Look::Off];
    order
        .into_iter()
        .find(|look| has(*look))
        .unwrap_or(Look::Done)
}

/// Such as `5 building, 5 waiting, 28 from the cache`.
pub fn counts(outputs: &[Named]) -> String {
    let words = |output: &Named| match output.details.state {
        WorkState::Failed | WorkState::DependencyFailed => "failed",
        WorkState::Building => "building",
        WorkState::Waiting => "waiting",
        WorkState::Cancelled => "cancelled",
        WorkState::Skipped => "not built",
        WorkState::Succeeded if output.details.was_in_cache => "from the cache",
        WorkState::Succeeded => "built",
    };
    let order = [
        "failed",
        "building",
        "waiting",
        "cancelled",
        "not built",
        "built",
        "from the cache",
    ];
    let counts = order.map(|word| (outputs.iter().filter(|o| words(o) == word).count(), word));
    let counts = counts.into_iter().filter(|(count, _)| *count > 0);
    let texts = counts.map(|(count, word)| match count == outputs.len() {
        true if word != "built" && count > 1 => format!("all {count} {word}"),
        true if word != "built" => word.into(),
        _ => format!("{count} {word}"),
    });
    texts.collect::<Vec<_>>().join(", ")
}
