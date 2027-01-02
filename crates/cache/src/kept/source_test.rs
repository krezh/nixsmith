use super::*;

fn url(upstream: &str, file: &str) -> Option<String> {
    let upstream = Upstream {
        url: upstream.into(),
        public_keys: vec![],
    };
    let text = include_str!("../../tests/data/cache.nixos.org.narinfo");
    let lines = text.lines().map(|line| match line.starts_with("URL:") {
        true => format!("URL: {file}\n"),
        false => format!("{line}\n"),
    });
    let answer: NarInfo = lines.collect::<String>().parse().unwrap();
    file_url(&upstream, &answer).map(String::from)
}

#[test]
fn files_come_from_the_upstream_cache_itself() {
    let found = Some("https://cache.example/nar/a.nar.xz".into());
    for upstream in ["https://cache.example", "https://cache.example/"] {
        assert_eq!(url(upstream, "nar/a.nar.xz"), found);
    }
    let found = Some("https://cache.example/main/nar/a.nar.xz".into());
    assert_eq!(url("https://cache.example/main", "nar/a.nar.xz"), found);
    for other in [
        "https://other.example/a.nar.xz",
        "//other.example/a.nar.xz",
        "http://cache.example/a.nar.xz",
        "https://cache.example:8443/a.nar.xz",
        "file:///etc/passwd",
    ] {
        assert_eq!(url("https://cache.example", other), None, "{other}");
    }
}
