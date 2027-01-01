def monitoring_address() -> str:
    """Only the address of the pod has this port."""
    pod_ip = control.succeed(
        "kubectl -n nixsmith get pods -l app.kubernetes.io/controller=server"
        " -o jsonpath='{.items[0].status.podIP}'"
    )
    return f"{pod_ip}:8081"


def reachable(trust: str) -> dict[str, bool]:
    """What a pod in the namespace for builds can connect to."""
    targets = {
        "server": "nixsmith.nixsmith.svc/80",
        "monitoring": monitoring_address().replace(":", "/"),
        "forgejo": f"{SERVICES_IP}/3000",
        "s3": f"{SERVICES_IP}/3900",
        "kubernetes": "kubernetes.default.svc/443",
        "node": f"{CONTROL_IP}/6443",
    }
    # A new pod needs a moment until its rules apply. Those of Nixsmith wait in the same way.
    api = "/dev/tcp/$KUBERNETES_SERVICE_HOST/$KUBERNETES_SERVICE_PORT"
    wait = f"while bash -c '< {api}'; do sleep 0.5; done\n"
    checks = wait + "\n".join(
        f"bash -c '< /dev/tcp/{address}' && echo {name}" for name, address in targets.items()
    )
    pod = {
        "apiVersion": "v1",
        "kind": "Pod",
        "metadata": {
            "name": f"network-{trust}",
            "namespace": "nixsmith-pods",
            "labels": {"nixsmith.dev/trust": trust},
        },
        "spec": {
            "restartPolicy": "Never",
            "containers": [
                {
                    "name": "nix",
                    "image": "nixsmith.test/nix:test",
                    "imagePullPolicy": "Never",
                    "command": ["bash", "-c", f"{checks}\ntrue"],
                }
            ],
        },
    }
    _, output = run_pod(pod)
    control.succeed(f"kubectl -n nixsmith-pods delete pod network-{trust} --now")
    return {name: name in output.splitlines() for name in targets}


with subtest("The server cannot create secrets in its own namespace"):
    account = "--as system:serviceaccount:nixsmith:nixsmith"
    control.succeed(f"kubectl auth can-i get secrets {account}")
    control.fail(f"kubectl auth can-i create secrets {account}")
    # Those of the pods.
    control.succeed(f"kubectl -n nixsmith-pods auth can-i create secrets {account}")

with subtest("Builds reach the server, and nothing else in the cluster"):
    closed = ["monitoring", "s3", "kubernetes", "node"]
    allowed = {"server": True, **{name: False for name in closed}}
    t.assertEqual(reachable("untrusted"), {**allowed, "forgejo": False})
    # The values add this address for trusted code.
    t.assertEqual(reachable("trusted"), {**allowed, "forgejo": True})
