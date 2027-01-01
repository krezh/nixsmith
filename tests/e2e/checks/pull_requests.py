def forgejo(user: str, method: str, path: str, body: dict[str, Any]) -> Any:
    answer = services.succeed(
        f"curl --fail-with-body -sS -X {method} -H 'content-type: application/json'"
        f" -d '{json.dumps(body)}' http://{user}:only-for-tests@{SERVICES_IP}:3000/api/v1/{path}"
    )
    return json.loads(answer) if answer else None


def open_pull_request(user: str, head: str) -> int:
    body = {"title": f"Merge {head}", "head": head, "base": "main"}
    return int(forgejo(user, "POST", "repos/nixsmith/test-flake/pulls", body)["number"])


def commit_as_stranger(change: str, repo: str, target: str) -> str:
    """Commits on top of the last one, and pushes that to `repo`."""
    services.succeed(
        f"cd /tmp/stranger && {change}",
        "git -C /tmp/stranger add --all",
        "git -C /tmp/stranger -c user.name=stranger -c user.email=stranger@localhost commit -m change",
        f"git -C /tmp/stranger push http://stranger:only-for-tests@localhost:3000/{repo}.git {target}",
    )
    return services.succeed("git -C /tmp/stranger rev-parse HEAD").strip()


def wait_for_pull_request(number: int, commit: str, state: str, reason: str = "") -> int:
    """Returns the build that the pull request is at."""
    current = f"WHERE kind = 'pull_request' AND name = '{number}' AND is_current"
    refs = f"FROM build_refs JOIN builds ON builds.id = build_id {current}"
    wait_until(
        services,
        f"psql {DATABASE_URL} -Atc \"SELECT state {refs} AND commit_id = '{commit}'\""
        " | grep -E '^(succeeded|failed|cancelled|not_allowed)$'",
    )
    found = query(f"SELECT state, reason {refs}").split("|")
    t.assertEqual(found[0], state, found)
    t.assertIn(reason, found[1])
    return int(query(f"SELECT builds.id {refs}"))


def scope_of(build: int) -> str:
    """The number of the pull request if the build is untrusted."""
    return query(
        f"SELECT pull_request FROM builds JOIN scopes ON scopes.id = scope_id WHERE builds.id = {build}"
    )


def pods_of(build: int) -> str:
    return query(
        f"SELECT count(*) FROM attempts WHERE evaluated_build_id = {build}"
        f" OR step_id IN (SELECT step_id FROM build_steps WHERE build_id = {build})"
    )


def cluster_ip(namespace: str, service: str) -> str:
    return control.succeed(
        f"kubectl -n {namespace} get service {service} -o jsonpath='{{.spec.clusterIP}}'"
    )


TARGETS = {
    # The only one that a pod may reach. It shows that the program works.
    "server": f"{cluster_ip('nixsmith', 'nixsmith')}:80",
    "kubernetes": f"{cluster_ip('default', 'kubernetes')}:443",
    "node": f"{CONTROL_IP}:6443",
    "kubelet": f"{CONTROL_IP}:10250",
    "postgresql": f"{SERVICES_IP}:5432",
    "s3": f"{SERVICES_IP}:3900",
    "forgejo": f"{SERVICES_IP}:3000",
    "job": "/run/nixsmith",
    "work": "/work",
    "account": "/var/run/secrets/kubernetes.io",
    "daemon": "/nix/var/nix/daemon-socket/socket",
}
HOSTILE_FLAKE = (
    "cp -L /etc/intruder . && cat > flake.nix <<'EOF'\n"
    "{ nixConfig = { sandbox = false; allow-import-from-derivation = true; };"
    ' outputs = _: let run = args: derivation ({ system = "x86_64-linux"; builder = "/bin/sh"; } // args);'
    " in { packages.x86_64-linux = {"
    # Such a build has the network of its pod.
    ' intruder = run { name = "intruder"; builder = ./intruder; args = ['
    + " ".join(f'"{name}={target}"' for name, target in TARGETS.items())
    + ' ]; outputHashMode = "flat"; outputHashAlgo = "sha256";'
    ' outputHash = builtins.hashString "sha256" "end\\n"; };'
    ' unsandboxed = run { name = "unsandboxed"; __noChroot = true; args = [ "-c" "echo > $out" ]; };'
    ' imported = import (run { name = "generated"; args = [ "-c" "echo 7 > $out" ]; });'
    ' secret = builtins.readFile "/run/nixsmith/job";'
    f' internal = (builtins.fetchTree {{ type = "file"; url = "http://{TARGETS["forgejo"]}/";'
    ' narHash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="; }).outPath;'
    " }; }; }\nEOF"
)

