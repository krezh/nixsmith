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
