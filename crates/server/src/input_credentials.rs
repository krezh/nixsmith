use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use kube::{Client, ResourceExt};
use nixsmith_k8s::{NewCondition, Reference, Repository, read_secret};
use tracing::warn;

use crate::repo_checks::Reports;

/// What Nix needs to read private flake inputs. Never log this.
#[derive(Default)]
pub struct InputCredentials {
    pub access_tokens: Option<String>,
    pub netrc: Option<String>,
}

/// Why a secret cannot be used.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InputProblem {
    #[error("Secret \"{0}\" does not exist")]
    NotFound(String),
    #[error("Secret \"{0}\" has neither \"access-tokens\" nor \"netrc\"")]
    Empty(String),
}

impl InputProblem {
    fn reason(&self) -> &'static str {
        match self {
            Self::NotFound(_) => "SecretNotFound",
            Self::Empty(_) => "SecretEmpty",
        }
    }
}

pub async fn read_inputs(
    client: &Client,
    Reference { name }: &Reference,
) -> Result<Result<InputCredentials, InputProblem>, kube::Error> {
    Ok(credentials(name, read_secret(client, name).await?))
}

fn credentials(
    name: &str,
    secret: Option<BTreeMap<String, String>>,
) -> Result<InputCredentials, InputProblem> {
    let mut secret = secret.ok_or_else(|| InputProblem::NotFound(name.into()))?;
    let mut take = |key| {
        let value: Option<String> = secret.remove(key);
        value.filter(|value| !value.trim().is_empty())
    };
    let found = InputCredentials {
        access_tokens: take("access-tokens"),
        netrc: take("netrc"),
    };
    match found.access_tokens.is_some() || found.netrc.is_some() {
        true => Ok(found),
        false => Err(InputProblem::Empty(name.into())),
    }
}

/// The Repository resources whose credentials for private inputs are missing. Their trusted
/// evaluations wait, since without them they would fail for a reason that explains nothing.
#[derive(Default)]
pub struct MissingCredentials(pub HashSet<String>);

impl MissingCredentials {
    /// Also reports it on the resources. If Kubernetes does not answer, the last answer counts.
    /// Returns false then, to try it again later.
    pub async fn update(
        &mut self,
        client: &Client,
        repositories: &[Arc<Repository>],
        reports: &Reports,
    ) -> bool {
        let is_defined = |name: &String| repositories.iter().any(|r| r.name_any() == *name);
        self.0.retain(is_defined);
        let mut is_complete = true;
        for repository in repositories {
            let name = repository.name_any();
            let problem = match &repository.spec.input_credentials_secret_ref {
                None => None,
                Some(reference) => match read_inputs(client, reference).await {
                    Ok(found) => found.err(),
                    Err(error) => {
                        warn!(%error, name, "could not read the credentials for inputs, retrying");
                        is_complete = false;
                        continue;
                    }
                },
            };
            reports.set(&name, vec![condition(problem.as_ref())]);
            match problem {
                Some(_) => self.0.insert(name),
                None => self.0.remove(&name),
            };
        }
        is_complete
    }
}

fn condition(problem: Option<&InputProblem>) -> NewCondition {
    NewCondition {
        type_: "InputsReady",
        status: problem.is_none(),
        reason: problem.map_or("Ready", InputProblem::reason),
        message: match problem {
            Some(problem) => format!("{problem}, so trusted builds wait"),
            None => "No credentials for private inputs are missing".into(),
        },
    }
}

#[cfg(test)]
#[path = "input_credentials_test.rs"]
mod tests;
