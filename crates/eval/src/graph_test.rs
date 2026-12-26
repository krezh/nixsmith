use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use nixsmith_core::{ContentAddressError, DerivationError};

use super::*;

const LONGEST: Duration = Duration::from_secs(10);

fn path(name: impl std::fmt::Display) -> StorePath {
    format!("{}-{name}.drv", "0".repeat(32)).parse().unwrap()
}

/// On a runtime with one thread, as if the others were busy.
#[tokio::test]
async fn heartbeats_go_on_while_files_are_read() {
    let (alive, is_alive) = channel();
    let graph = Graph::read(vec![path("a")], move |_| {
        let heartbeat = is_alive.recv_timeout(LONGEST);
        heartbeat.map_err(io::Error::other)?;
        Ok(Vec::new())
    });
    let (graph, sent) = tokio::join!(graph, async move { alive.send(()) });
    sent.unwrap();
    assert!(graph.unwrap().unusable.contains_key(&path("a")));
}

/// A derivation of at least this size, and its path.
fn recipe(size: usize) -> (StorePath, Vec<u8>) {
    let filler = "x".repeat(size);
    let out = format!("/nix/store/{}-out", "0".repeat(32));
    let recipe = format!(
        r#"Derive([("out","{out}","","")],[],[],"x86_64-linux","/bin/sh",[],[("filler","{filler}"),("out","{out}")])"#
    );
    let recipe = recipe.into_bytes();
    // The path depends on the contents, and the error says which one is right.
    let error = Derivation::read(&path("x"), &recipe).unwrap_err();
    let DerivationError::Path(ContentAddressError::WrongPath(right)) = error else {
        panic!("{error}")
    };
    (right.parse().unwrap(), recipe)
}

#[test]
fn a_huge_derivation_only_fails_what_needs_it() {
    let huge = recipe(DerivationStream::MAX_CONTENTS);
    let small = recipe(1);
    let mut graph = Graph::default();
    for (path, contents) in [&huge, &small] {
        graph.add(path, |_| Ok(contents.clone())).unwrap();
    }
    assert_eq!(graph.order, [small.0]);
    let reason = &graph.unusable[&huge.0];
    assert!(reason.ends_with("is larger than 16 MiB"), "{reason}");
}

/// Copying everything that is known for each of them would take minutes.
#[test]
fn many_outputs_do_not_take_long() {
    let start = Instant::now();
    let mut graph = Graph::default();
    for number in 0..40_000 {
        graph.add(&path(number), |_| Ok(Vec::new())).unwrap();
        assert!(start.elapsed() < LONGEST, "only {number} in that time");
    }
    assert_eq!(graph.unusable.len(), 40_000);
}
