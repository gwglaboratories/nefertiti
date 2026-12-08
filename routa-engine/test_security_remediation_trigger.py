import unittest
from unittest.mock import AsyncMock, patch

import t3_gateway


class TestSecurityTriggerFailureCallback(unittest.IsolatedAsyncioTestCase):
    async def test_failed_security_trigger_delivers_failed_callback(self):
        callback_calls = []

        async def fake_deliver_sec_cb(**kwargs):
            callback_calls.append(kwargs)
            return True

        fake_caps = {
            "ready": True,
            "framework_reachable": True,
            "vaultwarden_mcp": True,
            "guardrails_reachable": True,
            "hermes": {"healthy": True, "skills": [], "enabled_toolsets": ["terminal"], "skills_count": 0},
            "a2a_healthy_count": 6,
            "a2a_total_count": 6,
            "missing_capabilities": [],
            "inferred_capabilities": [],
            "task_matches": {},
        }

        req = t3_gateway.T3ExecutionRequest(
            prompt="SECURITY REMEDIATION TRIGGER (Finding ID: vuln-99): Fix exposed key permissions.",
            user_name="jacque-security-agent",
            framework="hermes",
            mode="live",
            trigger_source="security_trigger",
            finding_id="vuln-99",
            security_callback_url="https://localhost:8185/security/remediation_result",
            max_retries=1,
        )

        with patch.object(t3_gateway, "check_hive_pause_state", new=AsyncMock(return_value={"hive_paused": False})), \
             patch.object(t3_gateway, "hive_monitor_post", new=AsyncMock(return_value=True)), \
             patch.object(t3_gateway, "resolve_user_workspace_id", new=AsyncMock(return_value="ws-sec")), \
             patch.object(t3_gateway, "record_task_in_db", new=AsyncMock(return_value=([], {}))), \
             patch.object(t3_gateway, "verify_system_capabilities", new=AsyncMock(return_value=fake_caps)), \
             patch.object(t3_gateway, "update_kanban_step_status", new=AsyncMock(return_value=None)), \
             patch.object(t3_gateway, "update_task_in_db", new=AsyncMock(return_value=None)), \
             patch.object(t3_gateway, "call_hermes_framework", new=AsyncMock(return_value="Proposed fix output")), \
             patch.object(t3_gateway, "evaluate_guardrails", new=AsyncMock(return_value={"status": "BLOCKED", "refusal_reason": "Unsafe shell command"})), \
             patch.object(t3_gateway, "deliver_security_trigger_result", side_effect=fake_deliver_sec_cb):
            resp = await t3_gateway.execute_t3_task(req)

        self.assertEqual(resp.status, "FAILED")
        self.assertTrue(resp.security_callback_delivered)
        self.assertEqual(len(callback_calls), 1)
        self.assertEqual(callback_calls[0]["finding_id"], "vuln-99")
        self.assertEqual(callback_calls[0]["status"], "FAILED")
        self.assertEqual(callback_calls[0]["callback_url"], "https://localhost:8185/security/remediation_result")

    async def test_security_proxy_uses_extended_timeout_for_auto_remediate_and_unwraps_errors(self):
        observed_timeouts = []

        class FakeResp:
            def __init__(self, status_code, payload):
                self.status_code = status_code
                self._payload = payload
                self.text = str(payload)

            def json(self):
                return self._payload

        class FakeClient:
            def __init__(self, resp):
                self._resp = resp

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def post(self, url, json=None):
                return self._resp

        def fake_mtls_client(timeout=10.0):
            observed_timeouts.append(timeout)
            return FakeClient(FakeResp(200, {"status": "scanned", "delegated": []}))

        with patch.object(t3_gateway, "_agents_mtls_client", side_effect=fake_mtls_client):
            await t3_gateway.trigger_security_scan({"auto_remediate": False})
            await t3_gateway.trigger_security_scan({"auto_remediate": True})
            await t3_gateway.trigger_security_remediation({"finding_id": "f1"})

        self.assertEqual(observed_timeouts[0], t3_gateway.SECURITY_PROXY_SCAN_TIMEOUT_SEC)
        self.assertEqual(observed_timeouts[1], t3_gateway.SECURITY_PROXY_REMEDIATE_TIMEOUT_SEC)
        self.assertEqual(observed_timeouts[2], t3_gateway.SECURITY_PROXY_REMEDIATE_TIMEOUT_SEC)
        self.assertGreaterEqual(t3_gateway.SECURITY_PROXY_REMEDIATE_TIMEOUT_SEC, 620.0)

        # Verify clean JSON error unwrapping on 503
        def fake_err_client(timeout=10.0):
            return FakeClient(FakeResp(503, {"status": "delegation_failed", "error": "vault pre-check failed"}))

        with patch.object(t3_gateway, "_agents_mtls_client", side_effect=fake_err_client):
            with self.assertRaises(t3_gateway.HTTPException) as ctx:
                await t3_gateway.trigger_security_remediation({"finding_id": "f1"})
        self.assertEqual(ctx.exception.status_code, 503)
        self.assertEqual(ctx.exception.detail, "vault pre-check failed")


if __name__ == "__main__":
    unittest.main()
