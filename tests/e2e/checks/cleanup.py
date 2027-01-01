def paths_of(cache: str) -> set[str]:
    """The names of what a cache has, without the hashes."""
    names = query(
        "SELECT substr(path, 34) FROM cache_paths JOIN scopes ON scopes.id = scope_id"
        f" JOIN caches ON caches.id = cache_id WHERE caches.name = '{cache}'"
    )
    return set(names.splitlines())


with subtest("A second cache without limits has a path"):
    save_secret("system-readers", {"laptop": "read-password"})
    save_secret("system-pushers", {"ci": "push-token"})
    save_secret(
        "system-signing",
        {
            "trusted": signing_key("nixsmith-system-1"),
            "untrusted": signing_key("nixsmith-system-untrusted-1"),
        },
    )
    control.succeed(apply(resource("Cache", "system", CACHE_SPEC)))
    control.succeed("kubectl wait --timeout=-1s --for=condition=Ready cache/system")
    push_file("unlimited")
    t.assertEqual(paths_of("system"), {"unlimited"})

with subtest("Clean-up removes what is old and keeps what branches need"):
    commit = commit_flake(
        "cat > flake.nix <<'EOF'\n"
        '{ outputs = _: let run = name: script: derivation { inherit name; system = "x86_64-linux";'
        ' builder = "/bin/sh"; args = [ "-ec" script ]; }; base = run "base" "echo base > $out";'
        ' in { packages.x86_64-linux.kept = run "kept" "echo ${base} > $out"; }; }\nEOF',
        "main",
    )
    wait_for_build(build_of(commit), "succeeded")
    before = paths_of("main")
    system_before = paths_of("system")
    t.assertLessEqual({"base", "kept", "ignored", "one", "pushed", "tool-1"}, before)
    query("UPDATE objects SET last_needed_at = now() - interval '90 days'")
    query(
        "UPDATE chunks SET last_needed_at = now() - interval '90 days',"
        " created_at = now() - interval '90 days'"
    )
    MAIN_CACHE = {**MAIN_CACHE, "retention": {"maxAge": "30d"}}
    control.succeed(apply(resource("Cache", "main", MAIN_CACHE)))
    # New limits apply at once.
    wait_until(
        services,
        f"[[ $(psql {DATABASE_URL} -Atc 'SELECT count(*) FROM chunks')"
        " == $(aws s3 ls --recursive s3://nixsmith/chunks/ | wc -l) ]]"
        f" && [[ $(psql {DATABASE_URL} -Atc \"SELECT count(*) FROM cache_paths"
        " WHERE path LIKE '%-one'\") == 0 ]]"
        f" && [[ $(psql {DATABASE_URL} -Atc 'SELECT count(*) FROM chunks"
        " WHERE id NOT IN (SELECT chunk_id FROM object_chunks)') == 0 ]]",
    )
    left = paths_of("main")
    print(before - left, left)
    # `ignored` was started by hand, on a branch that is not built otherwise.
    t.assertEqual(left, {"base", "kept"})
    # This cache has no limits.
    t.assertEqual(paths_of("system"), system_before)

with subtest("What clean-up kept can still be downloaded with all it needs"):
    kept = "/nix/store/" + query("SELECT path FROM cache_paths WHERE path LIKE '%-kept'")
    services.succeed(
        "nix --extra-experimental-features nix-command copy --no-check-sigs"
        f" --from http://{CONTROL_IP}:8080/cache/main --to /tmp/cleaned {kept}",
        f"cat /tmp/cleaned$(cat /tmp/cleaned{kept}) | grep '^base$'",
    )

with subtest("An update of the server interrupts nobody, and the new one takes over"):
    print(server_log())
    services.succeed(
        f"(while [ ! -e /tmp/updated ]; do curl -sf -o /dev/null http://{CONTROL_IP}:8080/api/v1/caches"
        " || echo failed; sleep 0.05; done; echo ended) > /tmp/requests 2>&1 &"
    )
    control.succeed(
        "kubectl rollout restart deployment/nixsmith",
        "kubectl rollout status deployment/nixsmith",
    )
    wait_until(control, "[ $(pgrep -cx nixsmith-server) = 1 ]")
    services.succeed("touch /tmp/updated")
    wait_until(services, "grep ended /tmp/requests")
    t.assertEqual(services.succeed("cat /tmp/requests"), "ended\n")
    commit = commit_flake(SMALL_FLAKE.replace("NAME", "updated"), "main")
    wait_for_build(build_of(commit), "succeeded")

with subtest("Metrics are only on the port that is not public"):
    metrics = control.succeed(f"curl -sf http://{monitoring_address()}/metrics")
    print(metrics)
    t.assertIn("\nnixsmith_leader 1\n", metrics)
    t.assertRegex(metrics, r'\nnixsmith_cache_size_bytes\{cache="system"\} [1-9]')
    ended = r'nixsmith_ended_pods_total\{kind="build",state="finished"\} [1-9]'
    t.assertRegex(metrics, ended)
    succeeded = r'nixsmith_build_duration_seconds_count\{repo="test-flake",state="succeeded"\} [1-9]'
    t.assertRegex(metrics, succeeded)
    for path in ["metrics", "healthz", "readyz"]:
        # Unknown addresses are pages of the web UI.
        page = services.succeed(f"curl -s http://{CONTROL_IP}:8080/{path}")
        t.assertIn("<!doctype html>", page.lower())

with subtest("Removing the repository removes its webhook only"):
    control.succeed("kubectl delete repository test-flake")
    wait_for_row("SELECT count(*) FROM webhooks", "0")
    t.assertEqual([hook["config"]["url"] for hook in webhooks()], ["http://someone.else/"])

with subtest("Pods and their secrets are gone when nothing is left to do"):
    wait_until(control, "[[ -z $(kubectl -n nixsmith-pods get pods,secrets -o name) ]]")
    print(server_log())
