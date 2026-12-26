use kube::Config;
use nixsmith_cache::{PasswordHash, SigningKey};
use nixsmith_k8s::{CacheSpec, Reference};

use super::*;

fn cache(public: bool, readers: &str, pushers: &str) -> Arc<Cache> {
    let reference = |name: &str| Reference { name: name.into() };
    let spec = CacheSpec {
        public,
        readers_secret_ref: Some(reference(readers)),
        pushers_secret_ref: Some(reference(pushers)),
        signing_key_secret_ref: reference("signing"),
        upstreams: vec![],
        retention: None,
    };
    Arc::new(Cache::new("main", spec))
}

fn served() -> ServedCache {
    ServedCache {
        name: CacheName("main".into()),
        public: true,
        readers: vec![PasswordHash::new("read")],
        pushers: vec![("ci".into(), PasswordHash::new("push"))],
        trusted_keys: vec![SigningKey::generate("trusted").unwrap()],
        untrusted_keys: vec![SigningKey::generate("untrusted").unwrap()],
        upstreams: vec![],
    }
}

/// What is served after the resource changed while Kubernetes does not answer.
async fn after_change(cache: Arc<Cache>) -> Arc<ServedCache> {
    let name = CacheName("main".into());
    let before = (self::cache(true, "readers", "pushers"), Arc::new(served()));
    let sender = watch::channel(ServedCaches::from([(name.clone(), before.1.clone())])).0;
    let mut loaded = LoadedCaches(HashMap::from([(name.clone(), before)]));
    let nowhere = Config::new("http://127.0.0.1:1".parse().unwrap());
    let client = Client::try_from(nowhere).unwrap();
    let notes = watch::channel(CacheNotes::new()).0;
    let is_complete = apply(&client, &[cache], &mut loaded, &sender, &notes, false).await;
    assert!(!is_complete);
    sender.borrow()[&name].clone()
}

#[tokio::test]
async fn a_cache_is_private_at_once_and_downloads_go_on() {
    let served = after_change(cache(false, "readers", "pushers")).await;
    assert!(!served.may_read(None));
    assert!(served.may_read(Some("read")));
    assert_eq!(served.pusher("push"), Some("ci"));
    assert_eq!(served.trusted_keys.len(), 1);
}

#[tokio::test]
async fn passwords_of_a_replaced_secret_let_nobody_in() {
    let served = after_change(cache(false, "new-readers", "new-pushers")).await;
    assert!(!served.may_read(Some("read")));
    assert_eq!(served.pusher("push"), None);
}
