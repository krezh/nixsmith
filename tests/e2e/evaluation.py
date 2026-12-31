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


def wait_for_status(
    commit: str, state: str, description: str, count: int = 1
) -> dict[str, dict[str, Any]]:
    """Returns every status of the commit, by its name, once there are that many."""
    address = f"{REPO_API}/commits/{commit}/status"
    wanted = json.dumps(description, ensure_ascii=False)
    wait_until(
        services,
        f"curl --fail -s {address} > /tmp/statuses && grep -F '{wanted}' /tmp/statuses"
        f" && [ $(grep -o '\"context\"' /tmp/statuses | wc -l) -ge {count} ]",
    )
    found = json.loads(services.succeed("cat /tmp/statuses"))["statuses"]
    statuses = {status["context"]: status for status in found}
    overall = statuses["nixsmith"]
    t.assertEqual((overall["status"], overall["description"]), (state, description))
    return statuses


API =f"http://{CONTROL_IP}:8080/api/v1"


def api(path: str, options: str = "") -> str:
    return services.succeed(
        f"curl --fail-with-body -sS -H 'authorization: Bearer {SESSION}' {options} '{API}/{path}'"
    )


def log_name(build: int, attribute: str) -> str:
    """The address of an output's log."""
    outputs = json.loads(api(f"builds/{build}"))["outputs"]
    [derivation] = [o["derivation"] for o in outputs if o["attribute"].endswith(attribute)]
    return f"builds/{build}/logs/{derivation}"


def commit_flake(change: str, branch: str) -> str:
    services.succeed(
        f"git -C /tmp/flake checkout -B {branch} main",
        f"cd /tmp/flake && {change}",
        "git -C /tmp/flake -c user.name=test -c user.email=test@localhost commit -a -m change",
        "git -C /tmp/flake push"
        f" http://nixsmith:only-for-tests@localhost:3000/nixsmith/test-flake.git {branch}",
    )
    return services.succeed("git -C /tmp/flake rev-parse HEAD").strip()


with subtest("The test repo is private and only the server has its token"):
    services.succeed(
        f"curl --fail -s -X PATCH {REPO_API} -H 'content-type: application/json' -d '{{\"private\": true}}'"
    )
    token = services.succeed(
        "su -l forgejo -c 'GITEA_WORK_DIR=/var/lib/forgejo forgejo admin user"
        " generate-access-token --username nixsmith --token-name nixsmith"
        " --scopes write:repository --raw'"
    ).strip()
    services.fail(f"GIT_TERMINAL_PROMPT=0 git ls-remote {FLAKE.removeprefix('git+')}")
    save_secret("git-token", {"token": token})
    # The default upstream cache needs internet.
    MAIN_CACHE = {**MAIN_CACHE, "public": True, "upstreams": []}
    control.succeed(apply(resource("Cache", "main", MAIN_CACHE)))
    control.succeed(apply(resource("Repository", "test-flake", REPO)))
    wait_for_condition("test-flake", "Connected", "True")
    wait_for_condition("test-flake", "WebhookReady", "True")
    t.assertEqual(len(webhooks()), 1)
    query("INSERT INTO scopes (cache_id) SELECT id FROM caches ON CONFLICT DO NOTHING")

with subtest("Pods evaluate and build every output of the test flake"):
    head = services.succeed("git -C /tmp/flake rev-parse main").strip()
    # The server found the default branch without an event.
    build = build_of(head)
    first = build
    # One output always fails.
    wait_for_build(build, "failed")
    names = query(
        f"SELECT attribute, state, system FROM outputs WHERE build_id = {build} ORDER BY attribute"
    ).splitlines()
    t.assertEqual(
        names,
        [
            f"{name}|{'failed' if name.endswith('broken') else 'succeeded'}|x86_64-linux"
            for name in [
                "checks.x86_64-linux.check",
                "devShells.x86_64-linux.default",
                "nixosConfigurations.machine",
                "packages.x86_64-linux.broken",
                "packages.x86_64-linux.fixed",
                "packages.x86_64-linux.one",
                "packages.x86_64-linux.two",
            ]
        ],
    )

