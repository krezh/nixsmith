//! Decides what runs, as plain functions over data.

mod bits;
mod choose;
mod judge;
mod needed_by;
mod order;
mod plan;
mod policy;
mod unsupported;

pub use choose::{Candidate, Limits, choose};
pub use judge::{
    ActiveAttempt, HEARTBEAT_LIMIT, PodState, START_LIMIT, Verdict, judge, judge_lost,
};
pub use order::MissingInputs;
pub use plan::{Plan, PlannedStep, StepKind, plan};
pub use policy::Demands;
pub use unsupported::blocked;
