import json
import os
import sys
import tempfile
import unittest
import urllib.error
import urllib.request
from pathlib import Path

HERMES_HOME = Path(os.environ.get("HERMES_HOME", "/opt/nefertiti/hermes"))
HERMES_BASE = os.environ.get("HERMES_BASE_URL", "http://127.0.0.1:8642").rstrip("/")
EXPECTED_PROFILES = {
    "mustapha": ("Mustapha", "Development Agent", "development"),
    "jacques": ("Jacques", "Security Agent", "security"),
    "nefertiti": ("Nefertiti", "Queen Agent", "coordination"),
    "andor": ("Andor", "Self Development / System Integrity Agent", "self-development-integrity"),
    "cleo": ("Cleo", "Assistant Agent", "assistant"),
}


def _discover_hermes_api_key() -> str:
    for env_k in ("HERMES_API_KEY", "API_SERVER_KEY"):
        v = (os.environ.get(env_k) or "").strip()
        if v:
            return v
    for path in (
        HERMES_HOME / ".env",
        Path("/opt/nefertiti/.env"),
        Path(__file__).resolve().parent / ".env",
    ):
        if path.is_file():
            for line in path.read_text(encoding="utf-8", errors="ignore").splitlines():
                s = line.strip()
                if s.startswith(("API_SERVER_KEY=", "HERMES_API_KEY=")):
                    val = s.split("=", 1)[1].strip().strip('"').strip("'")
                    if val:
                        return val
    return ""


