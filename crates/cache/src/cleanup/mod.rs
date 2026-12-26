//! Removes what nobody needs any more.

mod graph;
mod plan;
mod run;

pub(crate) use graph::Graph;
pub use run::{Cleaned, CleanupLimits, clean_up};
