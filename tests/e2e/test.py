import json
from typing import Any

FLAKE = f"git+http://{SERVICES_IP}:3000/nixsmith/test-flake.git"
BUILD_ALL = f"""
set -eu
if [[ -e /var/run/secrets/kubernetes.io ]]; then
  echo "the pod has access to Kubernetes"
  exit 1
fi
nix build --no-link -L \
  '{FLAKE}#one' '{FLAKE}#two' '{FLAKE}#fixed' \
  '{FLAKE}#checks.x86_64-linux.check' \
  '{FLAKE}#devShells.x86_64-linux.default' \
  '{FLAKE}#nixosConfigurations.machine.config.system.build.toplevel'
if nix build --no-link -L '{FLAKE}#broken' 2> /tmp/broken; then
  echo "the broken output was built"
  exit 1
fi
[[ $(< /tmp/broken) == *'this output always fails'* ]]
echo everything as expected
"""


def builder_pod(name: str, node: str, seccomp: dict[str, str]) -> dict[str, Any]:
    return {
        "apiVersion": "v1",
        "kind": "Pod",
        "metadata": {"name": name},
        "spec": {
            "nodeName": node,
            "restartPolicy": "Never",
            "hostUsers": False,
            "automountServiceAccountToken": False,
            "enableServiceLinks": False,
            "containers": [
                {
                    "name": "nix",
                    "image": "nixsmith.test/nix:test",
                    "imagePullPolicy": "Never",
                    "command": ["bash", "-c", BUILD_ALL],
                    "securityContext": {"procMount": "Unmasked", "seccompProfile": seccomp},
                }
            ],
        },
    }


def run_pod(pod: dict[str, Any]) -> tuple[str, str]:
    name = pod["metadata"]["name"]
    kubectl = f"kubectl -n {pod['metadata'].get('namespace', 'default')}"
    control.succeed(f"cat > /tmp/{name}.json <<'EOF'\n{json.dumps(pod)}\nEOF")
    control.succeed(f"{kubectl} apply -f /tmp/{name}.json")
    control.wait_until_succeeds(
        f"{kubectl} get pod {name} -o jsonpath='{{.status.phase}}' | grep -E 'Succeeded|Failed'",
        timeout=180,
    )
    phase = control.succeed(f"{kubectl} get pod {name} -o jsonpath='{{.status.phase}}'")
    output = control.succeed(f"{kubectl} logs {name}")
    print(output)
    return phase, output


start_cluster()

with subtest("PostgreSQL accepts the test user"):
    services.succeed("psql postgresql://nixsmith:nixsmith@127.0.0.1/nixsmith -c 'SELECT 1'")

with subtest("S3 returns what was stored"):
    services.succeed(
        "echo content > /tmp/in",
        "aws s3 cp /tmp/in s3://nixsmith/test",
        "aws s3 cp s3://nixsmith/test /tmp/out",
        "cmp /tmp/in /tmp/out",
    )

bundled = {"type": "Localhost", "localhostProfile": "nixsmith/builder.json"}
for node in ["control", "worker"]:
    with subtest(f"An unprivileged pod on {node} builds the test flake in Nix's sandbox"):
        phase, output = run_pod(builder_pod(f"builder-{node}", node, bundled))
        t.assertEqual(phase, "Succeeded")
        t.assertIn("everything as expected", output)

with subtest("Without the seccomp profile the build fails instead of running unsandboxed"):
    phase, output = run_pod(builder_pod("no-profile", "worker", {"type": "RuntimeDefault"}))
    t.assertEqual(phase, "Failed")
    t.assertIn("namespace", output)
