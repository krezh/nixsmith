//! Checks which workspace crate may depend on which.

mod rules;
mod violations;

pub use rules::ALLOWED;
pub use violations::{Dependencies, violations};