with subtest("The git host shows the result, with a link to the log of what failed"):
    statuses = wait_for_status(head, "failure", "1 of 7 outputs failed", count=2)
    t.assertEqual(set(statuses), {"nixsmith", "nixsmith: packages.x86_64-linux.broken"})
    status = statuses["nixsmith: packages.x86_64-linux.broken"]
    t.assertEqual(status["status"], "failure")
    page = f"http://{CONTROL_IP}:8080/builds/{build}"
    t.assertEqual(statuses["nixsmith"]["target_url"], page)
    t.assertEqual(status["target_url"], f"{page}/logs?output=packages.x86_64-linux.broken")
    wait_for_condition("test-flake", "StatusesSent", "True")

with subtest("Every output was built in its own pod, and what they share only once"):
    reason = query("SELECT reason FROM outputs WHERE attribute LIKE '%broken'")
    t.assertIn("this output always fails", reason)
    steps = query(
        "SELECT kind, string_agg(name, ' ' ORDER BY name) FROM steps"
        " JOIN step_derivations ON step_id = steps.id JOIN derivations ON derivations.id = derivation_id"
        " GROUP BY steps.id, kind ORDER BY 1, 2"
    ).splitlines()
    outputs = ["broken", "check", "fixed", "nixos-system-machine", "one", "shell", "two"]
    t.assertEqual(steps, [f"output|{name}" for name in outputs] + ["shared|shared"])
    t.assertEqual(query("SELECT count(*) FROM attempts WHERE step_id IS NOT NULL"), "8")

with subtest("Builds are spread over the nodes"):
    scheduled = control.succeed(
        "kubectl -n nixsmith-pods get events --field-selector reason=Scheduled"
        " -o jsonpath='{range .items[*]}{.message}{\"\\n\"}{end}'"
    )
    nodes = [line.split()[-1] for line in scheduled.splitlines() if "/build-" in line]
    print(nodes)
    t.assertEqual(set(nodes), {"control", "worker"})

with subtest("The results can be read from the cache"):
    one = query("SELECT path FROM cache_paths WHERE path LIKE '%-one'")
    contents = services.succeed(
        "nix --extra-experimental-features nix-command store cat"
        f" --store http://{CONTROL_IP}:8080/cache/main /nix/store/{one}"
    )
    t.assertEqual(contents, "one shared\n")

with subtest("The API shows the build only to who is logged in"):
    services.fail(f"curl -sf {API}/builds/{first}")
    wait_for_row("SELECT count(*) FROM attempts WHERE node IS NULL", "0")
    details = json.loads(api(f"builds/{first}"))
    t.assertEqual(details["build"]["title"], "start")
    t.assertEqual([ref["name"] for ref in details["build"]["refs"]], ["main"])
    t.assertEqual(details["shared"]["succeeded"], 1)
    nodes = {pod["node"] for output in details["outputs"] for pod in output["progress"]["pods"]}
    t.assertEqual(nodes, {"control", "worker"})
    [repo] = json.loads(api("repos"))["repos"]
    t.assertEqual((repo["host"], repo["default_branch"]), ("Forgejo", "main"))
    t.assertEqual([bar["state"] for bar in repo["history"]], ["failed"])

with subtest("A log can be read after its pod is gone, from S3"):
    wait_for_row("SELECT count(*) FROM log_chunks", "0")
    broken = log_name(first, ".broken")
    t.assertEqual(api(broken), "this output always fails\n")
    print(api(f"builds/{first}/logs/evaluation"))
    key = query("SELECT object_key FROM logs JOIN derivations ON id = derivation_id WHERE name = 'broken'")
    stored = services.succeed(f"aws s3 cp s3://nixsmith/{key} - | zstd -dc")
    t.assertEqual(stored, "this output always fails\n")

