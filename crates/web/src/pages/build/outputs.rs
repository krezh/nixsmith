use std::collections::BTreeSet;

use nixsmith_core::views::{BuildDetails, OutputDetails, PodDetails, WorkState};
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
        match self.details.state {
            WorkState::Waiting if self.pod().is_some() => Look::Running,
            state => state.shown().0,
        }
    }

    /// The one that works on it now. It can build something that the output needs, while the
    /// output itself still waits.
    fn pod(&self) -> Option<&PodDetails> {
        let mut pods = self.details.progress.pods.iter();
        pods.find(|pod| pod.is_running && pod.node.is_some())
    }

    /// Since when its pod gets what the next derivation needs. Nothing if it does not.
    pub fn downloads_since(&self) -> Option<i64> {
        let pod = self.pod()?;
        let steps = &self.details.progress.steps;
        let is_building = steps.iter().any(|step| step.state == WorkState::Building);
        if self.details.state != WorkState::Waiting || is_building {
            return None;
        }
        let finished = steps.iter().filter_map(|step| step.finished_at).max();
        Some(pod.started_at.max(finished.unwrap_or_default()))
    }

    /// Nothing had to be built for it.
    pub fn is_cached(&self) -> bool {
        self.details.was_in_cache && self.look() == Look::Done
    }

    pub fn is_running(&self) -> bool {
        self.look() == Look::Running
    }
}

/// In the order of the server.
pub fn named(details: &BuildDetails) -> Vec<Named> {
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
    all.collect()
}

/// Those with this text in their name. What needs attention comes first.
pub fn outputs(details: &BuildDetails, find: &str) -> Vec<Named> {
    let mut found: Vec<Named> = named(details)
        .into_iter()
        .filter(|named| named.details.attribute.to_lowercase().contains(find))
        .collect();
    found.sort_by_key(|named| match named.look() {
        Look::Bad => 0,
        Look::Running => 1,
        Look::Waiting => 2,
        Look::Off => 3,
        Look::Done => 4,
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

/// Such as `5 building, 2 downloading, 5 waiting, 28 built`.
pub fn counts(outputs: &[Named]) -> String {
    let words = |output: &Named| match output.details.state {
        WorkState::Failed | WorkState::DependencyFailed => "failed",
        WorkState::Waiting if output.downloads_since().is_some() => "downloading",
        WorkState::Waiting if !output.is_running() => "waiting",
        WorkState::Waiting | WorkState::Building => "building",
        WorkState::Cancelled => "cancelled",
        WorkState::Skipped => "not built",
        WorkState::Succeeded => "built",
    };
    let order = [
        "failed",
        "building",
        "downloading",
        "waiting",
        "cancelled",
        "not built",
        "built",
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
