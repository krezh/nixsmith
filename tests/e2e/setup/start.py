def wait_until(machine: BaseMachine, command: str) -> None:
    """Has no time limit, because being slow is not a failure."""
    machine.succeed(f"until {{ {command}\n}} > /dev/null; do sleep 1; done")


def start_cluster() -> None:
    start_all()

    with subtest("PostgreSQL, S3 and Forgejo are ready"):
        services.wait_for_unit("postgresql.target")
        services.wait_for_unit("pgbouncer.service")
        services.wait_for_open_port(3000)
        services.wait_for_open_port(3900)
        services.succeed(
            "su -l forgejo -c 'GITEA_WORK_DIR=/var/lib/forgejo forgejo admin user create"
            " --admin --username nixsmith --password only-for-tests"
            " --email nixsmith@localhost --must-change-password=false'"
        )

    with subtest("The test flake is on Forgejo"):
        services.succeed(
            "mkdir /tmp/flake && cp -L /etc/test-flake/flake.nix /tmp/flake/",
            "git -C /tmp/flake init -b main",
            "git -C /tmp/flake add flake.nix",
            "git -C /tmp/flake -c user.name=test -c user.email=test@localhost commit -m start",
            "git -C /tmp/flake push"
            " http://nixsmith:only-for-tests@localhost:3000/nixsmith/test-flake.git main",
        )

    with subtest("Both Kubernetes nodes are ready"):
        control.wait_for_unit("k3s.service")
        for node in ["control", "worker"]:
            wait_until(control, f"kubectl get node {node}")
            control.succeed(f"kubectl wait --timeout=-1s --for=condition=Ready node/{node}")
        wait_until(control, "kubectl -n default get serviceaccount default")
