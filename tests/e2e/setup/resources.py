def resource(kind: str, name: str, spec: dict[str, Any]) -> dict[str, Any]:
    return {
        "apiVersion": "nixsmith.dev/v1alpha1",
        "kind": kind,
        "metadata": {"name": name},
        "spec": spec,
    }


def signing_key(name: str) -> str:
    return control.succeed(f"{NIX} key generate-secret --key-name {name}")


def public_key_of(key: str) -> str:
    return control.succeed(f"echo '{key}' | {NIX} key convert-secret-to-public").strip()


def wait_for_condition(name: str, type_: str, status: str) -> None:
    control.succeed(
        f"kubectl wait --timeout=-1s --for=condition={type_}={status} repository/{name}"
    )


def wait_for_row(sql: str, expected: str) -> None:
    wait_until(services, f"""[ "$(psql {DATABASE_URL} -Atc "{sql}")" = '{expected}' ]""")


NIX = "nix --extra-experimental-features nix-command"
MAIN_CACHE: dict[str, Any] = {"signingKeySecretRef": {"name": "main-signing"}}
GIT_HOST = {
    "type": "forgejo",
    "url": f"http://{SERVICES_IP}:3000",
    "credentialsSecretRef": {"name": "git-token"},
}
REPO = {
    "gitHostRef": {"name": "git"},
    "owner": "nixsmith",
    "name": "test-flake",
    "cacheRef": {"name": "main"},
}

main_key = signing_key("nixsmith-main-1")
save_secret(
    "main-signing",
    {"trusted": main_key, "untrusted": signing_key("nixsmith-main-untrusted-1")},
)
