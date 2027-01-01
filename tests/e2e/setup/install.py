import json
from typing import Any

start_cluster()

S3_KEY_ID = services.succeed("printenv AWS_ACCESS_KEY_ID").strip()
S3_KEY = services.succeed("printenv AWS_SECRET_ACCESS_KEY").strip()
CONTROL_IP = control.succeed(
    "kubectl get node control -o jsonpath='{.status.addresses[?(@.type==\"InternalIP\")].address}'"
)
VALUES = {
    "publicUrl": f"http://{CONTROL_IP}:8080",
    "database": {"existingSecret": {"name": "database"}},
    "s3": {
        "bucket": "nixsmith",
        "region": "garage",
        "endpoint": f"http://{SERVICES_IP}:3900",
        "existingSecret": "s3",
    },
    "webhooks": {"existingSecret": {"name": "webhooks"}},
    "oidc": {
        "issuer": f"http://{SERVICES_IP}:3000",
        "group": "ci",
        "existingSecret": {"name": "oidc"},
    },
    "service": {"server": {"type": "NodePort", "ports": {"http": {"nodePort": 8080}}}},
    "defaultPodOptions": {
        # Some tests stop its process for a moment.
        "nodeSelector": {"kubernetes.io/hostname": "control"},
    },
    "persistence": {
        "certificates": {
            "type": "secret",
            "name": "database-certificates",
            "defaultMode": 0o600,
            "globalMounts": [{"path": "/certificates", "readOnly": True}],
        }
    },
    "workers": {
        "namespace": "nixsmith-pods",
        # The machines are small.
        "builder": {"resources": None},
        "evaluator": {"resources": None},
        "networkPolicy": {
            "trustedEgress": [
                {"to": [{"ipBlock": {"cidr": f"{SERVICES_IP}/32"}}], "ports": [{"port": 3000}]}
            ]
        },
    },
}


# What a secret store would have. It outlives the cluster.
SECRETS: dict[str, dict[str, str]] = {}


def apply(document: dict[str, Any]) -> str:
    return f"kubectl apply -f - 2>&1 <<'EOF'\n{json.dumps(document)}\nEOF"


def save_secret(name: str, values: dict[str, str]) -> None:
    SECRETS[name] = values
    secret = {"apiVersion": "v1", "kind": "Secret", "metadata": {"name": name}}
    control.succeed(apply({**secret, "stringData": values}))


def create_namespace() -> None:
    control.succeed(
        "kubectl create namespace nixsmith",
        "kubectl label namespace nixsmith pod-security.kubernetes.io/enforce=restricted",
        "kubectl config set-context --current --namespace nixsmith",
        f"cat > /tmp/values.json <<'EOF'\n{json.dumps(VALUES)}\nEOF",
    )


def install() -> None:
    print(
        control.succeed(
            f"helm install nixsmith {CHART} --namespace nixsmith --values /tmp/values.json 2>&1",
            "kubectl rollout status deployment/nixsmith",
        )
    )


def server_log() -> str:
    return control.succeed("kubectl logs deployment/nixsmith --tail=-1")


with subtest("Forgejo knows Nixsmith and has a group for it"):
    forgejo_api = f"http://nixsmith:only-for-tests@{SERVICES_IP}:3000/api/v1"
    post_json = "curl --fail-with-body -sS -H 'content-type: application/json'"
    services.succeed(f"{post_json} -d '{{\"username\": \"ci\"}}' {forgejo_api}/orgs")
    application = json.dumps(
        {
            "name": "Nixsmith",
            "confidential_client": True,
            "redirect_uris": [f"http://{CONTROL_IP}:8080/auth/callback"],
        }
    )
    OIDC_CLIENT = json.loads(
        services.succeed(f"{post_json} -d '{application}' {forgejo_api}/user/applications/oauth2")
    )

with subtest("The chart installs Nixsmith under the strictest Pod Security Standard"):
    create_namespace()
    # Through the pooler, which takes a client certificate instead of a password.
    files = {"tls.crt": "client.crt", "tls.key": "client.key", "ca.crt": "ca.crt"}
    certificates = {
        key: services.succeed(f"cat /etc/certificates/{file}") for key, file in files.items()
    }
    save_secret("database-certificates", certificates)
    save_secret(
        "database",
        {
            "uri": f"postgresql://nixsmith@{SERVICES_IP}:6432/nixsmith?sslmode=verify-full"
            "&sslcert=/certificates/tls.crt&sslkey=/certificates/tls.key"
            "&sslrootcert=/certificates/ca.crt"
        },
    )
    save_secret("s3", {"AWS_ACCESS_KEY_ID": S3_KEY_ID, "AWS_SECRET_ACCESS_KEY": S3_KEY})
    save_secret("webhooks", {"key": "k" * 32})
    client = {"client-id": OIDC_CLIENT["client_id"], "client-secret": OIDC_CLIENT["client_secret"]}
    save_secret("oidc", client)
    install()
