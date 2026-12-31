use serde::Deserialize;
use serde_json::{Value, json};

use crate::WantedWebhook;

/// A webhook of a repo, as GitHub shows it. The secret is hidden.
#[derive(Deserialize)]
pub struct Hook {
    pub id: u64,
    active: bool,
    events: Vec<String>,
    config: HookConfig,
}

#[derive(Deserialize)]
struct HookConfig {
    url: Option<String>,
    content_type: Option<String>,
    insecure_ssl: Option<Value>,
}

impl Hook {
    pub fn is_known(&self, wanted: &WantedWebhook) -> bool {
        Some(self.id.to_string()) == wanted.known_id
    }

    pub fn has_address(&self, wanted: &WantedWebhook) -> bool {
        self.config.url.as_ref() == Some(&wanted.address)
    }

    pub fn is_as(&self, wanted: &WantedWebhook) -> bool {
        let events = events(wanted);
        let checks_certificates = match &self.config.insecure_ssl {
            None => true,
            Some(value) => value == "0" || value == 0,
        };
        self.active
            && self.events.len() == events.len()
            && self.events.iter().all(|e| events.contains(&e.as_str()))
            && self.has_address(wanted)
            && self.config.content_type.as_deref() == Some("json")
            && checks_certificates
    }
}

fn events(wanted: &WantedWebhook) -> Vec<&'static str> {
    let pull_requests = wanted.pull_requests.then_some("pull_request");
    ["push"].into_iter().chain(pull_requests).collect()
}

/// To create or to change one. GitHub removes the secret if a change leaves it out.
pub fn body(wanted: &WantedWebhook) -> Value {
    json!({
        "active": true,
        "events": events(wanted),
        "config": {
            "url": wanted.address,
            "content_type": "json",
            "insecure_ssl": "0",
            "secret": wanted.secret.expose(),
        },
    })
}
