REPO_URL = f"http://{SERVICES_IP}:3000/nixsmith/test-flake.git"
REPO_API = f"http://nixsmith:only-for-tests@{SERVICES_IP}:3000/api/v1/repos/nixsmith/test-flake"


def query(sql: str) -> str:
    return services.succeed(f'psql {DATABASE_URL} -Atc "{sql}"').strip()


def add_build(commit: str, scope: str) -> int:
    row = query(
        "INSERT INTO builds (repo_id, scope_id, commit_id)"
        f" SELECT repos.id, scopes.id, '{commit}' FROM repos JOIN scopes USING (cache_id)"
        f" WHERE repos.name = 'test-flake' AND {scope} RETURNING id"
    )
    return int(row.splitlines()[0])


def build_of(commit: str) -> int:
    """The build that the server started itself."""
    find = f"SELECT id FROM builds WHERE commit_id = '{commit}'"
    wait_until(services, f'[[ -n $(psql {DATABASE_URL} -Atc "{find}") ]]')
    return int(query(find))


def webhooks() -> list[dict[str, Any]]:
    return json.loads(services.succeed(f"curl --fail -s {REPO_API}/hooks"))


def wait_for_build(build: int, state: str) -> None:
    wait_until(
        services,
        f"psql {DATABASE_URL} -Atc 'SELECT state FROM builds WHERE id = {build}'"
        " | grep -vE 'queued|evaluating|building'",
    )
    result = query(f"SELECT state, reason FROM builds WHERE id = {build}")
    t.assertEqual(result.split("|")[0], state, result)


def commit_flake(change: str, branch: str) -> str:
    services.succeed(
        f"git -C /tmp/flake checkout -B {branch} main",
        f"cd /tmp/flake && {change}",
        "git -C /tmp/flake -c user.name=test -c user.email=test@localhost commit -a -m change",
        "git -C /tmp/flake push"
        f" http://nixsmith:only-for-tests@localhost:3000/nixsmith/test-flake.git {branch}",
    )
    return services.succeed("git -C /tmp/flake rev-parse HEAD").strip()


def add_foreign_webhook() -> None:
    """One that Nixsmith has to leave alone."""
    other = {"url": "http://someone.else/", "content_type": "json"}
    body = json.dumps({"type": "forgejo", "config": other, "events": ["push"]})
    services.succeed(
        f"curl --fail -s {REPO_API}/hooks -H 'content-type: application/json' -d '{body}'"
    )


SMALL_FLAKE = (
    "cat > flake.nix <<'EOF'\n"
    '{ outputs = _: { packages.x86_64-linux.NAME = derivation { name = "NAME";'
    ' system = "x86_64-linux"; builder = "/bin/sh"; args = [ "-c" "echo > $out" ]; }; }; }\nEOF'
)

with subtest("The test repo is private and only the server has its token"):
    services.succeed(
        f"curl --fail -s -X PATCH {REPO_API} -H 'content-type: application/json' -d '{{\"private\": true}}'"
    )
    token = services.succeed(
        "su -l forgejo -c 'GITEA_WORK_DIR=/var/lib/forgejo forgejo admin user"
        " generate-access-token --username nixsmith --token-name nixsmith"
        " --scopes write:repository --raw'"
    ).strip()
    services.fail(f"GIT_TERMINAL_PROMPT=0 git ls-remote {REPO_URL}")
    save_secret("git-token", {"token": token})
    control.succeed(apply(resource("GitHost", "git", GIT_HOST)))
    # The default upstream cache needs internet.
    MAIN_CACHE = {**MAIN_CACHE, "public": True, "upstreams": []}
    control.succeed(apply(resource("Cache", "main", MAIN_CACHE)))
    control.succeed(apply(resource("Repository", "test-flake", REPO)))
    wait_for_condition("test-flake", "Connected", "True")
    wait_for_condition("test-flake", "WebhookReady", "True")
    t.assertEqual(len(webhooks()), 1)
    query("INSERT INTO scopes (cache_id) SELECT id FROM caches ON CONFLICT DO NOTHING")

with subtest("The server builds the default branch without an event"):
    head = services.succeed("git -C /tmp/flake rev-parse main").strip()
    first = build_of(head)
    # One output always fails.
    wait_for_build(first, "failed")
