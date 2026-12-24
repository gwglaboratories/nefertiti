#!/usr/bin/env python3
"""
Phase 4 end-to-end verification tests:
1. Live Hive Integrity Monitor (Andor) Routa<->Hermes parity audit via :3211/api/v1/hive/parity.
2. Inline `specialist:<slug>` capability inference and detection in verify_system_capabilities.
3. Live mTLS autonomous expansion via Coder Crew (/dev/expand -> Hive Integrity /expansion/validate ->
   Hermes /v1/profiles discovery -> parity audit passed -> clean teardown).
"""
import asyncio
import json
import os
import shutil
import ssl
import subprocess
import sys
import unittest
import urllib.request
from pathlib import Path
from unittest.mock import AsyncMock, patch

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT))

import t3_gateway  # noqa: E402


def _discover_hermes_key() -> str:
    for p in (Path("/opt/nefertiti/hermes/.env"), Path("/opt/nefertiti/.env"), ROOT / ".env"):
        if p.is_file():
            for line in p.read_text(encoding="utf-8", errors="ignore").splitlines():
                s = line.strip()
                if s.startswith(("API_SERVER_KEY=", "HERMES_API_KEY=")):
                    val = s.split("=", 1)[1].strip().strip('"').strip("'")
                    if val:
                        return val
    return ""


class Phase4AutonomousExpansionTests(unittest.IsolatedAsyncioTestCase):
    def test_inline_specialist_capability_inference(self):
        inferred = t3_gateway.infer_required_capabilities_from_prompt(
            "Please route this quarterly invoice check via specialist:billing-analyst"
        )
        caps = [item["capability"] for item in inferred]
        self.assertIn("specialist:billing-analyst", caps)

    async def test_verify_system_capabilities_recognizes_existing_and_flags_missing_specialist(self):
        fake_hermes = {
            "reachable": True,
            "skills": [],
            "skills_count": 0,
            "toolsets": [],
            "enabled_toolsets": [],
            "tools": [],
            "profiles": [
                {"name": "default", "is_default": True},
                {"name": "mustapha", "is_default": False},
                {"name": "jacques", "is_default": False},
                {"name": "nefertiti", "is_default": False},
                {"name": "andor", "is_default": False},
                {"name": "cleo", "is_default": False},
            ],
            "features": {},
        }
        with patch.object(t3_gateway, "discover_hermes_capabilities", AsyncMock(return_value=fake_hermes)), \
             patch.object(t3_gateway, "discover_a2a_agents", AsyncMock(return_value=[])):
            ok_caps = await t3_gateway.verify_system_capabilities(
                framework="hermes",
                prompt="Assign via specialist:mustapha",
                ephemeral=True,
            )
            self.assertNotIn("specialist:mustapha", ok_caps["missing_capabilities"])

            miss_caps = await t3_gateway.verify_system_capabilities(
                framework="hermes",
                prompt="Assign via specialist:quantum-auditor",
                ephemeral=True,
            )
            self.assertIn("specialist:quantum-auditor", miss_caps["missing_capabilities"])
            self.assertFalse(miss_caps["ready"])

    def test_live_hive_parity_audit_passes_for_all_five_canonical_agents(self):
        base = f"http://127.0.0.1:{os.environ.get('ROUTA_T3_PORT', '3211')}"
        try:
            with urllib.request.urlopen(f"{base}/api/v1/hive/parity", timeout=8) as resp:
                self.assertEqual(resp.status, 200)
                data = json.loads(resp.read().decode("utf-8"))
        except Exception as exc:
            self.skipTest(f"Live T3 parity endpoint not reachable: {exc}")

        self.assertTrue(data.get("passed"), f"Parity audit failed: {data}")
        self.assertEqual(data.get("source"), "hive_integrity_monitor")
        self.assertGreaterEqual(data.get("paired_count", 0), 5)
        self.assertEqual(data.get("missing_hermes_profiles"), [])
        self.assertEqual(data.get("orphaned_hermes_profiles"), [])
        self.assertEqual(data.get("policy_violations"), [])
        for agent in ("mustapha", "jacques", "nefertiti", "andor", "cleo"):
            self.assertIn(agent, data.get("hive_specialists") or [])
            self.assertIn(agent, data.get("hermes_profiles") or [])

    async def test_live_end_to_end_autonomous_expansion_gate_and_cleanup(self):
        certs_dir = Path(t3_gateway.AGENTS_CERTS_DIR)
        if not (certs_dir / "ca.crt").is_file():
            self.skipTest("mTLS certs not present")

        slug = "phase4-smoke-agent"
        spec_file = ROOT / "resources" / "specialists" / "hive" / f"{slug}.yaml"
        prof_dir = Path("/opt/nefertiti/hermes/profiles") / slug
        sudo_wrapper = ROOT.parent / "tmp" / "sudo"

        def _cleanup():
            for target in (spec_file, prof_dir):
                if target.exists():
                    try:
                        if target.is_dir():
                            shutil.rmtree(target)
                        else:
                            target.unlink()
                    except PermissionError:
                        if sudo_wrapper.is_file():
                            subprocess.run([str(sudo_wrapper), "rm", "-rf", str(target)], check=False)

        _cleanup()
        try:
            async with t3_gateway._agents_mtls_client(timeout=15.0) as client:
                resp = await client.post(
                    f"{t3_gateway.A2A_AGENT_ENDPOINTS['coder_crew']}/dev/expand",
                    json={
                        "slug": f"specialist:{slug}",
                        "name": "Phase4 Smoke",
                        "specialist_title": "Smoke Test Specialist",
                        "role": "DEVELOPER",
                        "description": "Temporary Phase 4 autonomous expansion verification specialist.",
                    },
                )
            self.assertEqual(resp.status_code, 200, f"Expansion failed: {resp.text}")
            exp_data = resp.json()
            self.assertTrue(exp_data.get("approved"), f"Expansion not approved: {exp_data}")
            self.assertFalse(exp_data.get("rolled_back", False))
            self.assertTrue(spec_file.is_file())
            self.assertTrue((prof_dir / "config.yaml").is_file())
            self.assertTrue((prof_dir / "SOUL.md").is_file())

            # Verify Hermes live /v1/profiles immediately sees the newly created profile
            hreq = urllib.request.Request(
                "http://127.0.0.1:8642/v1/profiles",
                headers={"Authorization": f"Bearer {_discover_hermes_key()}"},
            )
            with urllib.request.urlopen(hreq, timeout=5) as hr:
                hdata = json.loads(hr.read().decode("utf-8"))
            prof_names = [p["name"] for p in hdata.get("data", [])]
            self.assertIn(slug, prof_names)

            # Verify Hive Integrity Monitor parity passes with the newly expanded 6th pair
            with urllib.request.urlopen("http://127.0.0.1:3211/api/v1/hive/parity", timeout=8) as pr:
                pdata = json.loads(pr.read().decode("utf-8"))
            self.assertTrue(pdata.get("passed"), f"Parity failed after expansion: {pdata}")
            self.assertIn(slug, pdata.get("hive_specialists") or [])
            self.assertIn(slug, pdata.get("hermes_profiles") or [])
        finally:
            _cleanup()


if __name__ == "__main__":
    unittest.main()
