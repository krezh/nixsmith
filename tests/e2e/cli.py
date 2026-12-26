def cli(command: str, status: int = 0) -> str:
    """Runs the command line program with the login of `login.py`."""
    found, output = services.execute(f"nixsmith {command} 2> /tmp/cli-errors")
    errors = services.succeed("cat /tmp/cli-errors")
    t.assertEqual(found, status, f"nixsmith {command}\n{output}{errors}")
    return output if status != 2 else errors


def pushed_names() -> list[tuple[str, str]]:
    [main] = [cache for cache in json.loads(cli("caches --json")) if cache["name"] == "main"]
    return [(push["name"], push["pushed_by"]) for push in main["pushed"]]


def local_flake(name: str) -> None:
    """A flake that only this machine knows, and that Nixsmith has never built."""
    flake = SMALL_FLAKE.replace("NAME", name)
    services.succeed(f"mkdir -p /tmp/local && cd /tmp/local && {flake}")


def build_locally(name: str) -> str:
    return services.succeed(
        "nix --extra-experimental-features 'nix-command flakes' build --no-link"
        f" --print-out-paths /tmp/local#{name}"
    ).strip()


with subtest("The command line program lists repos, caches and builds"):
    t.assertRegex(cli("repos"), r"test-flake +Built ")
    t.assertRegex(cli("caches"), rf"main, public\n +Address +http://{CONTROL_IP}:8080/cache/main\n")
    failed = json.loads(cli("builds --repo test-flake --branch main --state failed --json"))
    t.assertEqual([build["id"] for build in failed["builds"]], [first])
    t.assertRegex(cli("builds --search start"), rf"^{first} +Failed +test-flake +main ")
    t.assertIn("nonsense", cli("builds --state nonsense", 2))

with subtest("The command line program shows a build and its logs"):
    shown = cli(f"show {first}")
    t.assertRegex(shown, r"Built +machine +NixOS system")
    t.assertRegex(shown.splitlines()[-1], r"^Failed +broken +Package +")
    t.assertEqual(json.loads(cli(f"show {first} --json")), json.loads(api(f"builds/{first}")))
    t.assertIn("does not exist", cli("show 999999", 2))
    for choice in ["", " broken", " packages.x86_64-linux.broken"]:
        t.assertEqual(cli(f"log {first}{choice}"), "this output always fails\n")
    cli(f"log {first} evaluation")
    t.assertIn("packages.x86_64-linux.one", cli(f"log {first} nothing", 2))

with subtest("The command line program starts a build and waits for it"):
    commit = commit_flake(SMALL_FLAKE.replace("NAME", "wanted"), "wanted")
    t.assertRegex(cli("start test-flake wanted --wait"), r"Built +wanted +Package")
    started = json.loads(cli(f"start test-flake {commit} --json"))
    t.assertEqual(started["commit"], commit)
    # The default branch.
    head = json.loads(cli("start test-flake --wait --json"))
    main_commit = services.succeed("git -C /tmp/flake rev-parse main").strip()
    t.assertEqual((head["commit"], head["state"]), (main_commit, "succeeded"))
    t.assertIn("does not exist", cli("start nothing main", 2))

with subtest("The command line program follows a log, and cancels the build"):
    commit = commit_flake(
        "cat > flake.nix <<'EOF'\n"
        '{ outputs = _: { packages.x86_64-linux.endless = derivation { name = "endless";'
        ' system = "x86_64-linux"; builder = "/bin/sh";'
        ' args = [ "-c" "echo first line; while :; do :; done" ]; }; }; }\nEOF',
        "endless",
    )
    endless = json.loads(cli("start test-flake endless --json"))["id"]
    services.wait_until_succeeds(
        f"[[ -n $(psql {DATABASE_URL} -Atc 'SELECT 1 FROM build_steps WHERE build_id = {endless}') ]]",
        timeout=60,
    )
    services.succeed(
        f"(nixsmith log {endless} endless --follow; echo ended $?) > /tmp/cli-log 2>&1 &"
    )
    services.wait_until_succeeds("grep '^first line' /tmp/cli-log", timeout=60)
    services.fail("grep ended /tmp/cli-log")
    wait_for_status(commit, "pending", "Building 1 output")
    cli(f"cancel {endless}")
    reason = query(f"SELECT reason FROM builds WHERE id = {endless}")
    t.assertRegex(reason, "^Cancelled by ")
    wait_for_status(commit, "error", reason)
    services.wait_until_succeeds("grep 'ended 0' /tmp/cli-log", timeout=30)
    # Waiting for something that did not succeed is a failure for scripts.
    t.assertIn("Cancelled", cli(f"show {endless} --wait", 1))
    # Also if nobody reads the result.
    status, _ = services.execute(f"set -o pipefail; nixsmith show {endless} --wait | true")
    t.assertEqual(status, 1)

