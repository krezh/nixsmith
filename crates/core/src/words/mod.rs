//! How the web UI and the command line program say things, so that both use the same words.

mod amounts;
mod builds;
mod output_name;
mod states;

pub use amounts::{age, ago, count, duration, limit, number, sentence, share, size};
pub use builds::{
    built_so_far, first_line, from, newest, origin, outcome, percent, short_commit, summary, time,
    title,
};
pub use output_name::OutputName;
pub use states::{build_state, work_state};
