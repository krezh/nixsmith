use std::collections::BTreeMap;

use kube::{Client, ResourceExt};
use nixsmith_cache::{InvalidKey, PasswordHash, ServedCache, SigningKey, Upstream};
use nixsmith_core::CacheName;
use nixsmith_k8s::{Cache, Reference, read_secret};

/// The keys in a cache's signing secret.
const TRUSTED: &str = "trusted";
const UNTRUSTED: &str = "untrusted";

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The admin has to change something.
    #[error("{message}")]
    Settings {
        reason: &'static str,
        message: String,
    },
    #[error("could not read a secret")]
    Kubernetes(#[from] kube::Error),
}

/// Reads a cache's secrets.
pub async fn load(client: &Client, cache: &Cache) -> Result<ServedCache, LoadError> {
    let readers = referenced(client, cache.spec.readers_secret_ref.as_ref()).await?;
    let pushers = referenced(client, cache.spec.pushers_secret_ref.as_ref()).await?;
    let upstreams = cache.spec.upstreams.iter().map(|upstream| {
        let keys = upstream.public_keys.iter().map(|key| key.parse());
        let public_keys =
            keys.collect::<Result<_, InvalidKey>>()
                .map_err(|error| LoadError::Settings {
                    reason: "InvalidUpstreamKey",
                    message: format!("Upstream {}: {error}", upstream.url),
                })?;
        Ok(Upstream {
            url: upstream.url.clone(),
            public_keys,
        })
    });
    let signing = &cache.spec.signing_key_secret_ref;
    let secret = referenced(client, Some(signing)).await?;
    let (trusted_keys, untrusted_keys) = parse_both(&signing.name, &secret)?;
    Ok(ServedCache {
        name: CacheName(cache.name_any()),
        public: cache.spec.public,
        readers: passwords(readers).map(|(_, hash)| hash).collect(),
        pushers: passwords(pushers).collect(),
        trusted_keys,
        untrusted_keys,
        upstreams: upstreams.collect::<Result<_, LoadError>>()?,
    })
}

async fn referenced(
    client: &Client,
    reference: Option<&Reference>,
) -> Result<BTreeMap<String, String>, LoadError> {
    let Some(Reference { name }) = reference else {
        return Ok(BTreeMap::new());
    };
    let secret = read_secret(client, name).await?;
    secret.ok_or_else(|| LoadError::Settings {
        reason: "SecretNotFound",
        message: format!("Secret \"{name}\" does not exist"),
    })
}

/// Empty passwords are left out, since they would let anyone in.
fn passwords(secret: BTreeMap<String, String>) -> impl Iterator<Item = (String, PasswordHash)> {
    secret.into_iter().filter_map(|(name, value)| {
        let value = value.trim();
        (!value.is_empty()).then(|| (name, PasswordHash::new(value)))
    })
}

/// The keys for trusted and for untrusted results.
///
/// Machines trust everything with a signature by a trusted key, so none of them may also sign
/// untrusted results.
fn parse_both(
    secret_name: &str,
    secret: &BTreeMap<String, String>,
) -> Result<(Vec<SigningKey>, Vec<SigningKey>), LoadError> {
    let trusted = parse_keys(secret_name, secret, TRUSTED)?;
    let untrusted = parse_keys(secret_name, secret, UNTRUSTED)?;
    for key in untrusted.iter().map(SigningKey::public) {
        if trusted.iter().any(|other| other.public().is_same_key(&key)) {
            return Err(LoadError::Settings {
                reason: "SameSigningKey",
                message: format!(
                    "Secret \"{secret_name}\" has the same key in \"{TRUSTED}\" and \"{UNTRUSTED}\""
                ),
            });
        }
    }
    Ok((trusted, untrusted))
}

/// One key per line. All of them sign, so that machines can move to a new key one by one.
fn parse_keys(
    secret_name: &str,
    secret: &BTreeMap<String, String>,
    entry: &str,
) -> Result<Vec<SigningKey>, LoadError> {
    let invalid = |problem: String| LoadError::Settings {
        reason: "InvalidSigningKey",
        message: format!("Secret \"{secret_name}\", key \"{entry}\": {problem}"),
    };
    let keys: Vec<SigningKey> = secret
        .get(entry)
        .map_or("", String::as_str)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.parse().map_err(|e: InvalidKey| invalid(e.to_string())))
        .collect::<Result<_, _>>()?;
    if keys.is_empty() {
        return Err(invalid("there is no key".into()));
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_a_key() {
        let old = SigningKey::generate("old").unwrap();
        let new = SigningKey::generate("new").unwrap();
        let text = format!("{}\n\n{}\n", old.to_secret(), new.to_secret());
        let keys = parse_keys(
            "main-signing",
            &BTreeMap::from([(TRUSTED.into(), text)]),
            TRUSTED,
        )
        .unwrap();
        let public: Vec<_> = keys.iter().map(SigningKey::public).collect();
        assert_eq!(public, [old.public(), new.public()]);
    }

    #[test]
    fn a_trusted_key_never_signs_untrusted_results() {
        let keys = |trusted: &[&str], untrusted: &[&str]| {
            let entry = |name: &str, keys: &[&str]| (name.to_string(), keys.join("\n"));
            let secret = [entry(TRUSTED, trusted), entry(UNTRUSTED, untrusted)];
            parse_both("main-signing", &secret.into())
        };
        let [old, new, other] =
            ["old", "new", "other"].map(|name| SigningKey::generate(name).unwrap().to_secret());
        assert!(keys(&[&old, &new], &[&other]).is_ok());
        let renamed = old.replacen("old", "untrusted", 1);
        for same in [&old, &renamed] {
            let error = keys(&[&new, &old], &[&other, same]).unwrap_err();
            assert_eq!(
                error.to_string(),
                "Secret \"main-signing\" has the same key in \"trusted\" and \"untrusted\""
            );
        }
    }

    #[test]
    fn an_error_does_not_contain_the_key() {
        let mut text = SigningKey::generate("name").unwrap().to_secret();
        text.truncate(60);
        let secret = BTreeMap::from([(TRUSTED.into(), text)]);
        let error = parse_keys("main-signing", &secret, TRUSTED)
            .unwrap_err()
            .to_string();
        assert_eq!(
            error,
            "Secret \"main-signing\", key \"trusted\": the key \"name\" is damaged"
        );
        assert!(parse_keys("main-signing", &BTreeMap::new(), UNTRUSTED).is_err());
    }

    #[test]
    fn empty_passwords_let_nobody_in() {
        let secret = BTreeMap::from([("a".into(), " \n".into()), ("b".into(), "x\n".into())]);
        let passwords: Vec<_> = passwords(secret).collect();
        assert_eq!(passwords, [("b".into(), PasswordHash::new("x"))]);
    }
}