with subtest("The stored graph is the one that Nix reports"):
    roots = query(
        "SELECT '/nix/store/' || path FROM outputs JOIN derivations ON derivations.id = derivation_id"
        f" WHERE build_id = {build}"
    ).split()
    # Evaluated here again, without Nixsmith.
    local = services.succeed(
        "for output in packages.x86_64-linux.{one,two,broken,fixed} checks.x86_64-linux.check"
        " devShells.x86_64-linux.default nixosConfigurations.machine.config.system.build.toplevel; do"
        " nix --extra-experimental-features 'nix-command flakes' eval --raw"
        " /tmp/flake#$output.drvPath; echo; done"
    ).split()
    t.assertEqual(sorted(roots), sorted(local))
    expected = services.succeed(
        f"for path in $(nix-store -q --requisites {' '.join(local)} | grep 'drv$'); do"
        " for input in $(nix-store -q --references $path); do echo $path $input; done; done"
    ).splitlines()
    stored = query(
        "SELECT '/nix/store/' || a.path || ' /nix/store/' || b.path FROM derivation_inputs"
        " JOIN derivations a ON a.id = derivation_id JOIN derivations b ON b.id = input_id"
    ).splitlines()
    t.assertGreater(len(stored), 3)
    t.assertEqual(sorted(stored), sorted(expected))

with subtest("S3 has the .drv files that builders need, and PostgreSQL has none"):
    t.assertEqual(query("SELECT count(*) FROM scope_derivations WHERE bundle_id IS NULL"), "0")
    bundles = query("SELECT DISTINCT replace(bundle_id::text, '-', '') FROM scope_derivations")
    for bundle in bundles.split():
        services.succeed(
            f"aws s3 cp s3://nixsmith/derivations/{bundle}.zst - | zstd -dc >> /tmp/bundles"
        )
    size = services.succeed("stat -c %s /tmp/bundles").strip()
    # Each file has its name and two lengths of four bytes before it.
    expected = services.succeed(
        f"for path in $(nix-store -q --requisites {' '.join(local)} | grep 'drv$');"
        " do basename $path | tr -d '\\n'; printf 12345678; cat $path; done | wc -c"
    ).strip()
    t.assertEqual(size, expected)

with subtest("The log of a running build can be followed"):
    commit = commit_flake(
        "cat > flake.nix <<'EOF'\n"
        '{ outputs = _: { packages.x86_64-linux.slow = derivation { name = "slow";'
        ' system = "x86_64-linux"; builder = "/bin/sh"; args = [ "-ec"'
        ' "echo first line; i=0; while [ $i -lt 20000000 ]; do i=$((i+1)); done;'
        ' echo last line >&2; echo > $out" ]; }; }; }\nEOF',
        "slow",
    )
    build = add_build(commit, "scopes.repo_id IS NULL")
    wait_until(
        services,
        f"[[ -n $(psql {DATABASE_URL} -Atc 'SELECT 1 FROM build_steps WHERE build_id = {build}') ]]",
    )
    address = f"{API}/{log_name(build, '.slow')}?follow=true"
    services.succeed(
        f"curl -sSN -H 'authorization: Bearer {SESSION}' '{address}' > /tmp/followed 2>&1 &"
    )
    wait_until(services, "grep 'first line' /tmp/followed")
    t.assertEqual(json.loads(api(f"builds/{build}"))["build"]["state"], "building")
    services.fail("grep 'last line' /tmp/followed")
    wait_for_build(build, "succeeded")
    wait_until(services, "grep 'event: end' /tmp/followed")
    services.succeed("grep 'last line' /tmp/followed")
    t.assertEqual(json.loads(api(f"builds/{build}"))["build"]["title"], "change")

with subtest("One broken output does not stop the others, and other systems are skipped"):
    commit = commit_flake(
        "cat > flake.nix <<'EOF'\n"
        '{ outputs = _: let d = system: name: derivation { inherit system name; builder = "/bin/sh"; args = [ "-c" "echo > $out" ]; };'
        ' in { packages.x86_64-linux = { good = d "x86_64-linux" "good"; bad = throw "this is broken"; no = false;'
        ' made-up = { type = "derivation"; name = "made-up"; system = "x86_64-linux";'
        ' drvPath = "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-made-up.drv"; };'
        ' set.a = 1; group = { recurseForDerivations = true; a = d "x86_64-linux" "a"; b = 1; }; };'
        ' packages.aarch64-linux.arm = throw "evaluated"; }; }\nEOF',
        "partly-broken",
    )
    build = add_build(commit, "scopes.repo_id IS NULL")
    wait_for_build(build, "failed")
    rows = query(
        "SELECT attribute, state, reason LIKE '%this is broken%' OR reason LIKE '%aarch64-linux'"
        " OR reason IN ('It is not a package', 'Its derivation does not exist')"
        f" FROM outputs WHERE build_id = {build} ORDER BY attribute"
    ).splitlines()
    t.assertEqual(
        rows,
        [
            "packages.aarch64-linux.arm|skipped|t",
            "packages.x86_64-linux.bad|failed|t",
            "packages.x86_64-linux.good|succeeded|",
            "packages.x86_64-linux.group.a|succeeded|",
            "packages.x86_64-linux.made-up|failed|t",
            "packages.x86_64-linux.no|failed|t",
            "packages.x86_64-linux.set|failed|t",
        ],
    )

