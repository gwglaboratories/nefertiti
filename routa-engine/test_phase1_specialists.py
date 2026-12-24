import json
import os
import subprocess
import unittest
import urllib.request
from pathlib import Path

try:
    import yaml  # type: ignore
except ImportError:
    yaml = None

ROOT = Path(__file__).resolve().parent
SPEC_DIR = ROOT / "resources" / "specialists"

EXPECTED_HIVE_SPECIALISTS = {
    "mustapha": ("Mustapha", "Development Agent", "DEVELOPER", "mustapha"),
    "jacques": ("Jacques", "Security Agent", "GATE", "jacques"),
    "nefertiti": ("Nefertiti", "Queen Agent", "ROUTA", "nefertiti"),
    "andor": ("Andor", "Self Development / System Integrity Agent", "DEVELOPER", "andor"),
    "cleo": ("Cleo", "Assistant Agent", "CRAFTER", "cleo"),
}


def _parse_simple_yaml(text: str) -> dict:
    """Minimal stdlib YAML parser for flat/nested specialist YAML files when PyYAML is absent."""
    result: dict = {}
    lines = text.splitlines()
    i = 0
    while i < len(lines):
        raw = lines[i]
        stripped = raw.strip()
        if not stripped or stripped.startswith("#"):
            i += 1
            continue
        if ":" not in raw or raw.startswith(" "):
            i += 1
            continue
        key, val = raw.split(":", 1)
        key = key.strip()
        val = val.strip()
        if val == "|":
            block_lines = []
            i += 1
            while i < len(lines):
                bl = lines[i]
                if bl == "" or bl.startswith("  "):
                    block_lines.append(bl[2:] if bl.startswith("  ") else "")
                    i += 1
                else:
                    break
            result[key] = "\n".join(block_lines).strip() + "\n"
            continue
        if val == "":
            nested: dict = {}
            i += 1
            while i < len(lines):
                nl = lines[i]
                if not nl.strip():
                    i += 1
                    continue
                if nl.startswith("  ") and ":" in nl:
                    nk, nv = nl.strip().split(":", 1)
                    nv_s = nv.strip().strip('"').strip("'")
                    if nv_s.lower() == "true":
                        nested[nk.strip()] = True
                    elif nv_s.lower() == "false":
                        nested[nk.strip()] = False
                    elif nv_s.isdigit():
                        nested[nk.strip()] = int(nv_s)
                    else:
                        nested[nk.strip()] = nv_s
                    i += 1
                else:
                    break
            result[key] = nested
            continue
        result[key] = val.strip('"').strip("'")
        i += 1
    return result


def _load_yaml(rel_path: str) -> dict:
    path = SPEC_DIR / rel_path
    if not path.is_file():
        raise AssertionError(f"Missing specialist YAML: {path}")
    text = path.read_text(encoding="utf-8")
    data = yaml.safe_load(text) if yaml is not None else _parse_simple_yaml(text)
    if not isinstance(data, dict):
        raise AssertionError(f"Invalid YAML mapping in {path}")
    return data


class Phase1SpecialistsTests(unittest.TestCase):
    def test_routa_coordinator_prompt_has_atomic_sizing_and_approval_rules(self):
        doc = _load_yaml("core/routa.yaml")
        self.assertEqual(doc["id"], "routa")
        self.assertEqual(doc["role"], "ROUTA")
        prompt = doc["system_prompt"].lower()
        self.assertIn("never collapse work into 3 generic phase cards", prompt)
        self.assertIn("atomic kanban card", prompt)
        self.assertIn("acceptance criteria", prompt)
        self.assertIn("verification command", prompt)
        self.assertIn("natural language feedback and approval", prompt)
        self.assertIn("session mode", prompt)

    def test_backlog_refiner_has_split_and_rejection_rules(self):
        doc = _load_yaml("workflows/kanban/backlog-refiner.yaml")
        self.assertEqual(doc["id"], "backlog-refiner")
        prompt = doc["system_prompt"].lower()
        self.assertIn("unrelated modules", prompt)
        self.assertTrue("3–5 acceptance criteria" in prompt or "3-5 acceptance criteria" in prompt)
        self.assertIn("split it into separate", prompt)
        self.assertIn("todo", prompt)

    def test_all_five_hive_specialist_yamls_match_contract(self):
        for spec_id, (agent_name, specialist_title, role, hermes_profile) in EXPECTED_HIVE_SPECIALISTS.items():
            with self.subTest(specialist=spec_id):
                doc = _load_yaml(f"hive/{spec_id}.yaml")
                self.assertEqual(doc["id"], spec_id)
                self.assertEqual(doc["name"], agent_name)
                self.assertEqual(doc["role"], role)
                self.assertIn(specialist_title.lower(), doc["description"].lower())
                self.assertTrue(doc["system_prompt"].strip())
                self.assertTrue(doc["role_reminder"].strip())
                meta = doc.get("metadata") or {}
                self.assertEqual(meta.get("agent_name"), agent_name)
                self.assertEqual(meta.get("specialist_title"), specialist_title)
                self.assertEqual(meta.get("hermes_profile"), hermes_profile)
                self.assertIs(meta.get("tools_assigned"), False)

    def test_routa_cli_loads_all_seven_specialists(self):
        routa_bin = os.path.expanduser("~/.local/bin/routa")
        if not os.path.isfile(routa_bin):
            self.skipTest("routa CLI binary not installed")
        env = dict(os.environ)
        env["ROUTA_SPECIALISTS_RESOURCE_DIR"] = str(SPEC_DIR)
        proc = subprocess.run(
            [routa_bin, "workflow", "specialists"],
            cwd=str(ROOT),
            env=env,
            capture_output=True,
            text=True,
            timeout=15,
        )
        self.assertEqual(proc.returncode, 0, f"routa CLI failed: {proc.stderr}")
        out = proc.stdout + proc.stderr
        self.assertIn("Loaded 7 specialist(s)", out)
        for expected_id in ["routa", "backlog-refiner", *EXPECTED_HIVE_SPECIALISTS.keys()]:
            self.assertIn(expected_id, out)

    def test_live_routa_server_exposes_all_custom_specialists(self):
        url = os.environ.get("ROUTA_API_URL", "http://127.0.0.1:3210").rstrip("/") + "/api/specialists"
        try:
            with urllib.request.urlopen(url, timeout=5) as resp:
                self.assertEqual(resp.status, 200)
                payload = json.loads(resp.read().decode("utf-8"))
        except Exception as exc:
            self.skipTest(f"Live Routa server not reachable at {url}: {exc}")

        by_id = {s["id"]: s for s in payload.get("specialists", [])}
        for expected_id in ["routa", "backlog-refiner", *EXPECTED_HIVE_SPECIALISTS.keys()]:
            self.assertIn(
                expected_id,
                by_id,
                f"Live Routa API missing specialist '{expected_id}'; got {sorted(by_id.keys())}",
            )
            self.assertIs(by_id[expected_id].get("enabled"), True)
            self.assertTrue(by_id[expected_id].get("systemPrompt", "").strip())


if __name__ == "__main__":
    unittest.main()
