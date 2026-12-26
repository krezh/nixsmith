use kube::Config;
use nixsmith_k8s::{GitHostSpec, Reference};

use super::*;

fn resource(url: &str) -> Arc<nixsmith_k8s::GitHost> {
    let spec = GitHostSpec {
        type_: GitHostType::Forgejo,
        url: url.into(),
        credentials_secret_ref: Reference {
            name: "token".into(),
        },
        webhook_rotation: 0,
    };
    Arc::new(nixsmith_k8s::GitHost::new("git", spec))
}

#[tokio::test]
async fn without_kubernetes_only_the_same_server_stays_in_use() {
    let settings = Settings {
        type_: GitHostType::Forgejo,
        url: "http://old".into(),
        credentials: BTreeMap::new(),
    };
    let host = connect(&settings, "git").unwrap();
    let mut hosts = GitHosts(HashMap::from([("git".into(), (settings, host))]));
    let nowhere = Config::new("http://127.0.0.1:1".parse().unwrap());
    let client = Client::try_from(nowhere).unwrap();
    assert!(!hosts.update(&client, &[resource("http://old")]).await);
    assert_eq!(hosts.all()["git"].url(), "http://old");
    assert!(!hosts.update(&client, &[resource("http://new")]).await);
    assert!(hosts.all().is_empty());
}