with subtest("The command line program tries a build again"):
    again = json.loads(cli(f"retry {first} --wait --json", 1))
    t.assertEqual((again["id"], again["state"]), (first, "failed"))
    attempts = "SELECT count(*) FROM attempts JOIN step_derivations USING (step_id)"
    broken = f"{attempts} JOIN derivations ON derivations.id = derivation_id WHERE name = 'broken'"
    # The first one, the one after the lost pod, the lost pod, and this one.
    t.assertEqual(query(broken), "4")

with subtest("A finished result is pushed without building anything"):
    local_flake("tool-1")
    builds = query("SELECT count(*) FROM builds")
    cli("push main /tmp/local#tool-1 --name laptop", 2)
    t.assertEqual(query("SELECT count(*) FROM pushes WHERE name = 'laptop'"), "0")
    tool = build_locally("tool-1")
    push = json.loads(cli("push main /tmp/local#tool-1 --name laptop --json"))
    t.assertEqual((push["paths"], push["uploaded"], push["name"]), (1, 1, "laptop"))
    contents = worker.succeed(
        "nix --extra-experimental-features nix-command store cat"
        f" --store http://{CONTROL_IP}:8080/cache/main {tool}"
    )
    t.assertEqual(contents, "\n")
    t.assertEqual(query("SELECT count(*) FROM builds"), builds)
    # The same again, through a link.
    services.succeed(f"ln -sfn {tool} /tmp/result")
    t.assertIn("was there already", cli("push main /tmp/result --name laptop"))

with subtest("A path is pushed whatever its name is"):
    odd = services.succeed("echo odd > '/tmp/a?b+c=d' && nix-store --add '/tmp/a?b+c=d'").strip()
    cli(f"push main '{odd}'")
    t.assertEqual(
        query(f"SELECT count(*) FROM cache_paths WHERE '/nix/store/' || path = '{odd}'"), "1"
    )

with subtest("A push refuses a flake that builds something while it is read"):
    services.succeed(
        "mkdir -p /tmp/importing && cat > /tmp/importing/flake.nix <<'EOF'\n"
        "{ nixConfig.allow-import-from-derivation = true;"
        " outputs = _: { packages.x86_64-linux.default = import (derivation {"
        ' name = "built-by-import"; system = "x86_64-linux"; builder = "/bin/sh";'
        ' args = [ "-c" "echo {} > $out" ]; }); }; }\nEOF'
    )
    accepting = "NIX_CONFIG='accept-flake-config = true'"
    services.fail(f"{accepting} nixsmith push main path:/tmp/importing 2> /tmp/cli-errors")
    t.assertIn("allow-import-from-derivation", services.succeed("cat /tmp/cli-errors"))
    services.fail("ls -d /nix/store/*-built-by-import")

with subtest("A name keeps its newest push, until it is forgotten"):
    local_flake("tool-2")
    newer = build_locally("tool-2")
    cli("push main /tmp/local#tool-2 --name laptop")
    t.assertEqual(pushed_names(), [("laptop", "nixsmith")])
    roots = "SELECT '/nix/store/' || path FROM roots JOIN pushes ON pushes.id = push_id"
    t.assertEqual(query(f"{roots} WHERE name = 'laptop'"), newer)
    cli("push main --forget laptop")
    t.assertEqual(pushed_names(), [])
    t.assertIn("does not exist", cli("push main --forget laptop", 2))

with subtest("After a logout only what is public is left"):
    cli("logout")
    t.assertIn("no repos", cli("repos"))
    t.assertIn("nixsmith login", cli(f"retry {first}", 2))
    t.assertIn("nixsmith login", cli("push main /tmp/result", 2))
