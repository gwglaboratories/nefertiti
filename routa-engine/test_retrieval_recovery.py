import json
import os
import sys
import unittest
from unittest.mock import AsyncMock, patch

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

import t3_gateway


class RetrievalDiagnosisAndRecoveryTests(unittest.IsolatedAsyncioTestCase):
    def test_extract_urls_and_expected_records(self):
        prompt = (
            "Read https://www.gov.uk/government/publications/annual-report-2026. "
            "Then check https://assets.publishing.service.gov.uk/report.pdf) for 30 expected entries."
        )
        urls = t3_gateway.extract_urls_from_prompt(prompt)
        self.assertEqual(
            urls,
            [
                "https://www.gov.uk/government/publications/annual-report-2026",
                "https://assets.publishing.service.gov.uk/report.pdf",
            ],
        )
        self.assertEqual(t3_gateway.extract_expected_record_count(prompt), 30)
        self.assertEqual(t3_gateway.extract_expected_record_count("Extract all 30 supplier rows"), 30)
        self.assertIsNone(t3_gateway.extract_expected_record_count("Summarize this publication"))

    def test_extract_urls_falls_back_to_recent_user_history_for_followup_pdf_reference(self):
        history = [
            {"role": "user", "content": "Please read https://agency.gov/publications/budget.pdf"},
            {"role": "assistant", "content": "I could not load the PDF."},
        ]
        urls = t3_gateway.extract_urls_from_prompt("Try another official format for that report", history)
        self.assertEqual(urls, ["https://agency.gov/publications/budget.pdf"])

    async def test_retrieve_source_direct_fallback_recovers_official_html_when_pdf_fails(self):
        class FakeResp:
            def __init__(self, status_code, content, content_type):
                self.status_code = status_code
                self.content = content
                self.text = content.decode("utf-8", errors="ignore")
                self.headers = {"content-type": content_type}

            def json(self):
                return json.loads(self.text)

        class FakeAsyncClient:
            def __init__(self, *args, **kwargs):
                pass

            async def __aenter__(self):
                return self

            async def __aexit__(self, *args):
                return False

            async def post(self, url, **kwargs):
                raise RuntimeError("research-api temporarily down")

            async def get(self, url, **kwargs):
                if url.endswith(".pdf"):
                    return FakeResp(200, b"%PDF-1.7\x00\x01binary-compressed", "application/pdf")
                if url.endswith(".html"):
                    html = (
                        b"<html><body><h1>Official Gov Report</h1>"
                        b"<p>Verified FY2026 expenditure is 4.2 billion with full regional audit findings.</p>"
                        b"</body></html>"
                    )
                    return FakeResp(200, html, "text/html; charset=utf-8")
                return FakeResp(404, b"Not Found", "text/plain")

        with patch.object(t3_gateway.httpx, "AsyncClient", FakeAsyncClient):
            res = await t3_gateway.retrieve_source_with_diagnostics(
                "https://agency.gov/publications/fy2026-report.pdf",
                try_alternate_formats=True,
            )

        self.assertTrue(res["success"])
        diag = res["diagnostics"]
        self.assertTrue(diag["browsing_available"])
        self.assertTrue(diag["request_attempted"])
        self.assertTrue(diag["source_loaded"])
        self.assertTrue(diag["extraction_succeeded"])
        self.assertEqual(diag["selected_format"], "html")
        self.assertTrue(any(a["url"].endswith(".html") and a["extraction_succeeded"] for a in diag["alternate_formats_tried"]))
        self.assertIn("4.2 billion", res["result"]["summary"])

    async def test_execute_t3_task_runs_preflight_retrieval_and_returns_partial_record_diagnostics(self):
        fake_retrieval = {
            "url": "https://procurement.gov/suppliers",
            "success": True,
            "result": {
                "source": "direct-http-csv",
                "title": "Official CSV Dataset",
                "summary": "supplier_id,name\nSUP-001,Alpha Logistics\nSUP-002,Beta Supply",
                "url": "https://procurement.gov/suppliers.csv",
                "relevance_score": 0.96,
            },
            "partial_result": {
                "source": "direct-http-csv",
                "title": "Official CSV Dataset",
                "summary": "supplier_id,name\nSUP-001,Alpha Logistics\nSUP-002,Beta Supply",
                "url": "https://procurement.gov/suppliers.csv",
                "relevance_score": 0.96,
            },
            "error": "Verified 2 of 30 expected records (28 missing)",
            "diagnostics": {
                "browsing_available": True,
                "browsing_backends": ["firecrawl", "direct-http"],
                "request_attempted": True,
                "source_loaded": True,
                "extraction_succeeded": True,
                "selected_format": "csv",
                "failure_stage": "partial_records",
                "failure_reason": "Verified 2 of 30 expected records (28 missing)",
                "alternate_formats_tried": [
                    {
                        "format": "csv",
                        "url": "https://procurement.gov/suppliers.csv",
                        "source_loaded": True,
                        "extraction_succeeded": True,
                        "http_status": 200,
                    }
                ],
                "expected_records": 30,
                "verified_records_count": 2,
                "missing_records_count": 28,
                "partial_results_available": True,
            },
        }

        captured_kwargs = {}

        async def fake_hermes(*args, **kwargs):
            captured_kwargs.update(kwargs)
            return (
                "Retrieval status: browsing available (true), request attempted (true), "
                "source loaded (true), extraction succeeded (true via official CSV).\n"
                "Verified partial results (2 of 30 expected supplier rows): SUP-001 Alpha Logistics, SUP-002 Beta Supply.\n"
                "Missing records: 28 of 30 expected supplier rows were absent from the published CSV."
            )

        with (
            patch.object(t3_gateway, "check_hive_pause_state", AsyncMock(return_value={"hive_paused": False})),
            patch.object(t3_gateway, "hive_monitor_post", AsyncMock(return_value=True)),
            patch.object(t3_gateway, "resolve_user_workspace_id", AsyncMock(return_value="ws-test")),
            patch.object(t3_gateway, "record_task_in_db", AsyncMock(return_value=([], {"main": "m1", "s1": "s1", "s2": "s2", "s3": "s3"}))),
            patch.object(t3_gateway, "update_task_in_db", AsyncMock()),
            patch.object(t3_gateway, "update_kanban_step_status", AsyncMock()),
            patch.object(t3_gateway, "verify_system_capabilities", AsyncMock(return_value={
                "framework_reachable": True,
                "vaultwarden_mcp": True,
                "guardrails_reachable": True,
                "hermes": {"skills": [], "skills_count": 0, "enabled_toolsets": ["web", "browser"], "tools": []},
                "a2a_agents": [],
                "a2a_healthy_count": 6,
                "a2a_total_count": 6,
                "task_matches": {},
                "inferred_capabilities": [],
                "missing_capabilities": [],
                "ready": True,
            })),
            patch.object(t3_gateway, "retrieve_source_with_diagnostics", AsyncMock(return_value=fake_retrieval)),
            patch.object(t3_gateway, "call_hermes_framework", side_effect=fake_hermes),
            patch.object(t3_gateway, "evaluate_guardrails", AsyncMock(side_effect=lambda query, agent_response: {"status": "PASSED", "filtered_content": agent_response})),
            patch.object(t3_gateway, "classify_tier3_summary", AsyncMock(return_value=None)),
        ):
            req = t3_gateway.T3ExecutionRequest(
                prompt="Extract all 30 supplier rows from https://procurement.gov/suppliers",
                user_name="tester",
            )
            resp = await t3_gateway.execute_t3_task(req)

        self.assertEqual(resp.status, "COMPLETED")
        self.assertIsNotNone(resp.retrieval_diagnostics)
        self.assertTrue(resp.retrieval_diagnostics["browsing_available"])
        self.assertTrue(resp.retrieval_diagnostics["request_attempted"])
        self.assertTrue(resp.retrieval_diagnostics["source_loaded"])
        self.assertTrue(resp.retrieval_diagnostics["extraction_succeeded"])
        self.assertEqual(resp.retrieval_diagnostics["expected_records"], 30)
        self.assertEqual(resp.retrieval_diagnostics["verified_records_count"], 2)
        self.assertEqual(resp.retrieval_diagnostics["missing_records_count"], 28)
        self.assertIn("2 verified of 30 expected (28 missing)", captured_kwargs.get("retrieval_context", ""))
        self.assertIn("Alpha Logistics", captured_kwargs.get("retrieval_context", ""))

    async def test_hermes_tool_retrieve_source_dispatch_logs_diagnostics(self):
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
                                    "id": "call_ret_1",
                                    "type": "function",
                                    "function": {
                                        "name": "tool_retrieve_source",
                                        "arguments": '{"url": "https://gov.example/report.pdf", "expected_records": 30}',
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
                            "content": "Browsing available: true. Source loaded: false. 0 of 30 supplier rows retrieved; 30 missing.",
                        }
                    }]
                })

        fake_ret = {
            "url": "https://gov.example/report.pdf",
            "success": False,
            "result": None,
            "partial_result": None,
            "error": "HTTP status 403",
            "diagnostics": {
                "browsing_available": True,
                "request_attempted": True,
                "source_loaded": False,
                "extraction_succeeded": False,
                "expected_records": 30,
                "verified_records_count": 0,
                "missing_records_count": 30,
            },
        }
        rlog = []
        with (
            patch.object(t3_gateway.httpx, "AsyncClient", FakeClient),
            patch.object(t3_gateway, "retrieve_source_with_diagnostics", AsyncMock(return_value=fake_ret)),
        ):
            out = await t3_gateway.call_hermes_framework(
                "Read https://gov.example/report.pdf",
                "alice",
                [],
                retrieval_log=rlog,
            )

        self.assertIn("0 of 30", out)
        self.assertEqual(len(rlog), 1)
        self.assertEqual(rlog[0]["diagnostics"]["missing_records_count"], 30)
        self.assertEqual(len(tool_messages), 1)
        self.assertEqual(tool_messages[0]["name"], "tool_retrieve_source")


if __name__ == "__main__":
    unittest.main()