with subtest("A flake that cannot be read fails the build with Nix's message"):
    commit = commit_flake("echo '{ outputs = ' > flake.nix", "unreadable")
    build = add_build(commit, "scopes.repo_id IS NULL")
    wait_for_build(build, "failed")
    t.assertIn("syntax error", query(f"SELECT reason FROM builds WHERE id = {build}"))
    wait_for_status(commit, "failure", "Error: syntax error, unexpected end of file")

with subtest("Import from derivation works for a trusted build, and not for a pull request"):
    importing_flake = (
        "cat > flake.nix <<'EOF'\n"
        # Ignored until the Repository accepts it.
        "{ nixConfig.allow-import-from-derivation = false; nixConfig.sandbox = false;"
        ' nixConfig.extra-substituters = [ "http://cache.example" ];'
        ' nixConfig.extra-trusted-public-keys = [ "example-1:key" ];'
        ' outputs = _: let run = name: script: derivation { inherit name; system = "x86_64-linux";'
        ' builder = "/bin/sh"; args = [ "-ec" script ]; }; in { packages.x86_64-linux.imported ='
        ' run (import (run "generated" "echo builtins.typeOf 7 > $out")) "echo > $out"; }; }\nEOF'
    )
    commit = commit_flake(importing_flake, "import")
    query(
        "INSERT INTO scopes (cache_id, repo_id, pull_request)"
        " SELECT cache_id, id, 7 FROM repos WHERE name = 'test-flake'"
    )
    trusted = add_build(commit, "scopes.repo_id IS NULL")
    untrusted = add_build(commit, "scopes.pull_request = 7")
    wait_for_build(trusted, "succeeded")
    wait_for_build(untrusted, "failed")
    outputs = (
        "SELECT state, derivations.name FROM outputs"
        " LEFT JOIN derivations ON derivations.id = derivation_id WHERE build_id = "
    )
    t.assertEqual(query(f"{outputs}{trusted}"), "succeeded|int")
    t.assertEqual(query(f"{outputs}{untrusted}"), "failed|")
    reason = query(f"SELECT reason FROM outputs WHERE build_id = {untrusted}")
    t.assertIn("allow-import-from-derivation", reason)

with subtest("A Repository can accept the nixConfig of its flake"):
    accepting = {**REPO, "acceptFlakeConfig": True}
    control.succeed(apply(resource("Repository", "test-flake", accepting)))
    wait_for_condition("test-flake", "Accepted", "True")
    wait_for_row("SELECT accept_flake_config FROM repos WHERE name = 'test-flake'", "t")
    named_caches = "SELECT url, public_keys FROM flake_caches"
    t.assertEqual(query(named_caches), "")
    build = add_build(commit_flake(importing_flake, "nix-config"), "scopes.repo_id IS NULL")
    wait_for_build(build, "failed")
    reason = query(f"SELECT reason FROM outputs WHERE build_id = {build}")
    t.assertIn("allow-import-from-derivation", reason)
    t.assertEqual(query(named_caches), "http://cache.example|{example-1:key}")
    printed = api(f"builds/{build}/logs/evaluation")
    t.assertIn('The flake\'s setting "sandbox" is not used', printed)
    control.succeed(apply(resource("Repository", "test-flake", REPO)))
    wait_for_condition("test-flake", "Accepted", "True")

