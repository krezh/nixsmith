use super::*;

fn path(name: &str) -> String {
    format!("{}-{name}.drv", "0".repeat(32))
}

#[test]
fn versions_come_from_the_name() {
    for (name, expected) in [
        ("hello-2.12", Some("2.12")),
        ("linux-cachyos-7.4.0", Some("7.4.0")),
        ("island-0.1.0-rc1", Some("0.1.0-rc1")),
        ("treefmt-check", None),
        ("2048-in-terminal", None),
    ] {
        assert_eq!(version(&path(name)), expected, "{name}");
    }
    for (name, expected) in [
        (
            "nixos-system-mars-26.11.20261221.a1b2c3d",
            Some("NixOS 26.11, 21 Dec"),
        ),
        ("nixos-system-mars-26.11.20261321.a1b2c3d", None),
        ("nixos-system-mars-26.11pre-git", None),
        ("nixos-system-mars", None),
    ] {
        assert_eq!(nixos_version(&path(name)).as_deref(), expected, "{name}");
    }
}