def _http_json(method: str, path: str, headers=None, payload=None, timeout: int = 30):
    req_headers = {"Authorization": f"Bearer {_discover_hermes_api_key()}"}
    if headers:
        req_headers.update(headers)
    data = None
    if payload is not None:
        req_headers["Content-Type"] = "application/json"
        data = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(f"{HERMES_BASE}{path}", data=data, headers=req_headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.status, dict(resp.headers.items()), json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as err:
        raw = err.read().decode("utf-8", errors="replace")
        try:
            parsed = json.loads(raw)
        except Exception:
            parsed = {"raw": raw}
        return err.code, dict(err.headers.items()), parsed


class Phase2HermesProfilesTests(unittest.TestCase):
    def test_all_five_profile_directories_and_files_exist(self):
        profiles_root = HERMES_HOME / "profiles"
        self.assertTrue(profiles_root.is_dir(), f"Missing profiles dir: {profiles_root}")
        for pname, (agent_name, title, flow) in EXPECTED_PROFILES.items():
            with self.subTest(profile=pname):
                pdir = profiles_root / pname
                self.assertTrue(pdir.is_dir(), f"Missing profile dir: {pdir}")
                cfg_path = pdir / "config.yaml"
                soul_path = pdir / "SOUL.md"
                meta_path = pdir / "profile.yaml"
                self.assertTrue(cfg_path.is_file(), f"Missing {cfg_path}")
                self.assertTrue(soul_path.is_file(), f"Missing {soul_path}")
                self.assertTrue(meta_path.is_file(), f"Missing {meta_path}")
                cfg_text = cfg_path.read_text(encoding="utf-8")
                self.assertIn("api_server: []", cfg_text)
                self.assertIn(f"specialist_id: {pname}", cfg_text)
                self.assertIn(f"agent_name: {agent_name}", cfg_text)
                self.assertIn(f"flow: {flow}", cfg_text)
                self.assertIn("tools_assigned: false", cfg_text)
                soul_text = soul_path.read_text(encoding="utf-8")
                self.assertIn(agent_name, soul_text)
                self.assertIn(title, soul_text)

    def test_live_profiles_and_capabilities_endpoints(self):
        status, _, caps = _http_json("GET", "/v1/capabilities")
        self.assertEqual(status, 200)
        self.assertTrue(caps["features"].get("profiles_api"))
        self.assertEqual(caps["features"].get("profile_header"), "X-Hermes-Profile")
        self.assertIn("profiles", caps["endpoints"])

        status, _, body = _http_json("GET", "/v1/profiles")
        self.assertEqual(status, 200)
        by_name = {p["name"]: p for p in body.get("data", [])}
        self.assertIn("default", by_name)
        self.assertTrue(by_name["default"]["is_default"])
        for pname, (agent_name, title, flow) in EXPECTED_PROFILES.items():
            with self.subTest(profile=pname):
                self.assertIn(pname, by_name)
                p = by_name[pname]
                self.assertFalse(p["is_default"])
                self.assertEqual(p["enabled_toolsets"], [])
                self.assertFalse(p["tools_configured"])
                self.assertTrue(p["has_soul_md"])
                hp = p.get("hive_profile") or {}
                self.assertEqual(hp.get("specialist_id"), pname)
                self.assertEqual(hp.get("agent_name"), agent_name)
                self.assertEqual(hp.get("specialist_title"), title)
                self.assertEqual(hp.get("flow"), flow)

    def test_profile_scoped_toolsets_and_error_validation(self):
        # Default profile keeps its gateway toolsets
        st_def, _, def_ts = _http_json("GET", "/v1/toolsets")
        self.assertEqual(st_def, 200)
        self.assertEqual(def_ts.get("profile"), "default")
        self.assertGreater(len(def_ts.get("enabled_toolsets") or []), 0)

        # Named profile via path prefix returns its empty (unassigned) toolsets
        st_m, _, m_ts = _http_json("GET", "/p/mustapha/v1/toolsets")
        self.assertEqual(st_m, 200)
        self.assertEqual(m_ts.get("profile"), "mustapha")
        self.assertEqual(m_ts.get("enabled_toolsets"), [])

        # Named profile via X-Hermes-Profile header returns its empty toolsets
        st_j, _, j_ts = _http_json("GET", "/v1/toolsets", headers={"X-Hermes-Profile": "jacques"})
        self.assertEqual(st_j, 200)
        self.assertEqual(j_ts.get("profile"), "jacques")
        self.assertEqual(j_ts.get("enabled_toolsets"), [])

        # Unknown profile returns 404
        st_404, _, err_404 = _http_json("GET", "/p/does-not-exist/v1/toolsets")
        self.assertEqual(st_404, 404)
        self.assertEqual(err_404.get("error", {}).get("code"), "profile_not_found")

        # Malformed/traversal profile returns 400
        st_400, _, err_400 = _http_json("GET", "/v1/toolsets", headers={"X-Hermes-Profile": "../etc"})
        self.assertEqual(st_400, 400)
        self.assertEqual(err_400.get("error", {}).get("code"), "invalid_profile")

    def test_automatic_profile_toolset_resolver_logic(self):
        hermes_repo = Path("/home/mtagab/.hermes/hermes-agent")
        if not hermes_repo.is_dir():
            self.skipTest("hermes-agent source directory not present")
        # Run inside Hermes's venv so all dependencies (yaml, tools_config, etc.) match runtime
        hermes_py = hermes_repo / "venv" / "bin" / "python3"
        import subprocess

        code = """
import sys
sys.path.insert(0, "/home/mtagab/.hermes/hermes-agent")
from gateway.platforms.api_server import APIServerAdapter

# Empty explicit list -> zero tools (unassigned)
assert APIServerAdapter._resolve_profile_enabled_toolsets({"platform_toolsets": {"api_server": []}}) == []
# Unspecified -> None (inherit default)
assert APIServerAdapter._resolve_profile_enabled_toolsets({}) is None
# Assigned dev toolsets -> automatically resolved and scoped
dev_ts = APIServerAdapter._resolve_profile_enabled_toolsets({"platform_toolsets": {"api_server": ["terminal", "file", "code_execution"]}})
assert dev_ts == ["code_execution", "file", "terminal"], f"unexpected: {dev_ts}"
# Assigned research toolsets -> automatically resolved and scoped (no terminal/code_execution)
res_ts = APIServerAdapter._resolve_profile_enabled_toolsets({"platform_toolsets": {"api_server": ["web", "browser"]}})
assert res_ts == ["browser", "web"], f"unexpected: {res_ts}"
print("TOOLSET_RESOLVER_OK")
"""
        proc = subprocess.run([str(hermes_py), "-c", code], capture_output=True, text=True, timeout=20)
        self.assertEqual(proc.returncode, 0, f"Resolver check failed:\n{proc.stdout}\n{proc.stderr}")
        self.assertIn("TOOLSET_RESOLVER_OK", proc.stdout)

    def test_live_chat_completions_uses_distinct_profile_identity_and_headers(self):
        for pname, expected_name in (("mustapha", "mustapha"), ("cleo", "cleo")):
            with self.subTest(profile=pname):
                st, hdrs, data = _http_json(
                    "POST",
                    "/v1/chat/completions",
                    headers={"X-Hermes-Profile": pname},
                    payload={
                        "model": "hermes-agent",
                        "messages": [
                            {
                                "role": "user",
                                "content": "State only your Hive agent name and specialist role in one short sentence.",
                            }
                        ],
                        "max_tokens": 80,
                        "temperature": 0.0,
                    },
                    timeout=60,
                )
                self.assertEqual(st, 200, f"Chat completion failed for {pname}: {data}")
                hdrs_lower = {k.lower(): v for k, v in hdrs.items()}
                self.assertEqual(hdrs_lower.get("x-hermes-profile"), pname)
                self.assertEqual(hdrs_lower.get("x-hermes-profile-toolsets"), "")
                content = (data["choices"][0]["message"].get("content") or "").lower()
                self.assertIn(expected_name, content, f"Expected '{expected_name}' in reply: {content!r}")


if __name__ == "__main__":
    unittest.main()