with subtest("Inputs of a flake are in the cache for the next evaluation"):
    services.succeed(
        "mkdir /tmp/input && echo 'from the input' > /tmp/input/text",
        "git -C /tmp/input init -b main && git -C /tmp/input add text",
        "git -C /tmp/input -c user.name=test -c user.email=test@localhost commit -m start",
        "git -C /tmp/input push http://nixsmith:only-for-tests@localhost:3000/nixsmith/input.git main",
    )

    def build_with_input(name: str) -> None:
        change = (
            "cat > flake.nix <<'EOF'\n"
            f'{{ inputs.input = {{ url = "git+http://{SERVICES_IP}:3000/nixsmith/input.git"; flake = false; }};'
            f' outputs = {{ input, ... }}: {{ packages.x86_64-linux.{name} = derivation {{ name = "{name}";'
            ' system = "x86_64-linux"; builder = "/bin/sh"; text = builtins.readFile "${input}/text";'
            ' args = [ "-ec" "echo $text > $out" ]; }; }; }\nEOF\n'
            "cp /tmp/flake.lock . 2> /dev/null || { git add flake.nix"
            " && nix --extra-experimental-features 'nix-command flakes' flake lock"
            " && cp flake.lock /tmp/flake.lock; }; git add flake.lock"
        )
        build = add_build(commit_flake(change, name), "scopes.repo_id IS NULL")
        wait_for_build(build, "succeeded")

    build_with_input("with-input")
    t.assertEqual(query("SELECT count(*) FROM cache_paths WHERE path LIKE '%-source'"), "1")
    # Now only the cache has it.
    services.succeed(f"curl --fail -s -X DELETE {REPO_API.removesuffix('test-flake')}input")
    build_with_input("without-input")

with subtest("Private inputs need the repo's credentials, and stay out of a public cache"):
    input_login = f"machine {SERVICES_IP} login nixsmith password only-for-tests"
    archive = f"http://{SERVICES_IP}:3000/nixsmith/secret/archive/main.tar.gz"
    services.succeed(
        f"curl --fail -s {REPO_API.removesuffix('repos/nixsmith/test-flake')}user/repos"
        ' -H \'content-type: application/json\' -d \'{"name": "secret", "private": true}\'',
        # The cache already has the contents of the other input.
        "echo 'only for some' > /tmp/input/text",
        "git -C /tmp/input -c user.name=test -c user.email=test@localhost commit -a -m secret",
        "git -C /tmp/input push http://nixsmith:only-for-tests@localhost:3000/nixsmith/secret.git main",
        f"echo '{input_login}' > /tmp/input-netrc",
    )
    # Forgejo notices a little later that the repo is not empty any more.
    wait_until(services, f"curl --fail -s --netrc-file /tmp/input-netrc -o /dev/null {archive}")
    services.fail(f"curl --fail -s -o /dev/null {archive}")
    commit = commit_flake(
        "cat > flake.nix <<'EOF'\n"
        f'{{ inputs.secret = {{ url = "{archive}";'
        " flake = false; }; outputs = { secret, ... }: { packages.x86_64-linux.private = derivation {"
        ' name = "private"; system = "x86_64-linux"; builder = "/bin/sh";'
        ' text = builtins.readFile "${secret}/text"; args = [ "-ec" "echo $text > $out" ]; }; }; }\nEOF\n'
        "git add flake.nix && nix --extra-experimental-features 'nix-command flakes'"
        " --option netrc-file /tmp/input-netrc flake lock && git add flake.lock",
        "private-input",
    )
    build = add_build(commit, "scopes.repo_id IS NULL")
    wait_for_build(build, "failed")

    control.succeed("kubectl delete secret inputs --ignore-not-found")
    with_credentials = {**REPO, "inputCredentialsSecretRef": {"name": "inputs"}}
    control.succeed(apply(resource("Repository", "test-flake", with_credentials)))
    wait_for_condition("test-flake", "InputsReady", "False")
    save_secret("inputs", {"netrc": input_login})
    wait_for_condition("test-flake", "InputsReady", "True")
    query(
        f"UPDATE builds SET state = 'queued', reason = NULL, finished_at = NULL WHERE id = {build}"
    )
    wait_for_build(build, "succeeded")
    t.assertEqual(query("SELECT count(*) FROM cache_paths WHERE path LIKE '%-source'"), "1")
    control.succeed(apply(resource("Repository", "test-flake", REPO)))