with subtest("By default, a pull request of a stranger or from a fork starts no pod"):
    services.succeed(
        "su -l forgejo -c 'GITEA_WORK_DIR=/var/lib/forgejo forgejo admin user create"
        " --username stranger --password only-for-tests"
        " --email stranger@localhost --must-change-password=false'"
    )
    base = "repos/nixsmith/test-flake"
    forgejo("nixsmith", "PUT", f"{base}/collaborators/stranger", {"permission": "read"})
    forgejo("stranger", "POST", f"{base}/forks", {})
    services.succeed(
        "git clone http://stranger:only-for-tests@localhost:3000/nixsmith/test-flake.git /tmp/stranger"
    )
    # This one needs no fork, although its author can only read the repo.
    review_commit = commit_as_stranger(
        SMALL_FLAKE.replace("NAME", "reviewed"),
        "nixsmith/test-flake",
        "HEAD:refs/for/main -o topic=review",
    )
    [review] = [pull["number"] for pull in forgejo("nixsmith", "GET", f"{base}/pulls", {})]
    hostile_commit = commit_as_stranger(HOSTILE_FLAKE, "stranger/test-flake", "HEAD:hostile")
    hostile = open_pull_request("stranger", "stranger:hostile")
    no_forks = "Pull requests from forks are not built"
    refused_builds = [
        wait_for_pull_request(review, review_commit, "not_allowed", no_forks),
        wait_for_pull_request(hostile, hostile_commit, "not_allowed", no_forks),
    ]
    for commit in [review_commit, hostile_commit]:
        wait_for_status(commit, "error", f"Not built: {no_forks}")
    shown = json.loads(api(f"builds/{refused_builds[1]}"))["build"]
    t.assertEqual((shown["state"], shown["title"]), ("not_allowed", "Merge stranger:hostile"))
    t.assertIn(no_forks, shown["reason"])
    # The git host finds this commit in the repo too.
    wanted = json.dumps({"repo": "test-flake", "reference": hostile_commit})
    answer = services.succeed(
        f"curl -sS -w ' %{{http_code}}' -H 'authorization: Bearer {SESSION}'"
        f" -H 'content-type: application/json' -d '{wanted}' {API}/builds"
    )
    t.assertRegex(answer, r"the commit is not on main.*\n 400$")

with subtest("A pull request of the team is built as trusted code"):
    commit = commit_flake(SMALL_FLAKE.replace("NAME", "proposed"), "proposal")
    proposal = open_pull_request("nixsmith", "proposal")
    build = wait_for_pull_request(proposal, commit, "succeeded")
    t.assertEqual(scope_of(build), "")
    wait_for_status(commit, "success", "Built proposed in ")
    for refused_build in refused_builds:
        t.assertEqual(pods_of(refused_build), "0")

with subtest("With forks allowed, strangers still have to be on the team"):
    policy = {"forks": True}
    control.succeed(apply(resource("Repository", "test-flake", {**REPO, "pullRequests": policy})))
    not_on_team = "The author is not part of the team"
    wait_until(
        services,
        f"[[ $(psql {DATABASE_URL} -Atc \"SELECT count(*) FROM builds WHERE state = 'not_allowed'"
        f" AND reason = '{not_on_team}'\") == 2 ]]",
    )

