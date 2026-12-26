CACHE = f"http://{CONTROL_IP}:8080/cache/system"
CACHE_SPEC = {
    "readersSecretRef": {"name": "system-readers"},
    "pushersSecretRef": {"name": "system-pushers"},
    "signingKeySecretRef": {"name": "system-signing"},
    "upstreams": [],
}


def public_keys() -> str:
    return control.succeed("kubectl get cache system -o jsonpath='{.status.publicKeys[*]}'")


def fetch(target: str, public_key: str) -> str:
    return (
        f"{NIX} copy --option trusted-public-keys '{public_key}' --option netrc-file /tmp/netrc"
        f" --option narinfo-cache-positive-ttl 0 --from {CACHE} --to {target} {SYSTEM} 2>&1"
    )


def wait_for_problem(message: str) -> None:
    """Of the cache `system`, which is then not served."""
    problem = "kubectl get cache system -o jsonpath='{.status.conditions[0].message}'"
    control.wait_until_succeeds(f"[[ $({problem}) == '{message}' ]]", timeout=30)
    control.succeed("kubectl wait --timeout=1s --for=condition=Ready=False cache/system")


with subtest("A cache without its secrets is not served and says which one is missing"):
    control.succeed(apply(resource("Cache", "system", CACHE_SPEC)))
    wait_for_problem('Secret "system-readers" does not exist')
    save_secret("system-readers", {"laptop": "read-password"})
    save_secret("system-pushers", {"ci": "push-token"})
    wait_for_problem('Secret "system-signing" does not exist')
    status = worker.succeed(f"curl -s -o /dev/null -w '%{{http_code}}' {CACHE}/nix-cache-info")
    t.assertEqual(status, "404")

with subtest("The cache is ready with the keys of the admin"):
    key = signing_key("nixsmith-system-1")
    save_secret(
        "system-signing",
        {"trusted": key, "untrusted": signing_key("nixsmith-system-untrusted-1")},
    )
    control.succeed("kubectl wait --timeout=30s --for=condition=Ready cache/system")
    first_key = public_key_of(key)
    t.assertEqual(public_keys(), first_key)

with subtest("A NixOS system can be uploaded"):
    push = f"push system {SYSTEM} --json 2> /dev/null"
    login = f"NIXSMITH_SERVER=http://{CONTROL_IP}:8080 NIXSMITH_TOKEN=push-token"
    uploaded = json.loads(services.succeed(f"{login} nixsmith {push}"))
    t.assertEqual(uploaded["uploaded"], uploaded["paths"])
    # The second time, everything is there.
    repeated = json.loads(services.succeed(f"{login} nixsmith {push}"))
    t.assertEqual((repeated["uploaded"], repeated["paths"]), (0, uploaded["paths"]))

with subtest("The stored sizes and references match what Nix reports"):
    requisites = services.succeed(f"nix-store --query --requisites {SYSTEM}").split()
    sizes = services.succeed(f"nix-store --query --size {' '.join(requisites)}").split()
    references = services.succeed(
        f"for path in {' '.join(requisites)}; do nix-store --query --references $path | tr '\\n' ' '; echo; done"
    ).split("\n")
    expected = {
        path: (int(size), sorted(refs.split()))
        for path, size, refs in zip(requisites, sizes, references)
    }
    rows = services.succeed(
        f"psql {DATABASE_URL} -Atc \"SELECT json_agg(json_build_array(path, nar_size, refs))"
        " FROM path_info JOIN scopes ON scopes.id = scope_id JOIN caches ON caches.id = cache_id"
        " WHERE caches.name = 'system'\""
    )
    stored = {
        f"/nix/store/{path}": (size, sorted(f"/nix/store/{ref}" for ref in refs))
        for path, size, refs in json.loads(rows)
    }
    print(f"{len(stored)} paths, {sum(size for size, _ in stored.values())} bytes")
    t.assertGreater(len(stored), 100)
    t.assertEqual(stored, expected)

with subtest("The private cache refuses anonymous reads"):
    status = worker.succeed(f"curl -s -o /dev/null -w '%{{http_code}}' {CACHE}/nix-cache-info")
    t.assertEqual(status, "401")
    worker.succeed("touch /tmp/netrc")
    worker.fail(fetch("/tmp/anonymous", first_key))

with subtest("Nix refuses the cache's paths without the right key"):
    worker.succeed(f"echo 'machine {CONTROL_IP} login any password read-password' > /tmp/netrc")
    other_key = worker.succeed(
        f"{NIX} key generate-secret --key-name nixsmith-system-1 | {NIX} key convert-secret-to-public"
    )
    output = worker.fail(fetch("/tmp/wrong-key", other_key))
    print(output)
    t.assertIn("signature", output)

with subtest("Plain nix copy fetches the system with signatures checked"):
    worker.succeed(fetch("/tmp/system", first_key))
    worker.succeed(
        f"{NIX} store verify --store /tmp/system --recursive --sigs-needed 1"
        f" --option trusted-public-keys '{first_key}' {SYSTEM}"
    )

with subtest("A cache whose untrusted key is also a trusted one is not served"):
    both = [key, signing_key("nixsmith-system-2")]
    save_secret("system-signing", {"trusted": "\n".join(both), "untrusted": key})
    wait_for_problem('Secret "system-signing" has the same key in "trusted" and "untrusted"')

with subtest("During a rotation both the old and the new key work, without a restart"):
    untrusted = signing_key("nixsmith-system-untrusted-1")
    save_secret("system-signing", {"trusted": "\n".join(both), "untrusted": untrusted})
    keys = [public_key_of(key) for key in both]
    control.wait_until_succeeds(
        "kubectl get cache system -o jsonpath='{.status.publicKeys[1]}' | grep system-2", timeout=30
    )
    t.assertEqual(public_keys().split(), keys)
    worker.succeed(fetch("/tmp/old", keys[0]), fetch("/tmp/new", keys[1]))
