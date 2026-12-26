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


def refused(document: dict[str, Any], message: str) -> None:
    output = control.fail(apply(document))
    print(output)
    t.assertIn(message, output)


def wait_for_condition(name: str, type_: str, status: str) -> None:
    control.succeed(
        f"kubectl wait --timeout=30s --for=condition={type_}={status} repository/{name}"
    )


def wait_for_row(sql: str, expected: str) -> None:
    services.wait_until_succeeds(
        f"""[ "$(psql {DATABASE_URL} -Atc "{sql}")" = '{expected}' ]""", timeout=30
    )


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
# Accepted, but nothing is built for it.
IDLE_REPO = {**REPO, "branches": ["unused"]}

with subtest("Invalid resources are refused with a clear message"):
    refused(
        resource("GitHost", "bad", {**GIT_HOST, "url": "git@host"}),
        "must be an http or https address",
    )
    refused(resource("GitHost", "bad", {**GIT_HOST, "type": "svn"}), 'supported values: "github"')
    refused(resource("Cache", "bad", {}), "spec.signingKeySecretRef: Required value")
    refused(
        resource("Cache", "bad", {**MAIN_CACHE, "retention": {"maxAge": "30 days"}}),
        "must be a number of hours, days or weeks, such as 30d",
    )
    refused(
        resource("Cache", "bad", {**MAIN_CACHE, "retention": {"maxSize": "500"}}),
        "must be a size in Mi, Gi or Ti, such as 500Gi",
    )
    refused(
        resource("Repository", "bad", {**REPO, "name": "nixsmith/test-flake"}),
        "must be the repo's name alone",
    )
    refused(
        resource("Repository", "bad", {k: v for k, v in REPO.items() if k != "cacheRef"}),
        "spec.cacheRef: Required value",
    )
    refused(resource("Repository", "bad", {**REPO, "publicReed": True}), "unknown field")
    refused(
        resource("BuilderPolicy", "bad", {"seccompProfile": "../other.json"}),
        "relative to the kubelet's seccomp folder",
    )
    refused(
        resource("BuilderPolicy", "bad", {"builder": {"timeout": "90"}}),
        "must be a number of minutes or hours, such as 90m",
    )

with subtest("A repository without its cache is not accepted, and says why"):
    control.succeed(apply(resource("GitHost", "git", GIT_HOST)))
    control.succeed(apply(resource("Repository", "test-flake", IDLE_REPO)))
    wait_for_condition("test-flake", "Accepted", "False")
    message = control.succeed(
        "kubectl get repository test-flake"
        " -o jsonpath='{.status.conditions[?(@.type==\"Accepted\")].message}'"
    )
    t.assertEqual(message, 'Cache "main" does not exist')

with subtest("Changes take effect without a restart"):
    pid = control.succeed("pgrep -x nixsmith-server")
    main_key = signing_key("nixsmith-main-1")
    save_secret(
        "main-signing",
        {"trusted": main_key, "untrusted": signing_key("nixsmith-main-untrusted-1")},
    )
    control.succeed(apply(resource("Cache", "main", MAIN_CACHE)))
    wait_for_condition("test-flake", "Accepted", "True")
    wait_for_condition("test-flake", "SourcesExposed", "False")
    active = "SELECT name, public_read, inactive_since IS NULL FROM repos"
    wait_for_row(active, "test-flake|f|t")

    control.succeed(apply(resource("Cache", "main", {**MAIN_CACHE, "public": True})))
    wait_for_condition("test-flake", "SourcesExposed", "True")
    control.succeed(apply(resource("Repository", "test-flake", {**IDLE_REPO, "publicRead": True})))
    wait_for_condition("test-flake", "SourcesExposed", "False")
    wait_for_row(active, "test-flake|t|t")

    # There is no token yet. The repo is still public, so its branches can be read.
    wait_for_condition("test-flake", "Connected", "True")
    wait_for_condition("test-flake", "WebhookReady", "False")

    wait_for_condition("test-flake", "InputsReady", "True")
    private = {**IDLE_REPO, "publicRead": True, "inputCredentialsSecretRef": {"name": "inputs"}}
    control.succeed(apply(resource("Repository", "test-flake", private)))
    wait_for_condition("test-flake", "InputsReady", "False")
    save_secret("inputs", {"netrc": "machine git"})
    wait_for_condition("test-flake", "InputsReady", "True")

    control.succeed("kubectl delete repository test-flake")
    wait_for_row(active, "test-flake|t|f")
    t.assertEqual(control.succeed("pgrep -x nixsmith-server"), pid)
    print(server_log())
