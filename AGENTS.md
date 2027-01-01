# Nixsmith

Kubernetes-native CI for Nix, with a distributed builder and a cache.

## Commands

- `devenv test` runs formatting, lints and all tests, and starts the PostgreSQL they need. For `cargo test` by hand, run `devenv up` first.
- `e2e` runs the end-to-end tests in `tests/e2e`, in virtual machines. Needs KVM. `e2e cache` runs only one part: `builds`, `cache` or `memory`. Each part needs 8 GB of memory.
- `cluster` starts the same machines to work with by hand: two Kubernetes nodes, PostgreSQL, S3 and Forgejo. Ctrl-C removes them.
- `nix flake check path:.` runs everything with Nix, including the end-to-end tests.
- `cargo run -p nixsmith-eval --example evaluate -- path:tests/e2e/flake` evaluates a flake the way a pod does. Needs Nix. Lix does not work yet.
- `cargo run -p nixsmith-engine --example build -- <store> <.drv file> [inputs...]` builds the way a pod does. Needs Nix. Lix does not work yet.
- `trunk build` in `crates/web` builds the web UI. Its tests and `cargo run -p nixsmith-web --example preview` show the last one built.
- `cargo run -p nixsmith-k8s --example write_definitions` updates `deploy/chart/crds` after a change to the resource types.

## Structure

- One crate per responsibility, in `crates/`. Add a crate when a task needs it.
- `nixsmith-core` holds shared types and rules. It depends on no other workspace crate, and has no network, database or Kubernetes code.
- `crates/structure/src/rules.rs` lists which crate may depend on which. The tests fail on anything else.
- Parts with several versions sit behind a trait: git hosts, the build engine and storage. Do not add a trait for something with one version, unless a test needs it.
- Scheduling decisions are plain functions over data.
- Only the binaries connect the parts, and each includes only the crates it needs.
- Small files named after what they do. `lib.rs` and `mod.rs` only collect: `mod` lines and `pub use`.

## Limits

- No SSH anywhere.
- Works on any Kubernetes cluster. Nothing may depend on one distribution, storage system or network plugin.