with subtest("An output that needs too much memory does not stop the others"):
    policy = {"evaluator": {"resources": {"limits": {"memory": "512Mi"}}}}
    control.succeed(apply(resource("BuilderPolicy", "default", policy)))
    commit = commit_flake(
        "cat > flake.nix <<'EOF'\n"
        '{ outputs = _: let d = name: more: derivation ({ inherit name; system = "x86_64-linux";'
        ' builder = "/bin/sh"; args = [ "-c" "echo > $out" ]; } // more);'
        " grow = builtins.foldl' (all: n: let new = builtins.genList (i: i * n) 1000000;"
        " in builtins.deepSeq new [ new all ]) [ ] (builtins.genList (i: i) 1000);"
        ' in { packages.x86_64-linux = { a = d "a" { }; greedy = d "greedy" { v = builtins.length grow; };'
        ' z = d "z" { }; }; }; }\nEOF',
        "greedy",
    )
    build = add_build(commit, "scopes.repo_id IS NULL")
    wait_for_build(build, "failed")
    rows = query(
        f"SELECT attribute, state, reason FROM outputs WHERE build_id = {build} ORDER BY attribute"
    ).splitlines()
    t.assertEqual(
        rows,
        [
            "packages.x86_64-linux.a|succeeded|",
            "packages.x86_64-linux.greedy|failed|Its evaluation needs more than 384 MiB of memory",
            "packages.x86_64-linux.z|succeeded|",
        ],
    )
    t.assertEqual(
        query(f"SELECT count(*) FROM attempts WHERE evaluated_build_id = {build}"), "1"
    )
    control.succeed(apply(resource("BuilderPolicy", "default", {})))

with subtest("A deleted evaluator pod is replaced"):
    # Without a node the pod cannot finish before it is deleted.
    control.succeed("kubectl cordon control worker")
    query(f"UPDATE builds SET state = 'queued', finished_at = NULL WHERE id = {trusted}")
    wait_until(
        control,
        "kubectl -n nixsmith-pods delete pod -l nixsmith.dev/kind=evaluate"
        " --field-selector status.phase=Pending | grep deleted",
    )
    control.succeed("kubectl uncordon control worker")
    wait_for_build(trusted, "succeeded")
    t.assertEqual(query(f"{outputs}{trusted}"), "succeeded|int")
    attempts = f"SELECT state, reason FROM attempts WHERE evaluated_build_id = {trusted}"
    t.assertEqual(
        query(f"{attempts} ORDER BY created_at").splitlines(),
        ["finished|", "lost|the pod disappeared", "finished|"],
    )

with subtest("A step pod that is deleted while the server is paused is replaced"):
    # Without a node the pod cannot finish before it is deleted.
    control.succeed("kubectl cordon control worker")
    query(f"UPDATE outputs SET state = 'waiting', reason = NULL WHERE build_id = {first} AND state = 'failed'")
    query(
        "UPDATE builds SET state = 'building', planned_at = NULL, finished_at = NULL,"
        f" retried_at = now() WHERE id = {first}"
    )
    running = "SELECT id FROM attempts WHERE step_id IS NOT NULL AND finished_at IS NULL"
    wait_until(services, f'[[ -n $(psql {DATABASE_URL} -Atc "{running}") ]]')
    lost = query(running)
    wait_until(control, f"kubectl -n nixsmith-pods get pod build-{lost}")
    control.succeed("pkill -STOP -x nixsmith-server")
    control.succeed(f"kubectl -n nixsmith-pods delete pod build-{lost} --grace-period=1")
    control.succeed("pkill -CONT -x nixsmith-server")
    wait_for_row(f"SELECT state, reason FROM attempts WHERE id = '{lost}'", "lost|the pod disappeared")
    control.succeed("kubectl uncordon control worker")
    wait_for_build(first, "failed")
    # Nothing that worked was built again.
    again = query(
        "SELECT DISTINCT name FROM step_derivations JOIN derivations ON derivations.id = derivation_id"
        f" WHERE step_id >= (SELECT step_id FROM attempts WHERE id = '{lost}')"
    )
    t.assertEqual(again, "broken")