with subtest("A hostile pull request reaches nothing in the cluster"):
    policy = {"forks": True, "authors": "anyone"}
    # Neither `privileged` nor `acceptFlakeConfig` applies to untrusted code.
    hostile_repo = {**REPO, "pullRequests": policy, "acceptFlakeConfig": True}
    control.succeed(
        apply(resource("BuilderPolicy", "default", {"privileged": True})),
        apply(resource("Repository", "test-flake", hostile_repo)),
    )
    wait_until(
        services,
        f"[[ $(psql {DATABASE_URL} -Atc \"SELECT state FROM builds WHERE id = {refused_builds[1]}\")"
        " != not_allowed ]]",
    )
    # Seen while it runs, since pods go as soon as they are done.
    wait_until(
        control,
        "kubectl -n nixsmith-pods get pods -l nixsmith.dev/trust=untrusted -o json"
        " > /tmp/untrusted.json && grep '\"containers\"' /tmp/untrusted.json",
    )
    for pod in json.loads(control.succeed("cat /tmp/untrusted.json"))["items"]:
        t.assertNotIn("privileged", pod["spec"]["containers"][0]["securityContext"])
        t.assertFalse(pod["spec"]["automountServiceAccountToken"])
        t.assertFalse(pod["spec"]["hostUsers"])
    build = wait_for_pull_request(hostile, hostile_commit, "failed")
    t.assertEqual((build, scope_of(build)), (refused_builds[1], str(hostile)))
    rows = query(f"SELECT attribute, state, reason FROM outputs WHERE build_id = {build}")
    print(rows)
    states = query(
        "SELECT split_part(attribute, '.', 3), state FROM outputs"
        f" WHERE build_id = {build} ORDER BY 1"
    ).splitlines()
    t.assertEqual(
        states,
        [
            "imported|failed",
            "internal|failed",
            "intruder|succeeded",
            "secret|failed",
            "unsandboxed|failed",
        ],
    )
    statuses = wait_for_status(hostile_commit, "failure", "imported, internal and 2 more failed, built intruder", count=5)
    t.assertEqual(len(statuses), 5)
    t.assertEqual(api(log_name(build, ".intruder")), "server\nend\n")
    for message in ["allow-import-from-derivation", "pure evaluation mode", "__noChroot"]:
        t.assertIn(message, rows)
    t.assertRegex(rows, "unable to download|[Cc]ould not connect|[Cc]ouldn't connect")
    control.succeed(apply(resource("BuilderPolicy", "default", {})))

with subtest("A flake cannot take the files of its evaluator as an input"):
    hostile_commit = commit_as_stranger(
        "cat > flake.nix <<'EOF'\n"
        '{ inputs.job = { url = "path:/run/nixsmith"; flake = false; };'
        ' outputs = { job, ... }: { packages.x86_64-linux.leak = derivation { name = "leak";'
        ' system = "x86_64-linux"; builder = "/bin/sh"; args = [ "-c" "echo ${job}/* > $out" ]; }; }; }\nEOF',
        "stranger/test-flake",
        "HEAD:hostile",
    )
    build = wait_for_pull_request(hostile, hostile_commit, "failed")
    reason = query(f"SELECT reason FROM builds WHERE id = {build}")
    t.assertIn("cannot update unlocked flake input", reason)

with subtest("Results of an untrusted build are never used for a trusted one"):
    change = SMALL_FLAKE.replace("NAME", "merged")
    commit = commit_as_stranger(change, "stranger/test-flake", "HEAD:hostile")
    build = wait_for_pull_request(hostile, commit, "succeeded")
    stored = (
        "SELECT coalesce(pull_request, 0) FROM cache_paths JOIN scopes ON scopes.id = scope_id"
        " WHERE path LIKE '%-merged' ORDER BY 1"
    )
    t.assertEqual(query(stored), str(hostile))
    merged = query("SELECT split_part(path, '-', 1) FROM cache_paths WHERE path LIKE '%-merged'")
    address = f"http://{CONTROL_IP}:8080/cache/main/{merged}.narinfo"
    services.fail(f"curl -sf {address}")
    # The same derivation in a commit of the team.
    trusted = build_of(commit_flake(change, "main"))
    wait_for_build(trusted, "succeeded")
    t.assertEqual((scope_of(trusted), pods_of(trusted)), ("", "2"))
    t.assertEqual(query(stored).splitlines(), ["0", str(hostile)])
    services.succeed(f"curl -sf {address}")

with subtest("Nothing is left open when the pull requests are closed"):
    for number in [review, hostile, proposal]:
        forgejo("nixsmith", "PATCH", f"{base}/pulls/{number}", {"state": "closed"})
    wait_for_row(
        "SELECT count(*) FROM build_refs WHERE kind = 'pull_request' AND is_current", "0"
    )
    control.succeed(apply(resource("Repository", "test-flake", REPO)))
