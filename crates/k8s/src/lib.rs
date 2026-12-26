//! Nixsmith's Kubernetes resources, watching them, and the pods that do the work.

mod conditions;
mod growth;
mod limits;
mod pod_spec;
mod pods;
mod quantity;
mod resources;
mod review;
mod secrets;
mod status;
mod watch;

pub use conditions::{NewCondition, update_conditions};
pub use pod_spec::PodSettings;
pub use pods::{FoundPod, PodPhase, WorkerPods};
pub use resources::*;
pub use review::{Resources, Review, review};
pub use secrets::read_secret;
pub use status::{set_cache_status, set_repository_status};
pub use watch::{ChangeStream, Watched, watch, watch_secrets};
