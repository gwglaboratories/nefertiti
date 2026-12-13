"""Unit tests for Phase 1 privacy guarantees:
1. Ephemeral zero-retention execution in routa-engine/t3_gateway.py
2. Multi-tenant folder & cipher isolation in vaultwarden-engine/mcp_server.py
"""
import asyncio
import importlib.util
import logging
import os
import sqlite3
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import AsyncMock, MagicMock, patch

ROOT = Path(__file__).resolve().parent
REPO_ROOT = ROOT.parent


def _load_module(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, str(path))
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    spec.loader.exec_module(mod)
    return mod


class TestEphemeralZeroRetention(unittest.TestCase):
    def test_ephemeral_t3_execute_writes_zero_db_rows_zero_kanban_and_zero_prompt_logs(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            db_path = os.path.join(tmpdir, "ephemeral_test_t3.db")
            prev_db = os.environ.get("ROUTA_T3_DB_PATH")
            os.environ["ROUTA_T3_DB_PATH"] = db_path
            try:
                t3 = _load_module("t3_gateway_ephemeral_test", ROOT / "t3_gateway.py")
                secret_prompt = "TOP_SECRET_USER_PROMPT_99887766 summarize my private contract"

                captured_logs = []

                class _CaptureHandler(logging.Handler):
                    def emit(self, record):
                        captured_logs.append(self.format(record))

                handler = _CaptureHandler()
                t3.logger.addHandler(handler)

                captured_hermes_kwargs = {}

                async def _fake_hermes(**kwargs):
                    captured_hermes_kwargs.update(kwargs)
                    return "Sanitized ephemeral result."

                try:
                    with patch.object(t3, "check_hive_pause_state", AsyncMock(return_value={"hive_paused": False})), \
                         patch.object(t3, "hive_monitor_post", AsyncMock(return_value=None)), \
                         patch.object(t3, "resolve_user_workspace_id", AsyncMock(side_effect=AssertionError("Routa workspace must NOT be provisioned in ephemeral mode"))), \
                         patch.object(t3, "record_task_in_db", AsyncMock(side_effect=AssertionError("t3_gateway.db/Kanban must NOT be written in ephemeral mode"))), \
                         patch.object(t3, "update_task_in_db", AsyncMock(side_effect=AssertionError("t3_gateway.db must NOT be updated in ephemeral mode"))), \
                         patch.object(t3, "update_kanban_step_status", AsyncMock(side_effect=AssertionError("Routa Kanban must NOT be updated in ephemeral mode"))), \
                         patch.object(t3, "verify_system_capabilities", AsyncMock(return_value={
                             "ready": True,
                             "framework_reachable": True,
                             "vaultwarden_mcp": True,
                             "guardrails_reachable": True,
                             "hermes": {"skills": [], "skills_count": 0, "enabled_toolsets": []},
                             "a2a_healthy_count": 0,
                             "a2a_total_count": 0,
                             "task_matches": {},
                             "inferred_capabilities": [],
                             "missing_capabilities": [],
                         })) as mock_caps, \
                         patch.object(t3, "call_hermes_framework", AsyncMock(side_effect=_fake_hermes)), \
                         patch.object(t3, "evaluate_guardrails", AsyncMock(return_value={
                             "status": "PASSED",
                             "filtered_content": "Sanitized ephemeral result.",
                         })), \
                         patch.object(t3, "classify_tier3_summary", AsyncMock(return_value={"chat_summary": "Done"})):
                        req = t3.T3ExecutionRequest(
                            prompt=secret_prompt,
                            user_name="ephemeral-pq-client",
                            framework="hermes",
                            project_name="should-be-ignored",
                            mode="debug",  # Must be forced to 'live' when ephemeral=True
                            workspace_path=tmpdir,
                            ephemeral=True,
                        )
                        resp = asyncio.run(t3.execute_t3_task(req))
                finally:
                    t3.logger.removeHandler(handler)

                self.assertEqual(resp.status, "COMPLETED")
                self.assertTrue(resp.ephemeral)
                self.assertEqual(resp.mode, "live")
                self.assertEqual(resp.workspace_id, "ephemeral")
                self.assertEqual(captured_hermes_kwargs.get("ephemeral"), True)
                self.assertIsNone(captured_hermes_kwargs.get("project_name"))
                self.assertEqual(mock_caps.call_args.kwargs.get("ephemeral"), True)
                self.assertIsNone(mock_caps.call_args.kwargs.get("project_name"))

                # Verify 0 rows persisted in t3_gateway.db
                conn = sqlite3.connect(db_path)
                count = conn.execute("SELECT COUNT(*) FROM t3_delegated_tasks").fetchone()[0]
                conn.close()
                self.assertEqual(count, 0)

                # Verify prompt text never appeared in any log line
                joined_logs = "\n".join(captured_logs)
                self.assertNotIn("TOP_SECRET_USER_PROMPT_99887766", joined_logs)
                self.assertNotIn("private contract", joined_logs)
            finally:
                if prev_db is None:
                    os.environ.pop("ROUTA_T3_DB_PATH", None)
                else:
                    os.environ["ROUTA_T3_DB_PATH"] = prev_db

    def test_delete_user_t3_tasks_requires_internal_token_and_purges_only_target_user(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            db_path = os.path.join(tmpdir, "purge_test_t3.db")
            prev_db = os.environ.get("ROUTA_T3_DB_PATH")
            prev_tok = os.environ.get("INTERNAL_SERVICE_TOKEN")
            os.environ["ROUTA_T3_DB_PATH"] = db_path
            os.environ["INTERNAL_SERVICE_TOKEN"] = "phase3-secret-token"
            try:
                t3 = _load_module("t3_gateway_purge_test", ROOT / "t3_gateway.py")
                conn = sqlite3.connect(db_path)
                conn.execute(
                    "INSERT INTO t3_delegated_tasks (task_id, workspace_id, prompt, user_name, framework, status, created_at, updated_at) "
                    "VALUES ('t1', 'w1', 'alice secret task', 'Alice', 'hermes', 'COMPLETED', '2026-12-13', '2026-12-13')"
                )
                conn.execute(
                    "INSERT INTO t3_delegated_tasks (task_id, workspace_id, prompt, user_name, framework, status, created_at, updated_at) "
                    "VALUES ('t2', 'w2', 'bob task', 'bob', 'hermes', 'COMPLETED', '2026-12-13', '2026-12-13')"
                )
                conn.commit()
                conn.close()

                # Unauthorized calls must fail with 401
                with self.assertRaises(t3.HTTPException) as ctx:
                    asyncio.run(t3.delete_user_t3_tasks("alice", x_internal_token="wrong-token"))
                self.assertEqual(ctx.exception.status_code, 401)

                with self.assertRaises(t3.HTTPException) as ctx2:
                    asyncio.run(t3.delete_user_t3_tasks("alice", x_internal_token=None))
                self.assertEqual(ctx2.exception.status_code, 401)

                # Valid internal token purges only alice (case-insensitive) and preserves bob
                res = asyncio.run(t3.delete_user_t3_tasks("alice", x_internal_token="phase3-secret-token"))
                self.assertTrue(res["success"])
                self.assertEqual(res["deleted_tasks"], 1)

                conn = sqlite3.connect(db_path)
                remaining = conn.execute("SELECT task_id, user_name FROM t3_delegated_tasks").fetchall()
                conn.close()
                self.assertEqual(remaining, [("t2", "bob")])
            finally:
                if prev_db is None:
                    os.environ.pop("ROUTA_T3_DB_PATH", None)
                else:
                    os.environ["ROUTA_T3_DB_PATH"] = prev_db
                if prev_tok is None:
                    os.environ.pop("INTERNAL_SERVICE_TOKEN", None)
                else:
                    os.environ["INTERNAL_SERVICE_TOKEN"] = prev_tok


class TestVaultwardenMultiTenantMcp(unittest.TestCase):
    def test_mcp_folder_and_cipher_isolation(self):
        mcp = _load_module("vaultwarden_mcp_test", REPO_ROOT / "vaultwarden-engine" / "mcp_server.py")

        folders = [
            {"id": "f-a", "name": "[u:user-a] Production"},
            {"id": "f-b", "name": "[u:user-b] Production"},
        ]
        ciphers = [
            {
                "id": "c-a",
                "folderId": "f-a",
                "name": "AWS Key A",
                "login": {"username": "alice", "password": "pwA", "uris": []},
                "fields": [{"name": "_owner_user_id", "value": "user-a"}, {"name": "api_key", "value": "AK-A"}],
            },
            {
                "id": "c-b",
                "folderId": "f-b",
                "name": "AWS Key B",
                "login": {"username": "bob", "password": "pwB", "uris": []},
                "fields": [{"name": "_owner_user_id", "value": "user-b"}, {"name": "api_key", "value": "AK-B"}],
            },
            {
                "id": "c-unowned",
                "folderId": "f-a",
                "name": "Unowned Legacy",
                "login": {"username": "legacy", "password": "pwL", "uris": []},
                "fields": [{"name": "api_key", "value": "AK-L"}],
            },
        ]

        with patch.object(mcp, "get_vault_folders", MagicMock(return_value=folders)), \
             patch.object(mcp, "get_vault_ciphers", MagicMock(return_value=ciphers)):
            # 1. Ambiguous lookup without owner_user_id must fail closed (never leak another user's folder)
            ambig = mcp.tool_list_preapproved_project_credentials("Production")
            self.assertEqual(ambig[0]["status"], "error")
            self.assertIn("Ambiguous", ambig[0]["message"])

            # 2. Scoped lookup for user-a returns ONLY user-a's owned cipher (excludes user-b AND unowned)
            res_a = mcp.tool_list_preapproved_project_credentials("Production", owner_user_id="user-a")
            self.assertEqual([r["id"] for r in res_a], ["c-a"])

            # 3. Cross-tenant secret fetch is denied
            denied_cross = mcp.tool_get_credential_secret("c-b", "Production", owner_user_id="user-a")
            self.assertIn("error", denied_cross)

            # 4. Unowned cipher secret fetch is denied
            denied_unowned = mcp.tool_get_credential_secret("c-unowned", "Production", owner_user_id="user-a")
            self.assertIn("error", denied_unowned)

            # 5. Legitimate owned secret fetch succeeds and omits internal _owner_user_id from custom_fields
            ok_a = mcp.tool_get_credential_secret("c-a", "Production", owner_user_id="user-a")
            self.assertEqual(ok_a["status"], "success")
            self.assertEqual(ok_a["api_key"], "AK-A")
            self.assertNotIn("_owner_user_id", ok_a["custom_fields"])


if __name__ == "__main__":
    unittest.main()
