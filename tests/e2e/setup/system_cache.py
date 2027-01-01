CACHE = f"http://{CONTROL_IP}:8080/cache/system"
CACHE_SPEC = {
    "readersSecretRef": {"name": "system-readers"},
    "pushersSecretRef": {"name": "system-pushers"},
    "signingKeySecretRef": {"name": "system-signing"},
    "upstreams": [],
}
login = f"NIXSMITH_SERVER=http://{CONTROL_IP}:8080 NIXSMITH_TOKEN=push-token"


def push_file(name: str) -> str:
    path = services.succeed(f"echo {name} > /tmp/{name} && nix-store --add /tmp/{name}").strip()
    services.succeed(f"{login} nixsmith push system {path}")
    return path
