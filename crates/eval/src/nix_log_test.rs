use std::cell::RefCell;

use tracing::level_filters::LevelFilter;
use tracing::{debug, info};
use tracing_subscriber::layer::SubscriberExt;

use super::*;

#[test]
fn only_what_nix_prints_is_taken() {
    let (log, mut printed) = NixLog::new();
    let others = tracing_subscriber::fmt::layer().with_filter(LevelFilter::INFO);
    let subscriber = tracing_subscriber::registry()
        .with(others)
        .with(log.with_filter(OnlyNix));
    tracing::subscriber::with_default(subscriber, || {
        debug!(target: "evix::worker_process", worker = "local", stderr = %"warning: \"a\"", "worker stderr");
        info!(target: "evix::worker_process", worker = "local", "worker ready");
        info!(target: "nixsmith", stderr = %"another program", "stopped");
    });
    assert_eq!(finish(&mut printed), ["warning: \"a\""]);
}

#[test]
fn a_flood_of_lines_is_cut_short() {
    let (log, mut printed) = NixLog::new();
    let subscriber = tracing_subscriber::registry().with(log.with_filter(OnlyNix));
    tracing::subscriber::with_default(subscriber, || {
        for _ in 0..MAX_WAITING + 7 {
            debug!(target: "evix::worker_process", stderr = %"trace: a", "worker stderr");
        }
    });
    let lines = finish(&mut printed);
    assert_eq!(lines.len(), MAX_WAITING + 1);
    assert!(lines.last().unwrap().starts_with("[7 lines "));
}

fn finish(printed: &mut NixLines) -> Vec<String> {
    let lines = RefCell::new(Vec::new());
    printed.finish(&|line| lines.borrow_mut().push(line.to_owned()));
    lines.into_inner()
}
