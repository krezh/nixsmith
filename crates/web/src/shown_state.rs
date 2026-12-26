use nixsmith_core::views::{BuildState, WorkState};
use nixsmith_core::words;

/// The five looks that a state can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Done,
    Running,
    Bad,
    Waiting,
    Off,
}

impl Look {
    pub fn class(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Running => "run",
            Self::Bad => "bad",
            Self::Waiting => "wait",
            Self::Off => "off",
        }
    }

    /// The color of the band at the top.
    pub fn band(self) -> &'static str {
        match self {
            Self::Running => "run",
            Self::Bad => "bad",
            _ => "idle",
        }
    }
}

/// How a state looks, and its name.
pub trait Shown {
    fn shown(self) -> (Look, &'static str);
}

impl Shown for BuildState {
    fn shown(self) -> (Look, &'static str) {
        let look = match self {
            Self::Queued => Look::Waiting,
            Self::Evaluating | Self::Building => Look::Running,
            Self::Succeeded => Look::Done,
            Self::Failed => Look::Bad,
            Self::Cancelled | Self::NotAllowed => Look::Off,
        };
        (look, words::build_state(self))
    }
}

impl Shown for WorkState {
    fn shown(self) -> (Look, &'static str) {
        let look = match self {
            Self::Waiting => Look::Waiting,
            Self::Building => Look::Running,
            Self::Succeeded => Look::Done,
            Self::Failed | Self::DependencyFailed => Look::Bad,
            Self::Cancelled | Self::Skipped => Look::Off,
        };
        (look, words::work_state(self))
    }
}
