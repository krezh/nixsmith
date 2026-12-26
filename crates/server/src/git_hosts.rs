use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use kube::{Client, ResourceExt};
use nixsmith_forge::{App, Forgejo, GitHost, GitHub};
use nixsmith_k8s::{GitHostType, read_secret};
use tracing::warn;

/// The connections to the git hosts, by the name of their resource. Each one stays as long as its
/// settings do, since it keeps the tokens it got.
#[derive(Default)]
pub struct GitHosts(HashMap<String, (Settings, Arc<dyn GitHost>)>);

#[derive(PartialEq, Eq)]
struct Settings {
    type_: GitHostType,
    url: String,
    credentials: BTreeMap<String, String>,
}

impl GitHosts {
    /// If Kubernetes does not answer, the last known credentials stay in use for the same server.
    /// Returns false then, to try it again later.
    pub async fn update(
        &mut self,
        client: &Client,
        resources: &[Arc<nixsmith_k8s::GitHost>],
    ) -> bool {
        let mut is_complete = true;
        self.0
            .retain(|name, _| resources.iter().any(|host| host.name_any() == *name));
        for host in resources {
            let name = host.name_any();
            let credentials = read_secret(client, &host.spec.credentials_secret_ref.name).await;
            let settings = match credentials {
                Ok(credentials) => Settings {
                    type_: host.spec.type_,
                    url: host.spec.url.clone(),
                    credentials: credentials.unwrap_or_default(),
                },
                Err(error) => {
                    warn!(%error, name, "could not read the credentials of a git host, retrying");
                    is_complete = false;
                    // The old server must not stand in for the new one.
                    if let Some((known, _)) = self.0.get(&name)
                        && (known.type_, &known.url) != (host.spec.type_, &host.spec.url)
                    {
                        self.0.remove(&name);
                    }
                    continue;
                }
            };
            if self.0.get(&name).is_some_and(|(old, _)| *old == settings) {
                continue;
            }
            match connect(&settings, &name) {
                Ok(host) => {
                    self.0.insert(name, (settings, host));
                }
                Err(error) => warn!(%error, name, "could not set up HTTPS for a git host"),
            }
        }
        is_complete
    }

    pub fn all(&self) -> HashMap<String, Arc<dyn GitHost>> {
        let hosts = self.0.iter();
        hosts
            .map(|(name, (_, host))| (name.clone(), host.clone()))
            .collect()
    }
}

#[cfg(test)]
#[path = "git_hosts_test.rs"]
mod tests;

/// Without credentials, the host can still read public repos, and says itself what is missing.
fn connect(settings: &Settings, name: &str) -> Result<Arc<dyn GitHost>, reqwest::Error> {
    let credential = |key: &str| {
        let value = settings.credentials.get(key)?.trim();
        (!value.is_empty()).then_some(value)
    };
    Ok(match settings.type_ {
        GitHostType::Github => {
            let app = credential("app-id").zip(credential("private-key"));
            let app = app.map(|(id, key)| App::new(id, key)).transpose();
            let app = app.unwrap_or_else(|error| {
                warn!(%error, name, "a git host is used without its credentials");
                None
            });
            Arc::new(GitHub::new(&settings.url, app)?)
        }
        GitHostType::Forgejo | GitHostType::Gitea => {
            let token = credential("token").map(Into::into);
            Arc::new(Forgejo::new(&settings.url, token)?)
        }
    })
}
