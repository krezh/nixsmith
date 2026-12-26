def commit_echo(name: str) -> str:
    """A flake with one output that has its own name as contents."""
    return commit_flake(
        SMALL_FLAKE.replace("echo >", f"echo {name} >").replace("NAME", name), "main"
    )


def lose_file(name: str) -> None:
    """Deletes what a cached path consists of from S3."""
    chunks = query(
        "SELECT replace(chunk_id::text, '-', '') FROM cache_paths JOIN object_chunks"
        f" USING (object_id) WHERE path LIKE '%-{name}'"
    ).splitlines()
    t.assertEqual(len(chunks), 1)
    services.succeed(f"aws s3 rm s3://nixsmith/chunks/{chunks[0][:2]}/{chunks[0]}.zst")


def push_file(name: str) -> str:
    path = services.succeed(f"echo {name} > /tmp/{name} && nix-store --add /tmp/{name}").strip()
    services.succeed(f"{login} nixsmith push system {path}")
    return path


def read_from(cache: str, name: str) -> str:
    """The contents of a path, read with its signature checked."""
    path = query(f"SELECT DISTINCT path FROM cache_paths WHERE path LIKE '%-{name}'")
    key = public_key_of(main_key) if cache == "main" else keys[1]
    target = f"/tmp/read-{name}"
    worker.succeed(
        f"rm -rf {target}; {NIX} copy --option trusted-public-keys '{key}'"
        " --option netrc-file /tmp/netrc --option narinfo-cache-positive-ttl 0"
        " --option narinfo-cache-negative-ttl 0"
        f" --from http://{CONTROL_IP}:8080/cache/{cache} --to {target} /nix/store/{path}"
    )
    return worker.succeed(f"cat {target}/nix/store/{path}").strip()


def lose_cluster() -> None:
    """Removes everything of Nixsmith from Kubernetes. The server gets no chance to react."""
    control.succeed(
        "helm uninstall nixsmith --namespace nixsmith --wait",
        f"helm show crds {CHART} | kubectl delete --wait --timeout 60s -f -",
        "kubectl delete namespace nixsmith --timeout 120s",
        "kubectl delete namespace nixsmith-pods --ignore-not-found --timeout 120s",
    )


def prepare_cluster() -> None:
    create_namespace()
    for name, values in list(SECRETS.items()):
        save_secret(name, values)


def apply_resources() -> None:
    for document in [
        resource("GitHost", "git", GIT_HOST),
        resource("Cache", "main", MAIN_CACHE),
        resource("Cache", "system", CACHE_SPEC),
        resource("Repository", "test-flake", REPO),
    ]:
        control.succeed(apply(document))
    control.succeed("kubectl wait --timeout=60s --for=condition=Ready cache/main cache/system")
    wait_for_condition("test-flake", "WebhookReady", "True")


def times_built(commit: str) -> str:
    """How many pods worked on a commit, including those that evaluated it."""
    return query(
        "SELECT count(*) FROM attempts WHERE evaluated_build_id IN"
        f" (SELECT id FROM builds WHERE commit_id = '{commit}') OR step_id IN"
        " (SELECT step_id FROM build_steps JOIN builds ON builds.id = build_id"
        f" WHERE commit_id = '{commit}')"
    )


with subtest("A new cluster goes on with the current database and bucket"):
    apply_resources()
    current = commit_echo("current")
    wait_for_build(build_of(current), "succeeded")
    push_file("early")
    served_keys = public_keys()
    built = times_built(current)
    lose_cluster()
    prepare_cluster()
    install()
    apply_resources()
    print(server_log())
    t.assertIn("every file that the database needs is in S3", server_log())
    t.assertEqual(public_keys(), served_keys)
    worker.succeed(f"rm -rf /tmp/new && {fetch('/tmp/new', keys[1])}")
    t.assertEqual(read_from("main", "current"), "current")
    t.assertEqual(read_from("system", "early"), "early")
    t.assertEqual(len(webhooks()), 2)
    # Nothing is built that is there already.
    t.assertEqual(times_built(current), built)

with subtest("An empty database is not used with a bucket that has files"):
    services.succeed(f"pg_dump --format custom --file /tmp/old.dump {DATABASE_URL}")
    newer = commit_echo("newer")
    wait_for_build(build_of(newer), "succeeded")
    push_file("late")
    lose_file("current")
    lose_file("early")
    lose_cluster()
    services.succeed(
        "su -l postgres -c 'dropdb --force nixsmith && createdb --owner nixsmith nixsmith'"
    )
    prepare_cluster()
    control.succeed(
        f"helm install nixsmith {CHART} --namespace nixsmith --values /tmp/values.json"
    )
    control.wait_until_succeeds(
        "kubectl logs deployment/nixsmith | grep 'the database is empty, but the bucket has files'",
        timeout=60,
    )
    t.assertEqual(query("SELECT count(*) FROM pg_tables WHERE schemaname = 'public'"), "0")

with subtest("A new cluster repairs what an older database does not fit"):
    # The branch is at the commit that the old database knows.
    services.succeed(
        f"git -C /tmp/flake push --force"
        " http://nixsmith:only-for-tests@localhost:3000/nixsmith/test-flake.git"
        f" {current}:refs/heads/main",
        f"git -C /tmp/flake checkout -B main {current}",
        f"pg_restore --no-owner --exit-on-error --dbname {DATABASE_URL} /tmp/old.dump",
    )
    control.succeed(
        "kubectl rollout restart deployment/nixsmith",
        "kubectl rollout status deployment/nixsmith --timeout 90s",
    )
    apply_resources()
    wait_for_row(
        f"SELECT state FROM builds WHERE commit_id = '{current}' AND retried_at IS NOT NULL",
        "succeeded",
    )
    lines = server_log()
    print(lines)
    t.assertIn("files are missing in S3", lines)
    [named] = [line for line in lines.splitlines() if "a pushed path is lost" in line]
    t.assertIn("-early", named)
    t.assertEqual(public_keys(), served_keys)
    t.assertEqual(read_from("main", "current"), "current")
    worker.succeed(f"rm -rf /tmp/new && {fetch('/tmp/new', keys[1])}")
    # Clean-up knows the files that are newer than the database.
    services.wait_until_succeeds(
        f"[[ $(psql {DATABASE_URL} -Atc 'SELECT count(*) FROM chunks')"
        " == $(aws s3 ls --recursive s3://nixsmith/chunks/ | wc -l) ]]",
        timeout=30,
    )
    t.assertNotEqual(query("SELECT count(*) FROM chunks WHERE state = 'uploading'"), "0")

with subtest("The repaired caches take new builds and pushes"):
    commit = commit_echo("after")
    wait_for_build(build_of(commit), "succeeded")
    t.assertEqual(read_from("main", "after"), "after")
    # The client may remember for a while that the path is there.
    services.succeed("rm -rf ~/.cache/nix")
    push_file("early")
    t.assertEqual(read_from("system", "early"), "early")
    print(server_log())
