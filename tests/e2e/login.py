import re
from html.parser import HTMLParser


class HiddenFields(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self.fields: dict[str, str] = {}

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        found = dict(attrs)
        if tag == "input" and found.get("type") == "hidden":
            self.fields[found.get("name") or ""] = found.get("value") or ""


def browse(address: str, options: str = "") -> str:
    """Returns where the browser is sent next."""
    return services.succeed(
        "curl --fail -sS -b /tmp/cookies -c /tmp/cookies -o /tmp/page"
        f" -w '%{{redirect_url}}' {options} '{address}'"
    ).strip()


def log_in() -> str:
    """Logs in on Forgejo, and returns the token of the session."""
    forgejo = f"http://{SERVICES_IP}:3000"
    browse(f"{forgejo}/user/login", "-d user_name=nixsmith -d password=only-for-tests")
    page = browse(f"http://{CONTROL_IP}:8080/auth/login?to=/caches")
    t.assertTrue(page.startswith(f"{forgejo}/login/oauth/authorize?"), page)
    browse(page)
    form = HiddenFields()
    form.feed(services.succeed("cat /tmp/page"))
    t.assertIn("client_id", form.fields)
    fields = " ".join(f"--data-urlencode '{k}={v}'" for k, v in form.fields.items())
    callback = browse(f"{forgejo}/login/oauth/grant", f"-d granted=true {fields}")
    t.assertTrue(callback.startswith(f"http://{CONTROL_IP}:8080/auth/callback?"), callback)
    t.assertEqual(browse(callback), f"http://{CONTROL_IP}:8080/caches")
    return services.succeed("awk '$6 == \"nixsmith_session\" { print $7 }' /tmp/cookies").strip()


with subtest("Someone in the group logs in with Forgejo and may act"):
    SESSION = log_in()
    who = services.succeed(
        f"curl --fail -sS -b nixsmith_session={SESSION} http://{CONTROL_IP}:8080/api/v1/me"
    )
    t.assertEqual(json.loads(who), {"name": "nixsmith", "may_act": True})

with subtest("The command line program logs in through the browser"):
    services.succeed(
        f"(nixsmith login http://{CONTROL_IP}:8080 --no-browser; echo ended $?) > /tmp/cli-login 2>&1 &"
    )
    services.wait_until_succeeds("grep '^http' /tmp/cli-login", timeout=10)
    page = services.succeed("grep '^http' /tmp/cli-login").strip()
    visited = []
    while page:
        visited.append(page)
        t.assertLess(len(visited), 8, visited)
        page = browse(page)
    # The last page is the one of the program itself.
    t.assertTrue(visited[-1].startswith("http://127.0.0.1:"), visited)
    services.wait_until_succeeds("grep ended /tmp/cli-login", timeout=10)
    said = services.succeed("cat /tmp/cli-login")
    t.assertIn("Logged in as nixsmith", said)
    t.assertIn("You may start builds and push.\nended 0", said)
    rights = services.succeed("stat -c %a /root/.local/state/nixsmith/session.json").strip()
    t.assertEqual(rights, "600")

with subtest("The server sends the web UI, compressed"):
    page = services.succeed(f"curl --fail -sS http://{CONTROL_IP}:8080/builds/1")
    programs = re.findall(r"/nixsmith-web-\w+_bg\.wasm", page)
    t.assertTrue(programs, page)
    headers = services.succeed(
        "curl --fail -sS -o /dev/null -D - -H 'accept-encoding: br'"
        f" http://{CONTROL_IP}:8080{programs[0]}"
    ).lower()
    t.assertIn("content-type: application/wasm", headers)
    t.assertIn("content-encoding: br", headers)
