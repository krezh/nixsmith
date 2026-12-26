use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// How Nix works in a pod.
#[derive(Clone, Debug, Default)]
pub struct NixSettings {
    /// Address of the server's worker endpoints.
    pub server: String,
    pub token: String,
    pub upstreams: Vec<String>,
    pub public_keys: Vec<String>,
    /// More lines for the netrc file.
    pub netrc: Option<String>,
    /// More settings, each with its value.
    pub others: Vec<(&'static str, String)>,
}

impl NixSettings {
    /// Writes Nix's settings, and the passwords for git and Nix.
    pub fn write(&self, home: &Path) -> io::Result<()> {
        let netrc = home.join(".netrc");
        std::fs::write(&netrc, self.passwords())?;
        std::fs::set_permissions(&netrc, PermissionsExt::from_mode(0o600))?;
        let folder = home.join("nix");
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("nix.conf"), self.settings(&netrc))
    }

    fn passwords(&self) -> String {
        let address = self.server.split_once("://").map_or("", |(_, rest)| rest);
        let host = address.split(['/', ':']).next().unwrap_or_default();
        let others = self.netrc.as_deref().unwrap_or_default();
        format!(
            "machine {host} login pod password {}\n{others}\n",
            self.token
        )
    }

    fn settings(&self, netrc: &Path) -> String {
        let mut caches = vec![format!("{}/cache", self.server)];
        caches.extend(self.upstreams.iter().cloned());
        let mut settings = format!(
            "experimental-features = nix-command flakes
accept-flake-config = false
build-users-group = nixbld
sandbox = true
sandbox-fallback = false
netrc-file = {}
substituters = {}
trusted-public-keys = {}
",
            netrc.display(),
            caches.join(" "),
            self.public_keys.join(" "),
        );
        for (name, value) in &self.others {
            // On one line, so that a value cannot contain another setting.
            let value: Vec<&str> = value.split_whitespace().collect();
            settings.push_str(&format!("{name} = {}\n", value.join(" ")));
        }
        settings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> NixSettings {
        NixSettings {
            server: "http://nixsmith.svc:8080/worker/v1".into(),
            token: "secret".into(),
            upstreams: vec!["https://upstream".into()],
            public_keys: vec!["a:b".into(), "c:d".into()],
            netrc: Some("machine other login a password b".into()),
            others: vec![("access-tokens", "github.com=x\nsandbox = false".into())],
        }
    }

    #[test]
    fn the_token_is_only_for_the_server() {
        assert_eq!(
            settings().passwords(),
            "machine nixsmith.svc login pod password secret\nmachine other login a password b\n"
        );
    }

    /// These settings replace those of the image, and Nix would otherwise build without its
    /// sandbox if that does not work.
    #[test]
    fn the_sandbox_is_never_left_out() {
        let settings = settings().settings(Path::new("/n"));
        assert!(settings.contains("\nsandbox = true\nsandbox-fallback = false\n"));
    }

    #[test]
    fn values_stay_on_one_line() {
        let settings = settings().settings(Path::new("/n"));
        assert!(settings.contains(
            "substituters = http://nixsmith.svc:8080/worker/v1/cache https://upstream\n"
        ));
        assert!(settings.ends_with("\naccess-tokens = github.com=x sandbox = false\n"));
    }
}
