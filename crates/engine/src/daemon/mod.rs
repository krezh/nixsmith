//! Nix's own daemon, over its protocol.

mod connection;
mod nix_daemon;
mod operations;

pub use nix_daemon::NixDaemon;
