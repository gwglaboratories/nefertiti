#!/usr/bin/env python3
"""
Phase 3 verification tests:
1. Atomic task decomposition (never collapses into 3 generic phase cards).
2. Backlog Refiner rejection/split rules (>5 acceptance criteria, multi-module, generic 3-phase wrappers).
3. Coordinator / Session-mode plan proposal, natural-language revision/approval, and cancellation.
4. Per-card specialist + paired Hermes profile execution (X-Hermes-Profile header & per-card Kanban lifecycle).
5. Ephemeral zero-retention compatibility with multi-specialist routing.
6. Live T3 Gateway /api/v1/t3/plan & /feedback smoke test.
"""
import asyncio
import json
import os
import sqlite3
import sys
import tempfile
import unittest
import urllib.request
from pathlib import Path
from unittest.mock import AsyncMock, patch

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT))

import specialist_router  # noqa: E402
import t3_gateway  # noqa: E402


class Phase3DecompositionAndRoutingTests(unittest.IsolatedAsyncioTestCase):
    def test_single_focused_prompt_creates_one_atomic_card_not_three_phases(self):
        cards = specialist_router.decompose_goal_atomic(
            "Fix the pagination bug in the invoices API endpoint",
            is_live=False,
        )
        self.assertEqual(len(cards), 1)
        c = cards[0]
        self.assertEqual(c["specialist_id"], "mustapha")
        self.assertEqual(c["hermes_profile"], "mustapha")
        self.assertGreaterEqual(len(c["acceptance_criteria"]), 1)
        self.assertLessEqual(len(c["acceptance_criteria"]), 5)
        self.assertTrue(c["verification_command"])

    def test_multi_module_prompt_assigns_distinct_hive_specialists(self):
        prompt = (
            "1. Implement the OAuth token refresh endpoint in the auth service\n"
            "2. Run a security audit on mTLS certificates and RBAC permissions\n"
            "3. Audit Hive integrity parity and register a new billing specialist profile\n"
            "4. Draft an executive summary email for the client"
        )
        cards = specialist_router.decompose_goal_atomic(prompt, is_live=False)
        self.assertEqual(len(cards), 4)
        self.assertEqual([c["specialist_id"] for c in cards], ["mustapha", "jacques", "andor", "cleo"])
        self.assertEqual([c["hermes_profile"] for c in cards], ["mustapha", "jacques", "andor", "cleo"])
        for c in cards:
            self.assertLessEqual(len(c["acceptance_criteria"]), 5)
            self.assertTrue(c["verification_command"])

    def test_backlog_refiner_splits_oversized_criteria_and_multi_module_cards(self):
        oversized = [
            {
                "title": "Monolithic Auth & Billing Card",
                "objective": "Handle everything at once",
                "specialist_id": "mustapha",
                "acceptance_criteria": [f"Criterion {i}" for i in range(1, 9)],
            },
            {
                "title": "Combined Code + Security Card",
                "objective": "Build API and audit vulnerabilities",
                "modules": ["payments-api-service", "security-mtls-audit"],
                "acceptance_criteria": ["API works", "mTLS audited"],
            },
        ]
        refined, report = specialist_router.enforce_backlog_refiner_rules(oversized, is_live=False)
        self.assertEqual(report["split_count"], 2)
        self.assertEqual(len(refined), 4)
        for c in refined:
            self.assertLessEqual(len(c["acceptance_criteria"]), 5)
        # Multi-module card split across mustapha and jacques
        specs = [c["specialist_id"] for c in refined[2:]]
        self.assertEqual(specs, ["mustapha", "jacques"])

    def test_backlog_refiner_rejects_generic_three_phase_wrapper_cards(self):
        generic_three = [
            {"title": "Phase 1: Discovery", "objective": "Discover"},
            {"title": "Phase 2: Execution", "objective": "Execute"},
            {"title": "Phase 3: Review", "objective": "Review"},
        ]
        refined, report = specialist_router.enforce_backlog_refiner_rules(generic_three, is_live=False)
        self.assertEqual(report["rejected_generic_phase_cards"], 3)
        self.assertEqual(len(refined), 0)

    def test_natural_language_feedback_intent_and_revisions(self):
        self.assertEqual(specialist_router.interpret_plan_feedback("looks good, go ahead"), "approve")
        self.assertEqual(specialist_router.interpret_plan_feedback("yes proceed"), "approve")
        self.assertEqual(specialist_router.interpret_plan_feedback("cancel this plan"), "cancel")
        self.assertEqual(
            specialist_router.interpret_plan_feedback("looks good, but assign card 1 to jacques"),
            "revise",
        )

        cards = specialist_router.decompose_goal_atomic(
            "1. Build payment webhook handler\n2. Summarize rollout notes for client",
            is_live=False,
        )
        revised, _ = specialist_router.apply_natural_language_plan_revision(
            cards, "assign card 2 to jacques", is_live=False
        )
        self.assertEqual(revised[1]["specialist_id"], "jacques")
        self.assertEqual(revised[1]["hermes_profile"], "jacques")

        added, _ = specialist_router.apply_natural_language_plan_revision(
            revised, "add a card for checking Hive parity and integrity", is_live=False
        )
        self.assertEqual(len(added), 3)
        self.assertEqual(added[2]["specialist_id"], "andor")

        removed, _ = specialist_router.apply_natural_language_plan_revision(
            added, "remove card 2", is_live=False
        )
        self.assertEqual(len(removed), 2)

        # Out-of-bounds remove & unknown specialist assign must NOT append bogus cards
        oob, oob_rep = specialist_router.apply_natural_language_plan_revision(
            removed, "remove card 99", is_live=False
        )
        self.assertEqual(len(oob), 2)
        self.assertIn("does not exist", oob_rep.get("revision_warning", ""))

        bad_spec, bad_rep = specialist_router.apply_natural_language_plan_revision(
            oob, "assign card 1 to nonexistent_bot", is_live=False
        )
        self.assertEqual(len(bad_spec), 2)
        self.assertIn("Unknown specialist", bad_rep.get("revision_warning", ""))

    async def test_session_plan_propose_revise_and_approve_executes_per_profile(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            prev_db = t3_gateway.T3_DB_PATH
            t3_gateway.T3_DB_PATH = os.path.join(tmpdir, "phase3_plan.db")
            t3_gateway.init_db()
            try:
                # 1. Propose plan -> zero Kanban cards created
                plan_resp = await t3_gateway.create_session_plan(
                    t3_gateway.T3PlanRequest(
                        prompt="1. Implement auth middleware in backend API\n2. Audit mTLS certs for security vulnerabilities",
                        user_name="alice",
                        mode="debug",
                    )
                )
                self.assertEqual(plan_resp["status"], "AWAITING_APPROVAL")
                self.assertFalse(plan_resp["kanban_cards_created"])
                self.assertEqual(len(plan_resp["cards"]), 2)
                self.assertIn("Mustapha", plan_resp["chat_proposal"])
                self.assertIn("Jacques", plan_resp["chat_proposal"])

                plan_id = plan_resp["plan_id"]

                # 2. Natural-language revision -> still zero Kanban cards
                rev_resp = await t3_gateway.submit_session_plan_feedback(
                    plan_id,
                    t3_gateway.T3PlanFeedbackRequest(
                        message="add a card for drafting client release summary",
                        user_name="alice",
                    ),
                )
                self.assertEqual(rev_resp["intent"], "revise")
                self.assertFalse(rev_resp["kanban_cards_created"])
                self.assertEqual(len(rev_resp["cards"]), 3)
                self.assertEqual([c["hermes_profile"] for c in rev_resp["cards"]], ["mustapha", "jacques", "cleo"])

                # 3. Approve & execute -> dispatches each card to its distinct Hermes profile
                dispatched_profiles = []
                kanban_updates = []

                async def _fake_hermes(**kwargs):
                    dispatched_profiles.append(kwargs.get("profile"))
                    return f"Completed by profile={kwargs.get('profile')}"

                async def _fake_kanban_update(card_id, column_id, status, comment=None):
                    kanban_updates.append((card_id, column_id, status))

                async def _fake_routa_create(*args, **kwargs):
                    return f"card-{len(kanban_updates) + kwargs.get('position', 0)}"

                with patch.object(t3_gateway, "check_hive_pause_state", AsyncMock(return_value={"hive_paused": False})), \
                     patch.object(t3_gateway, "hive_monitor_post", AsyncMock(return_value=None)), \
                     patch.object(t3_gateway, "resolve_user_workspace_id", AsyncMock(return_value="ws-alice")), \
                     patch.object(t3_gateway, "resolve_routa_board_id", AsyncMock(return_value="board-1")), \
                     patch.object(t3_gateway, "routa_create_card", AsyncMock(side_effect=_fake_routa_create)), \
                     patch.object(t3_gateway, "update_kanban_step_status", AsyncMock(side_effect=_fake_kanban_update)), \
                     patch.object(t3_gateway, "update_kanban_main_card", AsyncMock(return_value=None)), \
                     patch.object(t3_gateway, "verify_system_capabilities", AsyncMock(return_value={
                         "ready": True,
                         "framework_reachable": True,
                         "vaultwarden_mcp": True,
                         "guardrails_reachable": True,
                         "hermes": {"skills": [], "skills_count": 0, "enabled_toolsets": [], "profiles": [{"name": "mustapha"}, {"name": "jacques"}, {"name": "cleo"}]},
                         "a2a_healthy_count": 6,
                         "a2a_total_count": 6,
                         "task_matches": {},
                         "inferred_capabilities": [],
                         "missing_capabilities": [],
                     })), \
                     patch.object(t3_gateway, "call_hermes_framework", AsyncMock(side_effect=_fake_hermes)), \
                     patch.object(t3_gateway, "evaluate_guardrails", AsyncMock(side_effect=lambda query, agent_response: {
                         "status": "PASSED",
                         "filtered_content": agent_response,
                     })), \
                     patch.object(t3_gateway, "classify_tier3_summary", AsyncMock(return_value={"chat_summary": "All 3 done"})):
                    exec_resp = await t3_gateway.approve_and_execute_session_plan(
                        plan_id,
                        t3_gateway.T3PlanApproveRequest(user_name="alice", execute=True),
                    )

                self.assertEqual(exec_resp.status, "COMPLETED")
                self.assertEqual(dispatched_profiles, ["mustapha", "jacques", "cleo"])
                self.assertEqual(exec_resp.specialists_invoked, ["mustapha", "jacques", "cleo"])
                self.assertEqual(exec_resp.hermes_profiles_invoked, ["mustapha", "jacques", "cleo"])
                self.assertEqual(len(exec_resp.step_results), 3)
                # Each card moved to dev/IN_PROGRESS then done/COMPLETED individually
                in_prog = [u for u in kanban_updates if u[2] == "IN_PROGRESS"]
                completed = [u for u in kanban_updates if u[2] == "COMPLETED"]
                self.assertEqual(len(in_prog), 3)
                self.assertEqual(len(completed), 3)
            finally:
                t3_gateway.T3_DB_PATH = prev_db

    async def test_call_hermes_framework_sends_x_hermes_profile_header(self):
        captured_headers = {}

        class _FakeResp:
            status_code = 200

            def json(self):
                return {"choices": [{"message": {"role": "assistant", "content": "Jacques verified mTLS."}}]}

        class _FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def post(self, url, json=None, headers=None):
                captured_headers.update(headers or {})
                return _FakeResp()

        with patch.object(t3_gateway.httpx, "AsyncClient", _FakeClient):
            out = await t3_gateway.call_hermes_framework(
                prompt="Audit mTLS certs",
                user_name="alice",
                history=[],
                profile="jacques",
                specialist_name="Jacques",
                specialist_system_prompt="You are Jacques, Security Agent.",
            )

        self.assertIn("Jacques verified mTLS", out)
        self.assertEqual(captured_headers.get("X-Hermes-Profile"), "jacques")

    def test_live_t3_gateway_plan_and_feedback_endpoints(self):
        base = f"http://127.0.0.1:{os.environ.get('ROUTA_T3_PORT', '3211')}"
        try:
            with urllib.request.urlopen(f"{base}/health", timeout=3) as r:
                if r.status != 200:
                    self.skipTest("Live T3 gateway not healthy")
        except Exception as exc:
            self.skipTest(f"Live T3 gateway not reachable: {exc}")

        def _post(path, payload):
            req = urllib.request.Request(
                f"{base}{path}",
                data=json.dumps(payload).encode("utf-8"),
                headers={"Content-Type": "application/json"},
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=10) as resp:
                return resp.status, json.loads(resp.read().decode("utf-8"))

        st, plan = _post("/api/v1/t3/plan", {
            "prompt": "1. Fix login endpoint in backend\n2. Audit JWT validation security",
            "user_name": "phase3-smoke",
            "mode": "debug",
            "ephemeral": True,
        })
        self.assertEqual(st, 200)
        self.assertEqual(plan["status"], "AWAITING_APPROVAL")
        self.assertFalse(plan["kanban_cards_created"])
        self.assertEqual([c["specialist_id"] for c in plan["cards"]], ["mustapha", "jacques"])

        st_fb, fb = _post(f"/api/v1/t3/plan/{plan['plan_id']}/feedback", {
            "message": "cancel",
            "user_name": "phase3-smoke",
        })
        self.assertEqual(st_fb, 200)
        self.assertEqual(fb["status"], "CANCELLED")


if __name__ == "__main__":
    unittest.main()