with subtest("A pull request builds from its own sources, and its results stay its own"):
    commit = commit_flake(
        "cat > flake.nix <<'EOF'\n"
        '{ outputs = _: let run = name: script: derivation { inherit name; system = "x86_64-linux";'
        ' builder = "/bin/sh"; args = [ "-ec" script ]; };'
        ' text = builtins.toFile "text" "from the pull request\\n";'
        ' both = run "both" "read -r line < ${text}; echo $line > $out";'
        ' use = name: run name "read -r line < ${both}; echo ${name} $line > $out";'
        ' in { packages.x86_64-linux = { first = use "pr-first"; second = use "pr-second"; }; }; }\nEOF',
        "pull-request",
    )
    build = add_build(commit, "scopes.pull_request = 7")
    wait_for_build(build, "succeeded")
    paths = query(
        "SELECT path, pull_request FROM cache_paths JOIN scopes ON scopes.id = scope_id"
        " WHERE path LIKE '%-pr-first' OR path LIKE '%-text' OR path LIKE '%-both'"
    ).splitlines()
    t.assertEqual(len(paths), 3)
    for path in paths:
        name, pull_request = path.split("|")
        t.assertEqual(pull_request, "7")
        services.fail(
            f"curl -sf http://{CONTROL_IP}:8080/cache/main/{name.split('-')[0]}.narinfo"
        )

with subtest("32-bit programs run in builds"):
    commit = commit_flake(
        "cp -L /etc/program32 . && git add program32 && cat > flake.nix <<'EOF'\n"
        '{ outputs = _: { packages.x86_64-linux.bits = derivation { name = "bits";'
        ' system = "x86_64-linux"; builder = ./program32; args = [ (placeholder "out") ]; }; }; }\nEOF',
        "bits",
    )
    wait_for_build(add_build(commit, "scopes.repo_id IS NULL"), "succeeded")


def build_hungry(name: str, parts: int, pause: int) -> tuple[int, int]:
    """Builds something that uses 16 MiB more at a time and counts to `pause` in between, to give
    the pod time to grow. Returns how many pods it took, and the memory of the last one in MiB."""
    commit = commit_flake(
        "cat > flake.nix <<'EOF'\n"
        f'{{ outputs = _: {{ packages.x86_64-linux.{name} = derivation {{ name = "{name}";'
        ' system = "x86_64-linux"; builder = "/bin/sh"; args = [ "-ec"'
        ' "part=x; for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24;'
        f" do part=$part$part; done; i=0; while [ $i -lt {parts} ]; do i=$((i+1));"
        f' eval \\"keep$i=\\\\$part\\"; j=0; while [ $j -lt {pause} ]; do j=$((j+1)); done; done;'
        ' echo done > $out" ]; }; }; }\nEOF',
        name,
    )
    build = add_build(commit, "scopes.repo_id IS NULL")
    wait_for_build(build, "succeeded")
    pods, memory = query(
        "SELECT count(*), max(steps.memory) / 1024 / 1024 FROM attempts JOIN steps ON steps.id = step_id"
        f" JOIN build_steps USING (step_id) WHERE build_id = {build}"
    ).split("|")
    return int(pods), int(memory)


HUNGRY_POLICY = {
    "builder": {"maxMemory": "1Gi", "resources": {"limits": {"memory": "256Mi"}}},
}

with subtest("A pod gets more memory while it builds, and the build goes on"):
    control.succeed(apply(resource("BuilderPolicy", "default", HUNGRY_POLICY)))
    # One pod did it, with more memory than it started with.
    t.assertIn(build_hungry("hungry", 25, 1_000_000), [(1, 512), (1, 1024)])

