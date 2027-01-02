//! How the web UI and the command line program say things, so that both use the same words.

mod amounts;
mod builds;
mod failures;
mod names;
mod output_name;
mod quotes;
mod states;
mod version;

pub use amounts::{age, ago, count, duration, limit, number, sentence, share, size, stopwatch};
pub use builds::{
    built_so_far, first_line, from, newest, origin, outcome, short_commit, split_number,
    split_title, summary, time, title,
};
pub use failures::failure;
pub use names::{NAMES, output_names, several};
pub use output_name::OutputName;
pub use quotes::quotes;
pub use states::{build_state, work_state};
pub use version::{nixos_version, version};
