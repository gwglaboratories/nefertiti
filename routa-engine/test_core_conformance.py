#!/usr/bin/env python3
"""
End-to-end unit & integration validation tests for core.png conformance in routa-engine/t3_gateway.py.
Tests:
1. Dynamic goal step decomposition (Live obfuscation vs Debug visibility, PDF/Email/Security domains).
2. Missing capability detection (required_capabilities) & Dynamic Dev Agent Creation Loop (/dev/create -> re-verify -> execute).
3. Dev Agent failure fail-closed handling (reports to Hive Monitor, returns FAILED instead of proceeding).
4. Trigger Source routing ('tier3_request' vs 'security_trigger' -> callback return to Security Agent).
5. Fail-closed Pause Gate (503 HIVE_PAUSED).
"""

import asyncio
import os
import sys
import tempfile
import unittest
from contextlib import ExitStack
from unittest.mock import AsyncMock, patch

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import t3_gateway  # noqa: E402


class CorePngConformanceTests(unittest.IsolatedAsyncioTestCase):
    def test_step_decomposition_covers_pdf_email_and_live_vs_debug(self):
        prompt = "generate pdf presentation on quantum security and email it to my client"
        live_steps = t3_gateway.decompose_goal_into_execution_steps(prompt, is_live=True)
        debug_steps = t3_gateway.decompose_goal_into_execution_steps(prompt, is_live=False)

        stages = [s["stage"] for s in live_steps]
        self.assertIn("Documents & Deliverables", stages)
        self.assertIn("Communications & Delivery", stages)
        # Live mode must obfuscate raw prompt text
        for s in live_steps:
            self.assertNotIn("quantum security", s["title"].lower())
            self.assertNotIn("quantum security", s["objective"].lower())
        # Debug mode must preserve full visibility
        self.assertTrue(any("quantum security" in s["objective"].lower() for s in debug_steps))

    async def test_missing_capability_triggers_dev_creation_loop_and_succeeds(self):
        """core.png: Check Capabilities (No) -> Delegate Creation to Dev Agent -> Return New Tools -> Delegate Tasks."""
        with tempfile.TemporaryDirectory() as tmpdir:
            os.environ["HERMES_GENERATED_SKILLS_DIR"] = tmpdir
            call_count = {"verify": 0}

            async def fake_verify(framework, project_name=None, prompt=None, force_refresh=False, required_capabilities=None, ephemeral=False):
                call_count["verify"] += 1
                if call_count["verify"] == 1:
                    return {
                        "framework_reachable": True,
                        "vaultwarden_mcp": True,
                        "guardrails_reachable": True,
                        "hermes": {"reachable": True, "skills": [], "skills_count": 0, "enabled_toolsets": ["web"], "tools": []},
                        "a2a_agents": [],
                        "a2a_healthy_count": 6,
                        "a2a_total_count": 6,
                        "task_matches": {"matched_skills": [], "matched_toolsets": [], "matched_agents": []},
                        "missing_capabilities": ["skill:pdf-exporter"],
                        "ready": False,
                    }
                return {
                    "framework_reachable": True,
                    "vaultwarden_mcp": True,
                    "guardrails_reachable": True,
                    "hermes": {"reachable": True, "skills": [{"name": "pdf-exporter"}], "skills_count": 1, "enabled_toolsets": ["web"], "tools": []},
                    "a2a_agents": [],
                    "a2a_healthy_count": 6,
                    "a2a_total_count": 6,
                    "task_matches": {"matched_skills": ["pdf-exporter"], "matched_toolsets": [], "matched_agents": []},
                    "missing_capabilities": [],
                    "ready": True,
                }

            dev_create_mock = AsyncMock(return_value={
                "ok": True,
                "status": "created",
                "registered": True,
                "created_skills": [{"name": "pdf-exporter", "verified": True}],
                "recovered_agents": [],
            })

            with (
                patch.object(t3_gateway, "check_hive_pause_state", AsyncMock(return_value={"hive_paused": False})),
                patch.object(t3_gateway, "hive_monitor_post", AsyncMock()),
                patch.object(t3_gateway, "resolve_user_workspace_id", AsyncMock(return_value="ws-test-pdf")),
                patch.object(t3_gateway, "record_task_in_db", AsyncMock(return_value=([], {"main": "c0", "s1": "c1", "s2": "c2", "s3": "c3"}))),
                patch.object(t3_gateway, "update_task_in_db", AsyncMock()),
                patch.object(t3_gateway, "update_kanban_step_status", AsyncMock()),
                patch.object(t3_gateway, "resolve_routa_board_id", AsyncMock(return_value="b1")),
                patch.object(t3_gateway, "routa_create_card", AsyncMock(return_value="c-dev")),
                patch.object(t3_gateway, "verify_system_capabilities", side_effect=fake_verify),
                patch.object(t3_gateway, "delegate_creation_to_dev_agent", dev_create_mock),
                patch.object(t3_gateway, "call_hermes_framework", AsyncMock(return_value="Exported PDF successfully.")),
                patch.object(t3_gateway, "evaluate_guardrails", AsyncMock(return_value={"status": "PASSED", "filtered_content": "Exported PDF successfully."})),
                patch.object(t3_gateway, "classify_tier3_summary", AsyncMock(return_value=None)),
            ):
                req = t3_gateway.T3ExecutionRequest(
                    prompt="Generate PDF report",
                    required_capabilities=["skill:pdf-exporter"],
                    workspace_path="/tmp/user-ws",
                )
                resp = await t3_gateway.execute_t3_task(req)

            self.assertEqual(resp.status, "COMPLETED")
            self.assertTrue(resp.dev_loop_invoked)
            self.assertTrue(resp.capabilities_verified)
            self.assertEqual(call_count["verify"], 2)
            dev_create_mock.assert_awaited_once()

    async def test_dev_creation_failure_does_not_bypass_to_hermes(self):
        """If missing capabilities cannot be built/repaired by Dev Agent, Routa must FAIL and alert Hive Monitor."""
        hive_post_mock = AsyncMock()
        hermes_mock = AsyncMock(return_value="should not run")

        with (
            patch.object(t3_gateway, "check_hive_pause_state", AsyncMock(return_value={"hive_paused": False})),
            patch.object(t3_gateway, "hive_monitor_post", hive_post_mock),
            patch.object(t3_gateway, "resolve_user_workspace_id", AsyncMock(return_value="ws-test-fail")),
            patch.object(t3_gateway, "record_task_in_db", AsyncMock(return_value=([], {"main": "c0", "s1": "c1", "s2": "c2", "s3": "c3"}))),
            patch.object(t3_gateway, "update_task_in_db", AsyncMock()),
            patch.object(t3_gateway, "update_kanban_step_status", AsyncMock()),
            patch.object(t3_gateway, "resolve_routa_board_id", AsyncMock(return_value="b1")),
            patch.object(t3_gateway, "routa_create_card", AsyncMock(return_value="c-dev")),
            patch.object(t3_gateway, "verify_system_capabilities", AsyncMock(return_value={
                "framework_reachable": True,
                "vaultwarden_mcp": True,
                "guardrails_reachable": True,
                "hermes": {"reachable": True, "skills": [], "skills_count": 0, "enabled_toolsets": []},
                "a2a_agents": [],
                "a2a_healthy_count": 5,
                "a2a_total_count": 6,
                "task_matches": {},
                "missing_capabilities": ["skill:missing-widget"],
                "ready": False,
            })),
            patch.object(t3_gateway, "delegate_creation_to_dev_agent", AsyncMock(return_value={"ok": False, "error": "build failed"})),
            patch.object(t3_gateway, "call_hermes_framework", hermes_mock),
        ):
            req = t3_gateway.T3ExecutionRequest(
                prompt="Run missing widget",
                required_capabilities=["skill:missing-widget"],
            )
            resp = await t3_gateway.execute_t3_task(req)

        self.assertEqual(resp.status, "FAILED")
        self.assertTrue(resp.dev_loop_invoked)
        self.assertFalse(resp.capabilities_verified)
        hermes_mock.assert_not_awaited()
        error_posts = [c for c in hive_post_mock.await_args_list if c.args and c.args[0] == "/processes/error"]
        self.assertEqual(len(error_posts), 1)

    async def test_security_trigger_routes_result_to_security_agent(self):
        """core.png: Trigger Source? (Security Trigger) -> Return Result to Network Security Agent."""
        sec_cb_mock = AsyncMock(return_value=True)
        hive_post_mock = AsyncMock()

        with (
            patch.object(t3_gateway, "check_hive_pause_state", AsyncMock(return_value={"hive_paused": False})),
            patch.object(t3_gateway, "hive_monitor_post", hive_post_mock),
            patch.object(t3_gateway, "resolve_user_workspace_id", AsyncMock(return_value="ws-test-fail")),
            patch.object(t3_gateway, "record_task_in_db", AsyncMock(return_value=([], {"main": "c0", "s1": "c1", "s2": "c2", "s3": "c3"}))),
            patch.object(t3_gateway, "update_task_in_db", AsyncMock()),
            patch.object(t3_gateway, "update_kanban_step_status", AsyncMock()),
            patch.object(t3_gateway, "verify_system_capabilities", AsyncMock(return_value={
                "framework_reachable": True,
                "vaultwarden_mcp": True,
                "guardrails_reachable": True,
                "hermes": {"reachable": True, "skills": [], "skills_count": 0, "enabled_toolsets": []},
                "a2a_agents": [],
                "a2a_healthy_count": 6,
                "a2a_total_count": 6,
                "task_matches": {},
                "missing_capabilities": [],
                "ready": True,
            })),
            patch.object(t3_gateway, "call_hermes_framework", AsyncMock(return_value="Permissions hardened to 0600.")),
            patch.object(t3_gateway, "evaluate_guardrails", AsyncMock(return_value={"status": "PASSED", "filtered_content": "Permissions hardened to 0600."})),
            patch.object(t3_gateway, "classify_tier3_summary", AsyncMock(return_value=None)),
            patch.object(t3_gateway, "deliver_security_trigger_result", sec_cb_mock),
        ):
            req = t3_gateway.T3ExecutionRequest(
                prompt="Remediate world-readable private key",
                trigger_source="security_trigger",
                finding_id="perm-world-readable-test.key",
                security_callback_url="https://localhost:8185/security/remediation_result",
            )
            resp = await t3_gateway.execute_t3_task(req)

        self.assertEqual(resp.status, "COMPLETED")
        self.assertEqual(resp.trigger_source, "security_trigger")
        self.assertTrue(resp.security_callback_delivered)
        sec_cb_mock.assert_awaited_once()
        reg_posts = [c for c in hive_post_mock.await_args_list if c.args and c.args[0] == "/processes/register"]
        self.assertEqual(reg_posts[0].args[1]["trigger_source"], "security_trigger")

    async def test_pause_gate_rejects_with_503(self):
        """core.png: Pause Hive Activity Immediately blocks new T3 executions."""
        with patch.object(t3_gateway, "check_hive_pause_state", AsyncMock(return_value={
            "hive_paused": True,
            "pause_state": {"paused": True, "reason": "Queen security takeover active"},
        })):
            req = t3_gateway.T3ExecutionRequest(prompt="Execute task while paused")
            with self.assertRaises(t3_gateway.HTTPException) as ctx:
                await t3_gateway.execute_t3_task(req)
            self.assertEqual(ctx.exception.status_code, 503)
            self.assertIn("HIVE_PAUSED", ctx.exception.detail)

    async def test_hermes_session_and_per_task_workspace_isolation(self):
        """Concurrent users get distinct X-Hermes-Session-Id headers and isolated per-task workspace subdirs."""
        captured = []

        class FakeResp:
            status_code = 200
            text = ""

            def json(self):
                return {"choices": [{"message": {"content": "isolated-ok"}}]}

        class FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def post(self, url, json=None, headers=None):
                captured.append({"headers": dict(headers or {}), "system": json["messages"][0]["content"]})
                return FakeResp()

        with tempfile.TemporaryDirectory() as tmpdir:
            with patch.object(t3_gateway.httpx, "AsyncClient", FakeClient):
                results = await asyncio.gather(
                    t3_gateway.call_hermes_framework("task A", "alice", [], workspace_path=tmpdir, task_id="aaaa1111-0000"),
                    t3_gateway.call_hermes_framework("task B", "bob", [], workspace_path=tmpdir, task_id="bbbb2222-0000"),
                    t3_gateway.call_hermes_framework("task C", "carol", [], workspace_path=tmpdir, task_id="cccc3333-0000"),
                )

            self.assertEqual(results, ["isolated-ok", "isolated-ok", "isolated-ok"])
            self.assertEqual(len(captured), 3)
            session_ids = {c["headers"].get("X-Hermes-Session-Id") for c in captured}
            session_keys = {c["headers"].get("X-Hermes-Session-Key") for c in captured}
            self.assertEqual(session_ids, {"aaaa1111-0000", "bbbb2222-0000", "cccc3333-0000"})
            self.assertEqual(session_keys, {"alice:aaaa1111-0000", "bob:bbbb2222-0000", "carol:cccc3333-0000"})
            for tid in ("t3-aaaa1111-000", "t3-bbbb2222-000", "t3-cccc3333-000"):
                self.assertTrue(os.path.isdir(os.path.join(tmpdir, tid)))
                self.assertTrue(any(tid in c["system"] for c in captured))

    async def test_hermes_multi_turn_tool_execution_loop(self):
        """Stage 2: the framework reasons across turns, executes a tool call, then returns the final answer."""
        captured_messages = []

        tool_call_payload = {
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": None,
                    "tool_calls": [{
                        "id": "call_list_1",
                        "type": "function",
                        "function": {
                            "name": "tool_list_preapproved_project_credentials",
                            "arguments": '{"project_name": "alpha"}',
                        },
                    }],
                }
            }]
        }
        final_payload = {"choices": [{"message": {"role": "assistant", "content": "Done listing credentials."}}]}

        class FakeResp:
            def __init__(self, payload):
                self.status_code = 200
                self.text = ""
                self._payload = payload

            def json(self):
                return self._payload

        class FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def post(self, url, json=None, headers=None):
                turn = len(captured_messages)
                captured_messages.append(json["messages"])
                return FakeResp(tool_call_payload if turn == 0 else final_payload)

        with (
            patch.object(t3_gateway.httpx, "AsyncClient", FakeClient),
            patch.object(t3_gateway, "tool_list_preapproved_project_credentials", lambda project: [{"title": "API Key"}]),
        ):
            result = await t3_gateway.call_hermes_framework(
                "List project credentials", "alice", [], project_name="alpha"
            )

        self.assertEqual(result, "Done listing credentials.")
        self.assertEqual(len(captured_messages), 2)
        second_turn_messages = captured_messages[1]
        assistant_msg, tool_msg = second_turn_messages[-2], second_turn_messages[-1]
        self.assertEqual(assistant_msg["role"], "assistant")
        self.assertEqual(assistant_msg["tool_calls"][0]["id"], "call_list_1")
        self.assertEqual(tool_msg["role"], "tool")
        self.assertEqual(tool_msg["tool_call_id"], "call_list_1")
        self.assertEqual(tool_msg["name"], "tool_list_preapproved_project_credentials")
        self.assertIn("API Key", tool_msg["content"])

    async def test_per_user_routa_workspace_auto_provisioning_and_dedupe(self):
        """Users default to dedicated auto-provisioned Routa workspaces instead of sharing 'default'."""
        created_workspaces = []
        store = []

        class FakeResp:
            def __init__(self, status_code, payload):
                self.status_code = status_code
                self._payload = payload
                self.text = str(payload)

            def json(self):
                return self._payload

        class FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def get(self, url, **kwargs):
                return FakeResp(200, {"workspaces": list(store)})

            async def post(self, url, json=None, **kwargs):
                ws = {"id": f"ws-id-{len(store) + 1}", "title": (json or {}).get("title", "")}
                store.append(ws)
                created_workspaces.append(ws)
                return FakeResp(201, {"workspace": ws})

        t3_gateway._user_workspace_cache.clear()
        t3_gateway._workspace_provision_lock = None
        with patch.object(t3_gateway.httpx, "AsyncClient", FakeClient):
            # 3 concurrent calls for alice + 1 for bob + 1 explicit workspace_id
            a1, a2, a3, b1, explicit = await asyncio.gather(
                t3_gateway.resolve_user_workspace_id("default", user_name="alice"),
                t3_gateway.resolve_user_workspace_id("default", user_name="alice"),
                t3_gateway.resolve_user_workspace_id("default", user_name="alice"),
                t3_gateway.resolve_user_workspace_id("default", user_name="bob"),
                t3_gateway.resolve_user_workspace_id("custom-team-ws", user_name="carol"),
            )

        self.assertEqual(a1, a2)
        self.assertEqual(a2, a3)
        self.assertNotEqual(a1, "default")
        self.assertNotEqual(b1, "default")
        self.assertNotEqual(a1, b1)
        self.assertEqual(explicit, "custom-team-ws")
        self.assertEqual(len(created_workspaces), 2)  # Only 1 for alice, 1 for bob

    @staticmethod
    def _base_execute_patches(hive_post=None, step_mock=None, hermes_mock=None):
        if hive_post is None:
            hive_post = AsyncMock()
        if step_mock is None:
            step_mock = AsyncMock()
        if hermes_mock is None:
            hermes_mock = AsyncMock(return_value="unverified secret payload")
        return [
            patch.object(t3_gateway, "check_hive_pause_state", AsyncMock(return_value={"hive_paused": False})),
            patch.object(t3_gateway, "hive_monitor_post", hive_post),
            patch.object(t3_gateway, "resolve_user_workspace_id", AsyncMock(return_value="ws-test-guard")),
            patch.object(t3_gateway, "record_task_in_db", AsyncMock(return_value=([], {"main": "c0", "s1": "c1", "s2": "c2", "s3": "c3"}))),
            patch.object(t3_gateway, "update_task_in_db", AsyncMock()),
            patch.object(t3_gateway, "update_kanban_step_status", step_mock),
            patch.object(t3_gateway, "verify_system_capabilities", AsyncMock(return_value={
                "framework_reachable": True,
                "vaultwarden_mcp": True,
                "guardrails_reachable": True,
                "hermes": {"reachable": True, "skills": [], "skills_count": 0, "enabled_toolsets": [], "tools": []},
                "a2a_agents": [],
                "a2a_healthy_count": 6,
                "a2a_total_count": 6,
                "task_matches": {},
                "missing_capabilities": [],
                "ready": True,
            })),
            patch.object(t3_gateway, "call_hermes_framework", hermes_mock),
        ]

    async def test_evaluate_guardrails_fails_closed_on_non_200(self):
        class FakeResp:
            status_code = 503

            def json(self):
                raise AssertionError("body must not be parsed on a non-200 verdict")

        class FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def post(self, url, json=None):
                return FakeResp()

        with patch.object(t3_gateway.httpx, "AsyncClient", FakeClient):
            result = await t3_gateway.evaluate_guardrails("q", "unverified")
        self.assertEqual(result["status"], "UNAVAILABLE")
        self.assertIsNone(result["filtered_content"])

    async def test_evaluate_guardrails_fails_closed_on_transport_error(self):
        class FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def post(self, url, json=None):
                raise RuntimeError("guardrails engine down")

        with patch.object(t3_gateway.httpx, "AsyncClient", FakeClient):
            result = await t3_gateway.evaluate_guardrails("q", "unverified")
        self.assertEqual(result["status"], "UNAVAILABLE")
        self.assertIsNone(result["filtered_content"])

    async def test_evaluate_guardrails_fails_closed_on_malformed_verdict(self):
        class FakeResp:
            status_code = 200

            def json(self):
                return {"unexpected": "shape"}

        class FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def post(self, url, json=None):
                return FakeResp()

        with patch.object(t3_gateway.httpx, "AsyncClient", FakeClient):
            result = await t3_gateway.evaluate_guardrails("q", "unverified")
        self.assertEqual(result["status"], "UNAVAILABLE")
        self.assertIsNone(result["filtered_content"])

    async def test_evaluate_guardrails_returns_valid_verdict(self):
        verdict = {"status": "PASSED", "filtered_content": "ok", "retry_prompt": None}

        class FakeResp:
            status_code = 200

            def json(self):
                return verdict

        class FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def post(self, url, json=None):
                return FakeResp()

        with patch.object(t3_gateway.httpx, "AsyncClient", FakeClient):
            result = await t3_gateway.evaluate_guardrails("q", "ok")
        self.assertEqual(result, verdict)

    async def test_unverified_output_is_never_released_as_completed(self):
        hive_post = AsyncMock()
        step_mock = AsyncMock()
        with ExitStack() as stack:
            for patcher in self._base_execute_patches(hive_post, step_mock):
                stack.enter_context(patcher)
            stack.enter_context(patch.object(t3_gateway, "evaluate_guardrails", AsyncMock(return_value={
                "status": "UNAVAILABLE",
                "filtered_content": None,
                "retry_prompt": None,
            })))
            resp = await t3_gateway.execute_t3_task(t3_gateway.T3ExecutionRequest(prompt="draft a release note"))

        self.assertEqual(resp.status, "FAILED")
        self.assertEqual(resp.guardrails_status, "UNAVAILABLE")
        self.assertIn("no unverified output was released", resp.final_response)
        self.assertNotIn("unverified secret payload", resp.final_response)
        self.assertTrue(any(c.args and c.args[0] == "/processes/error" for c in hive_post.await_args_list))
        failed_s3 = [
            c for c in step_mock.await_args_list
            if c.args and c.args[0] == "c3" and c.kwargs.get("column_id") == "blocked" and c.kwargs.get("status") == "FAILED"
        ]
        self.assertEqual(len(failed_s3), 1)

    async def test_non_passed_verdict_without_retry_prompt_fails_closed(self):
        with ExitStack() as stack:
            for patcher in self._base_execute_patches():
                stack.enter_context(patcher)
            stack.enter_context(patch.object(t3_gateway, "evaluate_guardrails", AsyncMock(return_value={
                "status": "REJECTED",
                "filtered_content": "blocked payload",
                "retry_prompt": None,
            })))
            resp = await t3_gateway.execute_t3_task(t3_gateway.T3ExecutionRequest(prompt="draft a release note"))

        self.assertEqual(resp.status, "FAILED")
        self.assertEqual(resp.guardrails_status, "REJECTED")
        self.assertNotIn("blocked payload", resp.final_response)

    async def test_retry_exhaustion_does_not_release_raw_output(self):
        hermes_mock = AsyncMock(return_value="raw hermes output")
        eval_mock = AsyncMock(return_value={
            "status": "NEEDS_REFINEMENT",
            "filtered_content": None,
            "retry_prompt": "please revise",
        })
        with ExitStack() as stack:
            for patcher in self._base_execute_patches(hermes_mock=hermes_mock):
                stack.enter_context(patcher)
            stack.enter_context(patch.object(t3_gateway, "evaluate_guardrails", eval_mock))
            resp = await t3_gateway.execute_t3_task(t3_gateway.T3ExecutionRequest(prompt="draft a release note", max_retries=2))

        self.assertEqual(resp.status, "FAILED")
        self.assertEqual(resp.iterations, 2)
        self.assertEqual(hermes_mock.await_count, 2)
        self.assertEqual(eval_mock.await_count, 2)
        self.assertNotIn("raw hermes output", resp.final_response)

    async def test_capability_ready_requires_guardrails_reachable(self):
        class FakeResp:
            status_code = 503
            text = ""

            def json(self):
                return {}

        class FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def get(self, url, **kwargs):
                return FakeResp()

        original = t3_gateway.tool_list_preapproved_project_credentials
        t3_gateway.tool_list_preapproved_project_credentials = lambda project: []
        try:
            with (
                patch.object(t3_gateway.httpx, "AsyncClient", FakeClient),
                patch.object(t3_gateway, "discover_hermes_capabilities", AsyncMock(return_value={
                    "reachable": True,
                    "skills": [],
                    "skills_count": 0,
                    "enabled_toolsets": [],
                    "tools": [],
                })),
                patch.object(t3_gateway, "discover_a2a_agents", AsyncMock(return_value=[])),
            ):
                caps = await t3_gateway.verify_system_capabilities(framework="hermes")
        finally:
            t3_gateway.tool_list_preapproved_project_credentials = original

        self.assertFalse(caps["guardrails_reachable"])
        self.assertFalse(caps["ready"])

    def test_infer_capabilities_from_natural_language_prompts(self):
        # Explicit named tool / inline capability phrases
        inferred_named = t3_gateway.infer_required_capabilities_from_prompt(
            "Use the invoice-vat-calculator tool to compute VAT for this order"
        )
        self.assertEqual([c["capability"] for c in inferred_named], ["skill:invoice-vat-calculator"])

        inferred_inline = t3_gateway.infer_required_capabilities_from_prompt(
            "Run skill:mermaid-renderer to inspect the graph"
        )
        self.assertEqual([c["capability"] for c in inferred_inline], ["skill:mermaid-renderer"])

        # High-precision specialized domain intents
        inferred_domain = t3_gateway.infer_required_capabilities_from_prompt(
            "Generate a QR code for https://nefertitiai.com and validate the OpenAPI spec"
        )
        caps_list = [c["capability"] for c in inferred_domain]
        self.assertIn("skill:qr-code-generator", caps_list)
        self.assertIn("skill:openapi-validator", caps_list)

        # Ordinary prompts must NOT false-trigger missing capability inference
        for normal_prompt in (
            "draft a release note for version 2.1",
            "explain how mutual TLS works in Go",
            "summarize our latest sprint progress",
            "remediate world-readable private key",
        ):
            self.assertEqual(
                t3_gateway.infer_required_capabilities_from_prompt(normal_prompt),
                [],
                f"unexpected false-positive inference for prompt: {normal_prompt!r}",
            )

    async def test_verify_capabilities_auto_infers_missing_and_recognizes_existing(self):
        class HealthyGuardrailsResp:
            status_code = 200
            text = "ok"

            def json(self):
                return {"status": "ok"}

        class HealthyClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def get(self, url, **kwargs):
                return HealthyGuardrailsResp()

        original_vw = t3_gateway.tool_list_preapproved_project_credentials
        t3_gateway.tool_list_preapproved_project_credentials = lambda project: []
        with tempfile.TemporaryDirectory() as tmpdir:
            old_gen_dir = os.environ.get("HERMES_GENERATED_SKILLS_DIR")
            os.environ["HERMES_GENERATED_SKILLS_DIR"] = tmpdir
            try:
                with (
                    patch.object(t3_gateway.httpx, "AsyncClient", HealthyClient),
                    patch.object(t3_gateway, "discover_a2a_agents", AsyncMock(return_value=[])),
                ):
                    # 1. No matching skill in Hermes or disk -> inferred missing capability
                    with patch.object(t3_gateway, "discover_hermes_capabilities", AsyncMock(return_value={
                        "reachable": True,
                        "skills": [],
                        "skills_count": 0,
                        "enabled_toolsets": ["web"],
                        "tools": ["web_search"],
                    })):
                        caps_missing = await t3_gateway.verify_system_capabilities(
                            framework="hermes",
                            prompt="Generate a QR code for https://nefertitiai.com",
                        )
                    self.assertIn("skill:qr-code-generator", caps_missing["inferred_capabilities"])
                    self.assertIn("skill:qr-code-generator", caps_missing["missing_capabilities"])
                    self.assertFalse(caps_missing["ready"])

                    # 2. Matching skill already present in Hermes -> satisfied, ready=True
                    with patch.object(t3_gateway, "discover_hermes_capabilities", AsyncMock(return_value={
                        "reachable": True,
                        "skills": [{"name": "qr-code-generator", "category": "media", "description": "Generate QR codes"}],
                        "skills_count": 1,
                        "enabled_toolsets": ["web"],
                        "tools": ["web_search"],
                    })):
                        caps_ok = await t3_gateway.verify_system_capabilities(
                            framework="hermes",
                            prompt="Generate a QR code for https://nefertitiai.com",
                        )
                    self.assertIn("skill:qr-code-generator", caps_ok["inferred_capabilities"])
                    self.assertEqual(caps_ok["missing_capabilities"], [])
                    self.assertTrue(caps_ok["ready"])
            finally:
                t3_gateway.tool_list_preapproved_project_credentials = original_vw
                if old_gen_dir is None:
                    os.environ.pop("HERMES_GENERATED_SKILLS_DIR", None)
                else:
                    os.environ["HERMES_GENERATED_SKILLS_DIR"] = old_gen_dir

    async def test_execute_t3_auto_inferred_capability_triggers_dev_loop_without_explicit_required(self):
        """End-to-end: NL prompt with NO required_capabilities auto-infers missing skill, triggers DevLoop, re-verifies, and completes."""
        class HealthyGuardrailsResp:
            status_code = 200
            text = "ok"

            def json(self):
                return {"status": "ok"}

        class HealthyClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def get(self, url, **kwargs):
                return HealthyGuardrailsResp()

        original_vw = t3_gateway.tool_list_preapproved_project_credentials
        t3_gateway.tool_list_preapproved_project_credentials = lambda project: []
        with tempfile.TemporaryDirectory() as tmpdir:
            old_gen_dir = os.environ.get("HERMES_GENERATED_SKILLS_DIR")
            os.environ["HERMES_GENERATED_SKILLS_DIR"] = tmpdir
            try:
                async def fake_dev_create(task_id, prompt, framework, missing_capabilities):
                    # Simulate Coder Crew writing verified SKILL.md into HERMES_GENERATED_SKILLS_DIR
                    skill_dir = os.path.join(tmpdir, "invoice-vat-calculator")
                    os.makedirs(skill_dir, exist_ok=True)
                    with open(os.path.join(skill_dir, "SKILL.md"), "w", encoding="utf-8") as fh:
                        fh.write("---\nname: invoice-vat-calculator\n---\n")
                    return {
                        "ok": True,
                        "status": "created",
                        "registered": True,
                        "created_skills": [{"name": "invoice-vat-calculator", "verified": True}],
                        "recovered_agents": [],
                    }

                dev_mock = AsyncMock(side_effect=fake_dev_create)
                with (
                    patch.object(t3_gateway.httpx, "AsyncClient", HealthyClient),
                    patch.object(t3_gateway, "check_hive_pause_state", AsyncMock(return_value={"hive_paused": False})),
                    patch.object(t3_gateway, "hive_monitor_post", AsyncMock()),
                    patch.object(t3_gateway, "resolve_user_workspace_id", AsyncMock(return_value="ws-auto-infer")),
                    patch.object(t3_gateway, "record_task_in_db", AsyncMock(return_value=([], {"main": "c0", "s1": "c1", "s2": "c2", "s3": "c3"}))),
                    patch.object(t3_gateway, "update_task_in_db", AsyncMock()),
                    patch.object(t3_gateway, "update_kanban_step_status", AsyncMock()),
                    patch.object(t3_gateway, "resolve_routa_board_id", AsyncMock(return_value="b1")),
                    patch.object(t3_gateway, "routa_create_card", AsyncMock(return_value="c-dev")),
                    patch.object(t3_gateway, "discover_hermes_capabilities", AsyncMock(return_value={
                        "reachable": True,
                        "skills": [],
                        "skills_count": 0,
                        "enabled_toolsets": ["web"],
                        "tools": [],
                    })),
                    patch.object(t3_gateway, "discover_a2a_agents", AsyncMock(return_value=[])),
                    patch.object(t3_gateway, "delegate_creation_to_dev_agent", dev_mock),
                    patch.object(t3_gateway, "call_hermes_framework", AsyncMock(return_value="VAT computed: 19.00 EUR.")),
                    patch.object(t3_gateway, "evaluate_guardrails", AsyncMock(return_value={"status": "PASSED", "filtered_content": "VAT computed: 19.00 EUR."})),
                    patch.object(t3_gateway, "classify_tier3_summary", AsyncMock(return_value=None)),
                ):
                    req = t3_gateway.T3ExecutionRequest(
                        prompt="Use the invoice-vat-calculator tool to compute VAT for 100 EUR at 19%",
                    )
                    resp = await t3_gateway.execute_t3_task(req)

                self.assertEqual(resp.status, "COMPLETED")
                self.assertTrue(resp.dev_loop_invoked)
                self.assertTrue(resp.capabilities_verified)
                self.assertIn("skill:invoice-vat-calculator", resp.discovered_capabilities["inferred_capabilities"])
                self.assertEqual(resp.discovered_capabilities["missing_capabilities"], [])
                dev_mock.assert_awaited_once()
                self.assertIn("skill:invoice-vat-calculator", dev_mock.await_args.kwargs["missing_capabilities"])
            finally:
                t3_gateway.tool_list_preapproved_project_credentials = original_vw
                if old_gen_dir is None:
                    os.environ.pop("HERMES_GENERATED_SKILLS_DIR", None)
                else:
                    os.environ["HERMES_GENERATED_SKILLS_DIR"] = old_gen_dir

    def test_enforce_output_discipline_strips_duplicate_and_contradictory_summaries(self):
        # 1. Duplicate summary headings -> keeps first conclusion, drops second
        dup_text = (
            "## Summary\n"
            "Could not retrieve Q3 procurement records from the ERP connector.\n"
            "- Accessed: Research API and project workspace.\n"
            "- Missing: Internal ERP procurement ledger.\n\n"
            "## Final Summary\n"
            "Task completed successfully with all procurement records retrieved."
        )
        cleaned_dup = t3_gateway.enforce_output_discipline("Retrieve Q3 procurement records", dup_text)
        self.assertIn("Could not retrieve Q3 procurement records", cleaned_dup)
        self.assertNotIn("Final Summary", cleaned_dup)
        self.assertNotIn("Task completed successfully", cleaned_dup)

        # 2. Horizontal-rule contradictory trailing recap -> stripped
        hr_text = (
            "Unable to retrieve procurement records because ERP credentials are missing.\n\n"
            "---\n"
            "Task completed successfully. All requested records were retrieved."
        )
        cleaned_hr = t3_gateway.enforce_output_discipline("Retrieve Q3 procurement records", hr_text)
        self.assertIn("Unable to retrieve procurement records", cleaned_hr)
        self.assertNotIn("Task completed successfully", cleaned_hr)

    def test_enforce_output_discipline_strips_unrequested_template_but_preserves_requested(self):
        unrequested = (
            "I could not retrieve the Q3 procurement records.\n"
            "- Accessed: Project workspace.\n"
            "- Missing: Internal ERP procurement records.\n"
            "- Verified partial results: None.\n\n"
            "### Procurement Template\n"
            "| Supplier | Amount | Status |\n"
            "| --- | --- | --- |\n"
            "| Supplier A | $XX,XXX | TBD |\n"
            "| Supplier B | [Insert Amount] | Placeholder |\n"
        )
        cleaned = t3_gateway.enforce_output_discipline("List Q3 procurement spend by supplier", unrequested)
        self.assertIn("I could not retrieve the Q3 procurement records.", cleaned)
        self.assertIn("Missing: Internal ERP procurement records.", cleaned)
        self.assertNotIn("Supplier A", cleaned)
        self.assertNotIn("Procurement Template", cleaned)
        self.assertNotIn("$XX,XXX", cleaned)

        # When explicitly requested, template is preserved intact
        preserved = t3_gateway.enforce_output_discipline(
            "Provide a procurement template with placeholder suppliers and amounts",
            unrequested,
        )
        self.assertIn("Procurement Template", preserved)
        self.assertIn("Supplier A", preserved)

    def test_enforce_output_discipline_passes_clean_single_conclusion_unchanged(self):
        clean = (
            "I could not retrieve Q3 procurement records.\n\n"
            "- **Accessed:** Research API and session workspace.\n"
            "- **Missing:** Internal ERP procurement database.\n"
            "- **Verified partial results:** None."
        )
        self.assertEqual(
            t3_gateway.enforce_output_discipline("Retrieve Q3 procurement records", clean),
            clean,
        )

    def test_enforce_output_discipline_reconciles_pricing_tie_sole_winner(self):
        contradicted = (
            "Cost breakdown:\n"
            "- Option A: £100 + £20 fee = £120\n"
            "- Option B: £120 flat = £120\n\n"
            "Summary: Option A is the cheapest option and clear winner."
        )
        reconciled = t3_gateway.enforce_output_discipline("Compare Option A vs Option B pricing", contradicted)
        self.assertNotIn("clear winner", reconciled)
        self.assertIn("Option A and Option B are tied at £120", reconciled)
        self.assertIn("no sole winner on price alone", reconciled)

        honest_tie = (
            "- Option A: £120\n"
            "- Option B: £120\n\n"
            "Summary: Both Option A and Option B are tied at £120, so there is no sole winner."
        )
        self.assertEqual(
            t3_gateway.enforce_output_discipline("Compare Option A vs Option B pricing", honest_tie),
            honest_tie,
        )

    async def test_hermes_tool_verify_code_mutations_dispatch(self):
        turn = {"n": 0}
        tool_messages = []

        class FakeResp:
            status_code = 200

            def __init__(self, body):
                self._body = body

            def json(self):
                return self._body

        class FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def post(self, url, json=None, headers=None):
                turn["n"] += 1
                if turn["n"] == 1:
                    return FakeResp({
                        "choices": [{
                            "message": {
                                "role": "assistant",
                                "content": None,
                                "tool_calls": [{
                                    "id": "call_mut_1",
                                    "type": "function",
                                    "function": {
                                        "name": "tool_verify_code_mutations",
                                        "arguments": '{"module_name": "dedup", "source_code": "def f(xs): return xs[0]"}',
                                    },
                                }],
                            }
                        }]
                    })
                tool_messages.extend([m for m in (json or {}).get("messages", []) if m.get("role") == "tool"])
                return FakeResp({
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": "Verified 1/1 mutants killed; exit_code=1 detected by assert res == 'first'.",
                        }
                    }]
                })

        fake_verify_res = {
            "status": "ok",
            "report": {
                "passed": True,
                "mutants_tested": 1,
                "mutants_killed": 1,
                "original_run": {"command": "python3 -I dedup.py --self-test", "exit_code": 0, "runtime_ms": 18, "tests_run": 1},
                "results": [{
                    "mutant_id": "M1",
                    "category": "first_record_wins_to_last_record_wins",
                    "detected": True,
                    "detecting_assertion": "assert res == 'first'",
                    "mutant_run": {"exit_code": 1, "runtime_ms": 16, "tests_run": 1, "tests_failed": 1},
                }],
            },
        }
        with (
            patch.object(t3_gateway.httpx, "AsyncClient", FakeClient),
            patch.object(t3_gateway, "verify_code_mutations", AsyncMock(return_value=fake_verify_res)),
        ):
            out = await t3_gateway.call_hermes_framework(
                "Verify dedup first-record-wins requirement with mutation tests",
                "alice",
                [],
            )

        self.assertIn("1/1 mutants killed", out)
        self.assertEqual(len(tool_messages), 1)
        self.assertEqual(tool_messages[0]["name"], "tool_verify_code_mutations")


if __name__ == "__main__":
    unittest.main()
