//! Login through the OIDC provider, for browsers and for the command line program.

mod callback;
mod logout;
mod pending;
mod problem;
mod program;
mod routes;
mod start;

pub use routes::routes;