with subtest("On a node without room for twice the memory, a pod gets what fits"):
    selector = {"kubernetes.io/hostname": "worker"}
    policy = {**HUNGRY_POLICY, "nodeSelector": selector}
    control.succeed(apply(resource("BuilderPolicy", "default", policy)))
    # The memory of the last builder has to be free again.
    wait_until(control, "[[ -z $(kubectl -n nixsmith-pods get pods -o name) ]]")
    node = json.loads(control.succeed("kubectl get node worker -o json"))
    allocatable = int(node["status"]["allocatable"]["memory"].removesuffix("Ki")) // 1024
    used = control.succeed("kubectl describe node worker | grep -E '^ +memory +'").split()[1]
    # Room for the pod with its 256 MiB and for 128 MiB more, but not for 256 MiB more.
    filler = allocatable - int(used.removesuffix("Mi")) - 256 - 192
    image = control.succeed(
        "kubectl get node worker -o json | grep -oE '[a-z0-9./-]+mirrored-pause:[0-9.]+' | head -1"
    ).strip()
    container = {
        "name": "filler",
        "image": image,
        "imagePullPolicy": "Never",
        "resources": {"requests": {"memory": f"{filler}Mi"}},
    }
    pod = {
        "apiVersion": "v1",
        "kind": "Pod",
        "metadata": {"name": "filler", "namespace": "default"},
        "spec": {"nodeSelector": selector, "containers": [container]},
    }
    control.succeed(
        apply(pod), "kubectl -n default wait --for=condition=Ready pod/filler --timeout=-1s"
    )
    t.assertEqual(build_hungry("squeezed", 15, 3_000_000), (1, 384))
    control.succeed("kubectl -n default delete pod filler --now")
    control.succeed(apply(resource("BuilderPolicy", "default", {})))

SMALL_FLAKE = (
    "cat > flake.nix <<'EOF'\n"
    '{ outputs = _: { packages.x86_64-linux.NAME = derivation { name = "NAME";'
    ' system = "x86_64-linux"; builder = "/bin/sh"; args = [ "-c" "echo > $out" ]; }; }; }\nEOF'
)

with subtest("A push starts exactly one build, and a push to another branch none"):
    ignored = commit_flake(SMALL_FLAKE.replace("NAME", "ignored"), "other")
    commit = commit_flake(SMALL_FLAKE.replace("NAME", "pushed"), "main")
    wait_for_build(build_of(commit), "succeeded")
    t.assertEqual(list(wait_for_status(commit, "success", "1 output")), ["nixsmith"])
    t.assertEqual(query(f"SELECT count(*) FROM builds WHERE commit_id = '{commit}'"), "1")
    t.assertEqual(query(f"SELECT count(*) FROM builds WHERE commit_id = '{ignored}'"), "0")
    t.assertEqual(query("SELECT count(*) FROM events"), "1")
    [ref] = json.loads(api(f"builds/{build_of(commit)}"))["build"]["refs"]
    t.assertEqual((ref["name"], ref["author"]), ("main", "nixsmith"))

with subtest("Someone can start a build of the other branch"):
    wanted = json.dumps({"repo": "test-flake", "reference": "other"})
    started = json.loads(api("builds", f"-H 'content-type: application/json' -d '{wanted}'"))
    t.assertEqual((started["commit"], started["started_by"]), (ignored, "nixsmith"))
    wait_for_build(started["id"], "succeeded")

with subtest("A new webhook secret works at once, and nobody else's webhook is touched"):
    other = {"url": "http://someone.else/", "content_type": "json"}
    body = json.dumps({"type": "forgejo", "config": other, "events": ["push"]})
    services.succeed(
        f"curl --fail -s {REPO_API}/hooks -H 'content-type: application/json' -d '{body}'"
    )
    before = {hook["id"] for hook in webhooks()}
    control.succeed(apply(resource("GitHost", "git", {**GIT_HOST, "webhookRotation": 1})))
    wait_for_row("SELECT rotation, state FROM webhooks", "1|ready")
    after = {hook["id"] for hook in webhooks()}
    t.assertEqual((len(before), len(after), len(before & after)), (2, 2, 1))
    commit = commit_flake(SMALL_FLAKE.replace("NAME", "rotated"), "main")
    wait_for_build(build_of(commit), "succeeded")
    t.assertEqual(query("SELECT count(*) FROM events"), "2")
