use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::{
    Container, EmptyDirVolumeSource, EnvVar, EnvVarSource, PodSpec, ResourceFieldSelector,
    ResourceRequirements, SeccompProfile, SecretVolumeSource, SecurityContext,
    TopologySpreadConstraint, Volume, VolumeMount,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;
use nixsmith_core::TrustLevel;

use crate::{BuilderPolicySpec, PodLimits};

pub(crate) const CONTAINER: &str = "worker";
pub(crate) const JOB_KEY: &str = "job.json";
const JOB_FOLDER: &str = "/run/nixsmith";
const WORK_FOLDER: &str = "/work";

/// What a pod runs and with which limits.
#[derive(Clone, Debug)]
pub struct PodSettings {
    pub image: String,
    pub policy: BuilderPolicySpec,
    pub resources: ResourceRequirements,
    /// How far its memory may grow while it runs.
    pub max_memory: Option<String>,
    pub timeout_seconds: i64,
    /// Which pods give way when a node is full.
    pub priority_class: Option<String>,
    /// Decides what the pod may reach.
    pub trust: TrustLevel,
    /// Only possible for trusted code.
    pub privileged: bool,
}

impl PodSettings {
    pub fn new(
        image: &str,
        policy: &BuilderPolicySpec,
        limits: &PodLimits,
        trust: TrustLevel,
    ) -> Self {
        let timeout = limits.timeout.as_deref();
        Self {
            image: image.into(),
            policy: policy.clone(),
            resources: limits.resources.clone().unwrap_or_default(),
            max_memory: limits.max_memory.clone(),
            timeout_seconds: timeout.and_then(seconds).unwrap_or(60 * 60),
            priority_class: None,
            trust,
            privileged: policy.privileged && trust == TrustLevel::Trusted,
        }
    }
}

/// Reads times such as `90m` and `2h`.
fn seconds(text: &str) -> Option<i64> {
    let (number, unit) = text.split_at_checked(text.len().checked_sub(1)?)?;
    let number: i64 = number.parse().ok()?;
    match unit {
        "m" => number.checked_mul(60),
        "h" => number.checked_mul(60 * 60),
        _ => None,
    }
}

/// A pod in which Nix can build in its sandbox, without being privileged and without access to
/// Kubernetes.
pub(crate) fn pod_spec(
    secret: &str,
    settings: &PodSettings,
    labels: &BTreeMap<String, String>,
) -> PodSpec {
    let policy = &settings.policy;
    let seccomp_profile = match policy.seccomp_profile.as_str() {
        "Unconfined" => SeccompProfile {
            type_: "Unconfined".into(),
            localhost_profile: None,
        },
        profile => SeccompProfile {
            type_: "Localhost".into(),
            localhost_profile: Some(profile.into()),
        },
    };
    let mount = |name: &str, path: &str, read_only| VolumeMount {
        name: name.into(),
        mount_path: path.into(),
        read_only: Some(read_only),
        ..VolumeMount::default()
    };
    let variable = |name: &str, value: &str| EnvVar {
        name: name.into(),
        value: Some(value.into()),
        ..EnvVar::default()
    };
    let memory_limit = EnvVar {
        name: "MEMORY_LIMIT".into(),
        value: None,
        value_from: Some(EnvVarSource {
            resource_field_ref: Some(ResourceFieldSelector {
                resource: "limits.memory".into(),
                ..ResourceFieldSelector::default()
            }),
            ..EnvVarSource::default()
        }),
    };
    PodSpec {
        restart_policy: Some("Never".into()),
        host_users: Some(false),
        automount_service_account_token: Some(false),
        enable_service_links: Some(false),
        active_deadline_seconds: Some(settings.timeout_seconds),
        priority_class_name: settings.priority_class.clone(),
        // Builds use much of a node, so they go to different ones as long as there is a choice.
        topology_spread_constraints: Some(vec![TopologySpreadConstraint {
            max_skew: 1,
            topology_key: "kubernetes.io/hostname".into(),
            when_unsatisfiable: "ScheduleAnyway".into(),
            label_selector: Some(LabelSelector {
                match_labels: Some(labels.clone()),
                ..LabelSelector::default()
            }),
            ..TopologySpreadConstraint::default()
        }]),
        node_selector: Some(policy.node_selector.clone()),
        tolerations: Some(policy.tolerations.clone()),
        containers: vec![Container {
            name: CONTAINER.into(),
            image: Some(settings.image.clone()),
            env: Some(vec![
                variable("HOME", WORK_FOLDER),
                variable("NIX_CONF_DIR", &format!("{WORK_FOLDER}/nix")),
                memory_limit,
            ]),
            resources: Some(settings.resources.clone()),
            security_context: Some(SecurityContext {
                privileged: settings.privileged.then_some(true),
                proc_mount: Some("Unmasked".into()),
                seccomp_profile: Some(seccomp_profile),
                ..SecurityContext::default()
            }),
            volume_mounts: Some(vec![
                mount("job", JOB_FOLDER, true),
                mount("work", WORK_FOLDER, false),
            ]),
            ..Container::default()
        }],
        volumes: Some(vec![
            Volume {
                name: "job".into(),
                secret: Some(SecretVolumeSource {
                    secret_name: Some(secret.into()),
                    ..SecretVolumeSource::default()
                }),
                ..Volume::default()
            },
            Volume {
                name: "work".into(),
                empty_dir: Some(EmptyDirVolumeSource::default()),
                ..Volume::default()
            },
        ]),
        ..PodSpec::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> BuilderPolicySpec {
        serde_json::from_str("{}").unwrap()
    }

    #[test]
    fn times_are_read() {
        assert_eq!(seconds("90m"), Some(5400));
        assert_eq!(seconds("2h"), Some(7200));
        assert_eq!(seconds("2d"), None);
        assert_eq!(seconds(""), None);
    }

    #[test]
    fn a_pod_has_no_access_to_the_cluster_or_the_host() {
        let spec = spec(&policy(), TrustLevel::Trusted);
        assert_eq!(spec.automount_service_account_token, Some(false));
        assert_eq!(spec.host_users, Some(false));
        assert_eq!(privileged(&spec), None);
    }

    #[test]
    fn untrusted_code_never_runs_in_a_privileged_pod() {
        let policy = serde_json::from_str(r#"{"privileged": true}"#).unwrap();
        assert_eq!(privileged(&spec(&policy, TrustLevel::Trusted)), Some(true));
        assert_eq!(privileged(&spec(&policy, TrustLevel::Untrusted)), None);
    }

    fn spec(policy: &BuilderPolicySpec, trust: TrustLevel) -> PodSpec {
        let settings = PodSettings::new("x", policy, &PodLimits::default(), trust);
        pod_spec("secret", &settings, &BTreeMap::new())
    }

    fn privileged(spec: &PodSpec) -> Option<bool> {
        spec.containers[0].security_context.as_ref()?.privileged
    }
}
