use crate::views::{BuildState, WorkState};

pub fn build_state(state: BuildState) -> &'static str {
    match state {
        BuildState::Queued => "Waiting",
        BuildState::Evaluating | BuildState::Building => "Building",
        BuildState::Succeeded => "Built",
        BuildState::Failed => "Failed",
        BuildState::Cancelled => "Cancelled",
        BuildState::NotAllowed => "Not built",
    }
}

pub fn work_state(state: WorkState) -> &'static str {
    match state {
        WorkState::Waiting => "Waiting",
        WorkState::Building => "Building",
        WorkState::Succeeded => "Built",
        WorkState::Failed | WorkState::DependencyFailed => "Failed",
        WorkState::Cancelled => "Cancelled",
        WorkState::Skipped => "Not built",
    }
}
