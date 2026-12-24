#!/usr/bin/env python3
"""
Routa Engine - Tier 3 REST API Gateway & Multi-Agent Orchestrator
-----------------------------------------------------------------
Core Functions:
1. Pre-agentic framework problem solving & task segmentation layer.
2. Dock for seamlessly swapping in and out agentic frameworks (Hermes, OpenCode, etc.).
3. Task persistence in dedicated t3_gateway.db and Kanban card mirroring via Routa HTTP API.
4. NeMo Guardrails interceptor with self-correction refinement loops.
"""

import os
import re
import ssl
import sys
import uuid
import hmac
import hashlib
import sqlite3
import json
import logging
import asyncio
from datetime import datetime, timezone
from typing import List, Dict, Any, Optional
from urllib.parse import urlparse

import httpx
from fastapi import FastAPI, HTTPException, BackgroundTasks, Header
from pydantic import BaseModel, Field

from specialist_router import (
    CANONICAL_HIVE_SPECIALISTS,
    apply_natural_language_plan_revision,
    classify_specialist_for_text,
    decompose_goal_atomic,
    enforce_backlog_refiner_rules,
    format_plan_proposal_for_chat,
    get_hive_specialist_catalog,
    interpret_plan_feedback,
    load_local_specialists,
    parse_llm_proposed_cards_json,
)

# Setup logging
logging.basicConfig(level=logging.INFO, format="%(asctime)s [%(levelname)s] %(message)s")
logger = logging.getLogger("routa_t3_gateway")

# Environment & Default Settings
SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
# Dedicated SQLite DB for T3 gateway metadata ONLY (never share routa.db with the Routa server)
T3_DB_PATH = os.environ.get("ROUTA_T3_DB_PATH", os.path.join(SCRIPT_DIR, "t3_gateway.db"))
ROUTA_API_URL = os.environ.get("ROUTA_API_URL", "http://127.0.0.1:3210").rstrip("/")
ROUTA_BOARD_ID = os.environ.get("ROUTA_BOARD_ID", "").strip() or None
PORT = int(os.environ.get("ROUTA_T3_PORT", "3211"))
HERMES_URL = os.environ.get("HERMES_GATEWAY_URL", "http://localhost:8642/v1/chat/completions")
HERMES_API_KEY = os.environ.get("HERMES_API_KEY", "").strip()
if not HERMES_API_KEY:
    logger.warning("HERMES_API_KEY is not set in environment; authenticated Hermes Gateway requests may fail.")
_hp = urlparse(HERMES_URL)
HERMES_BASE_URL = os.environ.get("HERMES_BASE_URL", f"{_hp.scheme}://{_hp.netloc}").rstrip("/")
GUARDRAILS_URL = os.environ.get("GUARDRAILS_ENGINE_URL", "http://localhost:8000")
RESEARCH_API_URL = os.environ.get("RESEARCH_API_URL", "http://localhost:8180").strip().rstrip("/")
INTERNAL_SERVICE_TOKEN = os.environ.get("INTERNAL_SERVICE_TOKEN", "").strip()
if not INTERNAL_SERVICE_TOKEN:
    for _env_candidate in (
        os.path.join(SCRIPT_DIR, ".env"),
        os.path.abspath(os.path.join(SCRIPT_DIR, "..", ".env")),
        "/opt/nefertiti/.env",
    ):
        if os.path.isfile(_env_candidate):
            try:
                with open(_env_candidate, "r", encoding="utf-8") as _ef:
                    for _line in _ef:
                        _line = _line.strip()
                        if _line.startswith("INTERNAL_SERVICE_TOKEN="):
                            INTERNAL_SERVICE_TOKEN = _line.split("=", 1)[1].strip()
                            break
                        if _line.startswith("RESEARCH_API_URL=") and not os.environ.get("RESEARCH_API_URL"):
                            RESEARCH_API_URL = _line.split("=", 1)[1].strip().rstrip("/")
            except OSError:
                pass
        if INTERNAL_SERVICE_TOKEN:
            break
if not INTERNAL_SERVICE_TOKEN:
    INTERNAL_SERVICE_TOKEN = "local-dev-token"

_raw_coord_url = os.environ.get("COORDINATOR_URL", "https://localhost:8181").strip().rstrip("/")
if _raw_coord_url.startswith("http://") and ":8181" in _raw_coord_url:
    _raw_coord_url = "https://" + _raw_coord_url[len("http://"):]
COORDINATOR_URL = _raw_coord_url

_raw_hive_url = os.environ.get("HIVE_MONITOR_URL", "https://localhost:8187").strip().rstrip("/")
if _raw_hive_url.startswith("http://") and ":8187" in _raw_hive_url:
    _raw_hive_url = "https://" + _raw_hive_url[len("http://"):]
HIVE_MONITOR_URL = _raw_hive_url

A2A_AGENT_ENDPOINTS: Dict[str, str] = {
    "coordinator": COORDINATOR_URL,
    "research": os.environ.get("RESEARCH_AGENT_URL", "https://localhost:8182").rstrip("/"),
    "infrastructure": os.environ.get("INFRA_AGENT_URL", "https://localhost:8184").rstrip("/"),
    "security": os.environ.get("SECURITY_AGENT_URL", "https://localhost:8185").rstrip("/"),
    "coder_crew": os.environ.get("CODER_AGENT_URL", "https://localhost:8186").rstrip("/"),
    "hive_monitor": HIVE_MONITOR_URL,
}

AGENTS_CERTS_DIR = os.environ.get("AGENTS_CERTS_DIR", os.path.abspath(os.path.join(SCRIPT_DIR, "..", "agents", "certs")))
HIVE_PAUSE_FAIL_CLOSED = os.environ.get("HIVE_PAUSE_FAIL_CLOSED", "true").strip().lower() in ("1", "true", "yes")
HIVE_HEARTBEAT_INTERVAL_SEC = max(2.0, float(os.environ.get("HIVE_HEARTBEAT_INTERVAL_SEC", "15")))
ROUTA_AUTO_INFER_CAPABILITIES = os.environ.get("ROUTA_AUTO_INFER_CAPABILITIES", "true").strip().lower() in ("1", "true", "yes")
ROUTA_DEV_CREATE_TIMEOUT_SEC = max(30.0, float(os.environ.get("ROUTA_DEV_CREATE_TIMEOUT_SEC", "120")))

_board_id_cache: Dict[str, str] = {}
_user_workspace_cache: Dict[str, str] = {}
_workspace_provision_lock: Optional[asyncio.Lock] = None


def _get_workspace_lock() -> asyncio.Lock:
    global _workspace_provision_lock
    if _workspace_provision_lock is None:
        _workspace_provision_lock = asyncio.Lock()
    return _workspace_provision_lock


def _derive_user_workspace_title(user_name: Optional[str], workspace_path: Optional[str]) -> Optional[str]:
    """Derive a deterministic Routa workspace title for a user, or None to stay on 'default'."""
    raw_user = (user_name or "").strip()
    if raw_user and raw_user.lower() not in ("user", "anonymous", "default"):
        slug = re.sub(r"[^a-zA-Z0-9._-]+", "-", raw_user.lower()).strip("-._")[:48]
        if slug:
            return f"User Workspace: {slug}"
    raw_path = (workspace_path or "").strip()
    if raw_path:
        digest = hashlib.sha256(raw_path.encode("utf-8")).hexdigest()[:10]
        return f"User Workspace: ws-{digest}"
    return None


async def resolve_user_workspace_id(
    requested_workspace_id: Optional[str],
    user_name: Optional[str] = None,
    workspace_path: Optional[str] = None,
) -> str:
    """Resolve or auto-provision a dedicated per-user Routa Kanban workspace instead of sharing 'default'."""
    req_ws = (requested_workspace_id or "").strip()
    if req_ws and req_ws.lower() != "default":
        return req_ws

    title = _derive_user_workspace_title(user_name, workspace_path)
    if not title:
        return "default"

    if title in _user_workspace_cache:
        return _user_workspace_cache[title]

    async with _get_workspace_lock():
        if title in _user_workspace_cache:
            return _user_workspace_cache[title]

        try:
            async with httpx.AsyncClient(timeout=10.0) as client:
                # 1. Check if this user's Routa workspace already exists
                list_resp = await client.get(f"{ROUTA_API_URL}/api/workspaces")
                if list_resp.status_code == 200:
                    for ws in list_resp.json().get("workspaces") or []:
                        if (ws.get("title") or "").strip() == title and ws.get("id"):
                            _user_workspace_cache[title] = ws["id"]
                            return ws["id"]

                # 2. Provision a dedicated Routa workspace for this user
                create_resp = await client.post(
                    f"{ROUTA_API_URL}/api/workspaces",
                    json={"title": title},
                )
                if create_resp.status_code in (200, 201):
                    data = create_resp.json()
                    ws_obj = data.get("workspace") if isinstance(data, dict) else None
                    ws_id = (ws_obj or data or {}).get("id")
                    if ws_id:
                        _user_workspace_cache[title] = ws_id
                        logger.info(f"Provisioned dedicated Routa Kanban workspace '{title}' -> id={ws_id}")
                        return ws_id
                logger.warning(
                    f"Could not provision Routa workspace '{title}' (HTTP {create_resp.status_code}): {create_resp.text[:200]}"
                )
        except Exception as e:
            logger.warning(f"Failed resolving/provisioning per-user Routa workspace '{title}': {e}; falling back to 'default'")

    return "default"


def _agents_mtls_client(timeout: float = 5.0) -> httpx.AsyncClient:
    """Create a strict CA-verified mTLS httpx.AsyncClient for Coordinator & Go A2A agent calls."""
    cert_file = os.path.join(AGENTS_CERTS_DIR, "coordinator.crt")
    key_file = os.path.join(AGENTS_CERTS_DIR, "coordinator.key")
    ca_file = os.path.join(AGENTS_CERTS_DIR, "ca.crt")
    if os.path.exists(cert_file) and os.path.exists(key_file) and os.path.exists(ca_file):
        ctx = ssl.create_default_context(ssl.Purpose.SERVER_AUTH, cafile=ca_file)
        ctx.minimum_version = ssl.TLSVersion.TLSv1_2
        # Allow private CA certs generated without Authority Key Identifier on Python 3.13+
        ctx.verify_flags &= ~getattr(ssl, "VERIFY_X509_STRICT", 0)
        ctx.check_hostname = True
        ctx.verify_mode = ssl.CERT_REQUIRED
        ctx.load_cert_chain(cert_file, key_file)
        return httpx.AsyncClient(timeout=timeout, verify=ctx)
    raise RuntimeError(f"Missing mTLS certificates in {AGENTS_CERTS_DIR} (need ca.crt, coordinator.crt, coordinator.key)")


async def check_hive_pause_state() -> Dict[str, Any]:
    """Query Coordinator /redundancy/status to enforce core.png's 'Pause Hive Activity Immediately' gate."""
    try:
        async with _agents_mtls_client(timeout=3.0) as client:
            resp = await client.get(f"{COORDINATOR_URL}/redundancy/status")
            if resp.status_code == 200:
                data = resp.json()
                data["coordinator_reachable"] = True
                return data
            logger.warning(f"Coordinator redundancy status returned HTTP {resp.status_code}")
    except Exception as e:
        logger.warning(f"Coordinator redundancy status unavailable: {e}")

    if HIVE_PAUSE_FAIL_CLOSED:
        return {
            "hive_paused": True,
            "coordinator_reachable": False,
            "pause_state": {
                "paused": True,
                "reason": "Coordinator (Queen) unreachable — fail-closed safety gate active",
            },
        }
    return {"hive_paused": False, "coordinator_reachable": False}


async def hive_monitor_post(path: str, payload: Dict[str, Any]) -> None:
    """Report real-time T3 process lifecycle events to Hive Integrity Monitor (core.png)."""
    try:
        async with _agents_mtls_client(timeout=3.0) as client:
            await client.post(f"{HIVE_MONITOR_URL}{path}", json=payload)
    except Exception as e:
        logger.debug(f"Hive Monitor {path} notification skipped: {e}")

app = FastAPI(
    title="Routa Engine T3 Gateway API",
    version="1.1.0",
    description="REST API Gateway for Routa Engine pre-agentic task segmentation, framework docking, and guardrails interception."
)

def _open_t3_db() -> sqlite3.Connection:
    conn = sqlite3.connect(T3_DB_PATH, timeout=10.0)
    conn.execute("PRAGMA journal_mode=WAL")
    conn.execute("PRAGMA busy_timeout=5000")
    return conn

# SQLite Initialization (dedicated t3_gateway.db — isolated from routa.db)
def init_db():
    try:
        conn = _open_t3_db()
        cursor = conn.cursor()
        cursor.execute("""
            CREATE TABLE IF NOT EXISTS t3_delegated_tasks (
                task_id TEXT PRIMARY KEY,
                workspace_id TEXT DEFAULT 'default',
                prompt TEXT NOT NULL,
                user_name TEXT DEFAULT 'user',
                framework TEXT DEFAULT 'hermes',
                status TEXT NOT NULL,
                current_iteration INTEGER DEFAULT 1,
                max_retries INTEGER DEFAULT 3,
                hermes_output TEXT,
                guardrails_status TEXT,
                final_response TEXT,
                error_message TEXT,
                kanban_cards_json TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            )
        """)
        existing_cols = {row[1] for row in cursor.execute("PRAGMA table_info(t3_delegated_tasks)").fetchall()}
        if "kanban_cards_json" not in existing_cols:
            cursor.execute("ALTER TABLE t3_delegated_tasks ADD COLUMN kanban_cards_json TEXT")
        if "retrieval_diagnostics_json" not in existing_cols:
            cursor.execute("ALTER TABLE t3_delegated_tasks ADD COLUMN retrieval_diagnostics_json TEXT")
        cursor.execute("""
            CREATE TABLE IF NOT EXISTS t3_session_plans (
                plan_id TEXT PRIMARY KEY,
                workspace_id TEXT DEFAULT 'default',
                user_name TEXT DEFAULT 'user',
                prompt TEXT NOT NULL,
                mode TEXT DEFAULT 'live',
                status TEXT NOT NULL,
                cards_json TEXT NOT NULL,
                refiner_report_json TEXT,
                feedback_history_json TEXT,
                project_name TEXT,
                workspace_path TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            )
        """)
        conn.commit()
        conn.close()
        logger.info(f"Initialized dedicated T3 SQLite database at {T3_DB_PATH} (Routa API: {ROUTA_API_URL})")
    except Exception as e:
        logger.error(f"Failed to initialize T3 SQLite database: {e}")

init_db()

# Pydantic Schemas
# Pydantic Schemas
class T3ExecutionRequest(BaseModel):
    prompt: str = Field(..., description="User prompt or task description")
    user_name: Optional[str] = Field(default="user", description="Requesting username")
    workspace_id: Optional[str] = Field(default="default", description="Routa workspace ID")
    framework: Optional[str] = Field(default="hermes", description="Target agentic framework (e.g., hermes)")
    history: Optional[List[Dict[str, Any]]] = Field(default_factory=list, description="Chat history context")
    max_retries: Optional[int] = Field(default=3, ge=1, le=10, description="Maximum guardrails refinement iterations")
    project_name: Optional[str] = Field(default=None, description="Active chat session Vaultwarden project folder name")
    project_id: Optional[str] = Field(default=None, description="Active chat session Vaultwarden project ID")
    mode: Optional[str] = Field(default="live", description="Privacy/visibility mode: 'live' (privacy-obfuscated) or 'debug' (developer visibility)")
    workspace_path: Optional[str] = Field(default=None, description="Optional isolated per-user workspace directory path")
    trigger_source: Optional[str] = Field(default="tier3_request", description="Originating trigger per core.png: 'tier3_request' or 'security_trigger'")
    security_callback_url: Optional[str] = Field(default=None, description="Optional callback URL for Security Trigger result return")
    finding_id: Optional[str] = Field(default=None, description="Optional security finding ID when trigger_source='security_trigger'")
    required_capabilities: Optional[List[str]] = Field(default=None, description="Optional explicit list of required skills/tools/agents to verify before execution")
    ephemeral: bool = Field(default=False, description="Strict zero-retention mode (Paid PQ bridge): skip all t3_gateway.db and Routa Kanban writes, disable server Vaultwarden access, and suppress prompt/output logging.")
    specialist_id: Optional[str] = Field(default=None, description="Optional explicit Routa specialist / Hermes profile ID (e.g., mustapha, jacques, nefertiti, andor, cleo)")
    approved_cards: Optional[List[Dict[str, Any]]] = Field(default=None, description="Optional pre-approved atomic Kanban cards from Coordinator/Session planning mode")
    plan_id: Optional[str] = Field(default=None, description="Optional approved session plan ID")


class T3PlanRequest(BaseModel):
    prompt: str = Field(..., description="User prompt or complex specification to decompose in Coordinator/Session mode")
    user_name: Optional[str] = Field(default="user")
    workspace_id: Optional[str] = Field(default="default")
    mode: Optional[str] = Field(default="debug", description="Plan visibility mode ('debug' for chat review or 'live')")
    history: Optional[List[Dict[str, Any]]] = Field(default_factory=list)
    project_name: Optional[str] = Field(default=None)
    workspace_path: Optional[str] = Field(default=None)
    specialist_id: Optional[str] = Field(default=None)
    use_llm: bool = Field(default=False, description="Use Coordinator LLM decomposition when true; falls back deterministically")
    ephemeral: bool = Field(default=False)


class T3PlanFeedbackRequest(BaseModel):
    message: str = Field(..., description="Natural-language feedback, revision instruction, approval, or cancellation")
    user_name: Optional[str] = Field(default="user")
    auto_execute: bool = Field(default=False, description="If true and feedback is natural-language approval, immediately materialize Kanban cards and execute")


class T3PlanApproveRequest(BaseModel):
    user_name: Optional[str] = Field(default="user")
    framework: Optional[str] = Field(default="hermes")
    max_retries: Optional[int] = Field(default=3, ge=1, le=10)
    mode: Optional[str] = Field(default=None)
    history: Optional[List[Dict[str, Any]]] = Field(default_factory=list)
    execute: bool = Field(default=True, description="Execute approved cards immediately after materializing Kanban cards")


class T3ExecutionResponse(BaseModel):
    task_id: str
    workspace_id: Optional[str] = None
    status: str
    framework: str
    final_response: str
    guardrails_status: str
    iterations: int
    execution_time_ms: float
    mode: str = "live"
    ephemeral: bool = False
    trigger_source: str = "tier3_request"
    plan_steps: Optional[List[Dict[str, Any]]] = None
    capabilities_verified: Optional[bool] = True
    dev_loop_invoked: bool = False
    dev_loop_result: Optional[Dict[str, Any]] = None
    security_callback_delivered: Optional[bool] = None
    discovered_capabilities: Optional[Dict[str, Any]] = None
    classified_summary: Optional[Dict[str, Any]] = None
    retrieval_diagnostics: Optional[Dict[str, Any]] = None
    task_workspace: Optional[str] = None
    deliverables: Optional[List[Dict[str, Any]]] = None
    delivery_package: Optional[Dict[str, Any]] = None
    specialists_invoked: Optional[List[str]] = None
    hermes_profiles_invoked: Optional[List[str]] = None
    step_results: Optional[List[Dict[str, Any]]] = None


_SKIP_DELIVERABLE_DIRS = {"__pycache__", "node_modules", ".git", ".venv", "venv", "target"}
_SKIP_DELIVERABLE_SUFFIXES = (".tmp", ".swp", ".pyc")
_MAX_DELIVERABLE_FILES = 64


def compute_task_workspace(workspace_path: Optional[str], task_id: Optional[str]) -> Optional[str]:
    """Compute the isolated per-task directory `<workspace_path>/t3-<task_id[:12]>`."""
    if not workspace_path or not str(workspace_path).strip():
        return None
    base_ws = str(workspace_path).strip()
    if task_id and str(task_id).strip():
        safe_tid = re.sub(r"[^a-zA-Z0-9_-]", "", str(task_id))[:12]
        if safe_tid:
            return os.path.join(base_ws, f"t3-{safe_tid}")
    return base_ws


def _guess_deliverable_mime(filename: str) -> str:
    import mimetypes
    ext = os.path.splitext(filename)[1].lower()
    overrides = {
        ".md": "text/markdown",
        ".markdown": "text/markdown",
        ".csv": "text/csv",
        ".json": "application/json",
        ".pdf": "application/pdf",
        ".zip": "application/zip",
        ".yaml": "application/x-yaml",
        ".yml": "application/x-yaml",
        ".py": "text/x-python",
        ".docx": "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ".xlsx": "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ".pptx": "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    }
    if ext in overrides:
        return overrides[ext]
    guessed, _ = mimetypes.guess_type(filename)
    return guessed or "application/octet-stream"


def collect_task_deliverables(task_workspace: Optional[str]) -> List[Dict[str, Any]]:
    """Scan `<workspace_path>/t3-<task_id[:12]>` for real generated deliverable files.

    Enforces strict directory confinement (rejects symlinks and paths outside `task_workspace`)
    and skips hidden/temporary/cache files.
    """
    if not task_workspace or not os.path.isdir(task_workspace):
        return []

    canon_root = os.path.realpath(task_workspace)
    deliverables: List[Dict[str, Any]] = []

    for root, dirs, files in os.walk(canon_root, followlinks=False):
        dirs[:] = sorted(
            d for d in dirs
            if not d.startswith(".")
            and d not in _SKIP_DELIVERABLE_DIRS
            and not os.path.islink(os.path.join(root, d))
        )
        for fname in sorted(files):
            if len(deliverables) >= _MAX_DELIVERABLE_FILES:
                break
            if fname.startswith(".") or fname.endswith(_SKIP_DELIVERABLE_SUFFIXES):
                continue
            full_path = os.path.join(root, fname)
            if os.path.islink(full_path):
                continue
            canon_file = os.path.realpath(full_path)
            if not (canon_file == canon_root or canon_file.startswith(canon_root + os.sep)):
                continue
            if not os.path.isfile(canon_file):
                continue
            try:
                size_bytes = os.path.getsize(canon_file)
            except OSError:
                continue
            rel_name = os.path.relpath(canon_file, canon_root).replace(os.sep, "/")
            deliverables.append({
                "name": rel_name,
                "file_type": _guess_deliverable_mime(rel_name),
                "local_path": canon_file,
                "size_bytes": size_bytes,
                "description": f"Generated deliverable ({size_bytes} bytes)",
            })
        if len(deliverables) >= _MAX_DELIVERABLE_FILES:
            break

    deliverables.sort(key=lambda d: d["name"])
    return deliverables


def _sanitize_delivery_items(deliverables: List[Dict[str, Any]]) -> List[Dict[str, Any]]:
    items: List[Dict[str, Any]] = []
    for d in deliverables or []:
        if not isinstance(d, dict):
            continue
        items.append({
            "name": d.get("name"),
            "file_type": d.get("file_type"),
            "size_bytes": d.get("size_bytes"),
            "description": d.get("description"),
        })
    return items


def build_delivery_package(
    deliverables: List[Dict[str, Any]],
    authorized_recipients: Optional[List[str]] = None,
    task_id: Optional[str] = None,
) -> Dict[str, Any]:
    """Package completed outputs for authorized recipients without leaking local paths."""
    recipients = [r.strip() for r in (authorized_recipients or []) if isinstance(r, str) and r.strip()]
    items = _sanitize_delivery_items(deliverables)
    if not items:
        status = "no_deliverables"
        reason = "No completed output artifacts available to package."
    elif not recipients:
        status = "blocked_no_authorized_recipients"
        reason = "Deliverables packaged but no authorized recipients were specified."
    else:
        status = "ready_for_delivery"
        reason = "Deliverables packaged for authorized recipients."

    return {
        "task_id": task_id,
        "status": status,
        "reason": reason,
        "authorized_recipients": recipients,
        "deliverable_count": len(items),
        "deliverables": items,
        "packaged_at": datetime.now(timezone.utc).isoformat(),
    }

# Helper Functions & Kanban Task Management Engine (via Routa HTTP API)
async def resolve_routa_board_id(workspace_id: str) -> Optional[str]:
    """Resolve the target Kanban board ID through Routa's HTTP API (cached per workspace)."""
    if ROUTA_BOARD_ID:
        return ROUTA_BOARD_ID
    if workspace_id in _board_id_cache:
        return _board_id_cache[workspace_id]

    try:
        async with httpx.AsyncClient(timeout=10.0) as client:
            resp = await client.get(
                f"{ROUTA_API_URL}/api/kanban/boards",
                params={"workspaceId": workspace_id},
            )
            if resp.status_code == 200:
                boards = resp.json().get("boards") or []
                default_board = next((b for b in boards if b.get("isDefault")), None) or (boards[0] if boards else None)
                if default_board and default_board.get("id"):
                    board_id = default_board["id"]
                    # Ensure Routa's built-in ACP column automations are disabled on T3-managed boards
                    # so rogue `opencode acp` lane agents don't fight Hermes/t3_gateway over cards.
                    raw_cols = default_board.get("columns") or []
                    needs_patch = False
                    patched_cols = []
                    for col in raw_cols:
                        cc = dict(col)
                        auto = cc.get("automation")
                        if isinstance(auto, dict):
                            auto_copy = dict(auto)
                            if auto_copy.get("enabled"):
                                auto_copy["enabled"] = False
                                needs_patch = True
                            if auto_copy.get("deliveryRules"):
                                auto_copy.pop("deliveryRules", None)
                                needs_patch = True
                            cc["automation"] = auto_copy
                        patched_cols.append(cc)
                    if needs_patch:
                        try:
                            pr = await client.patch(
                                f"{ROUTA_API_URL}/api/kanban/boards/{board_id}",
                                json={"columns": patched_cols},
                            )
                            if pr.status_code == 200:
                                logger.info(f"Disabled Routa ACP lane automation on T3 board {board_id} (workspace={workspace_id}).")
                        except Exception as pe:
                            logger.debug(f"Could not disable lane automation on board {board_id}: {pe}")
                    _board_id_cache[workspace_id] = board_id
                    return board_id
            else:
                logger.warning(f"Routa GET /api/kanban/boards returned {resp.status_code}: {resp.text[:200]}")
    except Exception as e:
        logger.warning(f"Could not resolve Routa board ID via API ({ROUTA_API_URL}): {e}")
    return None


async def _routa_rpc(
    client: httpx.AsyncClient,
    method: str,
    params: Dict[str, Any],
) -> Optional[Dict[str, Any]]:
    """Invoke a Routa JSON-RPC method on POST /api/rpc (single-writer, SSE-enabled, respects automation.enabled)."""
    payload = {
        "jsonrpc": "2.0",
        "id": str(uuid.uuid4()),
        "method": method,
        "params": params,
    }
    try:
        resp = await client.post(f"{ROUTA_API_URL}/api/rpc", json=payload)
        if resp.status_code != 200:
            logger.warning(f"Routa RPC {method} HTTP {resp.status_code}: {resp.text[:300]}")
            return None
        body = resp.json()
        if "error" in body and body["error"]:
            logger.warning(f"Routa RPC {method} returned error: {body['error']}")
            return None
        return body.get("result")
    except Exception as e:
        logger.warning(f"Routa RPC {method} request error: {e}")
        return None


async def routa_create_card(
    client: httpx.AsyncClient,
    workspace_id: str,
    board_id: Optional[str],
    column_id: str,
    title: str,
    objective: str,
    position: int = 0,
    parallel_group: Optional[str] = None,
    labels: Optional[List[str]] = None,
    scope: Optional[str] = None,
    acceptance_criteria: Optional[List[str]] = None,
    verification_commands: Optional[List[str]] = None,
) -> Optional[str]:
    """Create a Kanban card via Routa's POST /api/rpc (kanban.createCard) and populate native INVEST fields."""
    eff_labels = list(labels or [])
    if parallel_group and f"task:{parallel_group}" not in eff_labels:
        eff_labels.append(f"task:{parallel_group}")
    params: Dict[str, Any] = {
        "workspaceId": workspace_id,
        "columnId": column_id,
        "title": title,
        "description": objective,
    }
    if board_id:
        params["boardId"] = board_id
    if eff_labels:
        params["labels"] = eff_labels

    result = await _routa_rpc(client, "kanban.createCard", params)
    if result and isinstance(result.get("card"), dict):
        card_id = result["card"].get("id")
        if card_id and (scope or acceptance_criteria or verification_commands):
            patch_body: Dict[str, Any] = {}
            if scope:
                patch_body["scope"] = scope
            if acceptance_criteria:
                patch_body["acceptanceCriteria"] = list(acceptance_criteria)
            if verification_commands:
                patch_body["verificationCommands"] = list(verification_commands)
            try:
                await client.patch(f"{ROUTA_API_URL}/api/tasks/{card_id}", json=patch_body)
            except Exception as pe:
                logger.debug(f"Optional INVEST field patch skipped for card {card_id}: {pe}")
        return card_id
    return None


async def routa_update_card(
    card_id: Optional[str],
    column_id: Optional[str] = None,
    status: Optional[str] = None,
    comment: Optional[str] = None,
) -> bool:
    """Move and/or comment on a Kanban card via Routa's POST /api/rpc (kanban.moveCard / kanban.updateCard)."""
    if not card_id:
        return False

    ok = True
    try:
        async with httpx.AsyncClient(timeout=10.0) as client:
            if column_id is not None:
                res = await _routa_rpc(client, "kanban.moveCard", {
                    "cardId": card_id,
                    "targetColumnId": column_id,
                })
                ok = ok and (res is not None)
            if comment is not None:
                res = await _routa_rpc(client, "kanban.updateCard", {
                    "cardId": card_id,
                    "comment": comment,
                })
                ok = ok and (res is not None)
    except Exception as e:
        logger.warning(f"Routa RPC card update error for {card_id}: {e}")
        return False
    return ok


def decompose_goal_into_execution_steps(
    prompt: str,
    is_live: bool,
    explicit_specialist: Optional[str] = None,
) -> List[Dict[str, Any]]:
    """
    Decompose a Tier 3 goal into atomic Kanban cards (one per independent module,
    service, or user flow) with assigned Hive specialists (Mustapha, Jacques,
    Nefertiti, Andor, Cleo), acceptance criteria (<=5), and verification commands.
    Never collapses work into 3 generic phase cards.
    Enforces Live Mode obfuscation when is_live=True and full visibility when is_live=False.
    """
    return decompose_goal_atomic(
        prompt=prompt,
        is_live=is_live,
        explicit_specialist=explicit_specialist,
    )


async def discover_routa_specialists() -> Dict[str, Dict[str, Any]]:
    """Fetch live specialists from Routa (:3210/api/specialists) and merge with local YAML definitions."""
    live_specs: List[Dict[str, Any]] = []
    try:
        async with httpx.AsyncClient(timeout=4.0) as client:
            resp = await client.get(f"{ROUTA_API_URL}/api/specialists")
            if resp.status_code == 200:
                data = resp.json()
                if isinstance(data, dict) and isinstance(data.get("specialists"), list):
                    live_specs = data["specialists"]
    except Exception as exc:
        logger.debug(f"Live Routa /api/specialists fetch skipped: {exc}")
    return get_hive_specialist_catalog(live_specialists=live_specs)


def _format_card_objective_with_contract(card: Dict[str, Any], is_live: bool) -> str:
    """Attach specialist, acceptance criteria, and verification command to a Kanban card objective."""
    base = str(card.get("objective") or "").strip()
    if is_live:
        return base
    parts = [base] if base else []
    spec_label = f"{card.get('specialist_name') or card.get('specialist_id') or 'Cleo'} (profile: {card.get('hermes_profile') or card.get('specialist_id') or 'cleo'})"
    parts.append(f"Specialist: {spec_label}")
    criteria = card.get("acceptance_criteria") or []
    if criteria:
        parts.append("Acceptance Criteria:\n" + "\n".join(f"- {c}" for c in criteria))
    if card.get("verification_command"):
        parts.append(f"Verification: {card['verification_command']}")
    return "\n\n".join(parts)


async def breakdown_and_record_kanban_cards(
    task_id: str,
    prompt: str,
    workspace_id: str,
    mode: str = "live",
    approved_cards: Optional[List[Dict[str, Any]]] = None,
    explicit_specialist: Optional[str] = None,
) -> tuple[List[Dict[str, Any]], Dict[str, Optional[str]]]:
    """
    Routa Planning & Atomic Task Breakdown Layer:
    Creates ONE atomic Kanban card per independent module, service, or user flow
    (never collapsing work into 3 generic phase cards), validated by Backlog Refiner
    and assigned to a Hive specialist + paired Hermes profile.
    """
    is_live = (mode.lower() != "debug")
    labels = ["t3", "live" if is_live else "debug"]
    catalog = await discover_routa_specialists()

    if approved_cards:
        exec_substeps, _ = enforce_backlog_refiner_rules(approved_cards, is_live=is_live, catalog=catalog)
    else:
        exec_substeps = decompose_goal_atomic(
            prompt=prompt,
            is_live=is_live,
            catalog=catalog,
            explicit_specialist=explicit_specialist,
        )

    steps: List[Dict[str, Any]] = []
    for idx, sub in enumerate(exec_substeps):
        key = sub.get("step_key") or ("s2" if idx == 0 else f"s2_{idx + 1}")
        spec_id = sub.get("specialist_id") or "cleo"
        profile = sub.get("hermes_profile") or spec_id
        steps.append({
            "step_key": key,
            "step_id": f"{task_id}-{key}",
            "title": sub["title"],
            "objective": sub["objective"],
            "column_id": "todo",
            "status": "PENDING",
            "stage": sub.get("stage", "Execution"),
            "module": sub.get("module", f"task-{idx + 1}"),
            "specialist_id": spec_id,
            "specialist_name": sub.get("specialist_name") or spec_id.title(),
            "hermes_profile": profile,
            "acceptance_criteria": list(sub.get("acceptance_criteria") or []),
            "verification_command": sub.get("verification_command") or "",
            "depends_on": list(sub.get("depends_on") or []),
        })

    card_ids: Dict[str, Optional[str]] = {"main": None}
    for s in steps:
        card_ids[s["step_key"]] = None
    board_id = await resolve_routa_board_id(workspace_id)

    main_title = ("[Live Mode] Delegated Task Execution" if is_live else (prompt[:80].strip() + ("..." if len(prompt.strip()) > 80 else "")))
    main_obj = ("Task executed under Live Privacy Mode with data obfuscation enabled." if is_live else prompt)

    try:
        async with httpx.AsyncClient(timeout=10.0) as client:
            if len(steps) > 1:
                main_card_id = await routa_create_card(
                    client=client,
                    workspace_id=workspace_id,
                    board_id=board_id,
                    column_id="dev",
                    title=main_title,
                    objective=main_obj,
                    position=0,
                    parallel_group=task_id,
                    labels=labels + ["epic"],
                )
                card_ids["main"] = main_card_id

            for idx, s in enumerate(steps):
                card_labels = labels + [
                    s["stage"].lower(),
                    f"specialist:{s['specialist_id']}",
                    f"profile:{s['hermes_profile']}",
                ]
                created_id = await routa_create_card(
                    client=client,
                    workspace_id=workspace_id,
                    board_id=board_id,
                    column_id=s["column_id"],
                    title=s["title"],
                    objective=_format_card_objective_with_contract(s, is_live=is_live),
                    position=idx + 1,
                    parallel_group=task_id,
                    labels=card_labels,
                    scope=s["objective"] if not is_live else f"Scoped atomic module: {s.get('module', 'task')}",
                    acceptance_criteria=s.get("acceptance_criteria") or None,
                    verification_commands=[s["verification_command"]] if s.get("verification_command") else None,
                )
                card_ids[s["step_key"]] = created_id
                if created_id:
                    s["card_id"] = created_id
                    if len(steps) == 1 and not card_ids.get("main"):
                        card_ids["main"] = created_id
    except Exception as e:
        logger.warning(f"Failed to create atomic Kanban breakdown via Routa API for {task_id}: {e}")

    return steps, card_ids


async def update_kanban_step_status(card_id: Optional[str], column_id: str, status: str, comment: str = None):
    await routa_update_card(card_id=card_id, column_id=column_id, status=status, comment=comment)


async def update_kanban_main_card(card_id: Optional[str], status: str, error: Optional[str] = None):
    if not card_id:
        return
    if status == "COMPLETED":
        col_id = "done"
        k_status = "COMPLETED"
    elif error or status == "FAILED":
        col_id = "blocked"
        k_status = "FAILED"
    else:
        col_id = "dev"
        k_status = "IN_PROGRESS"
    await routa_update_card(card_id=card_id, column_id=col_id, status=k_status, comment=error)


async def record_task_in_db(
    task_id: str,
    prompt: str,
    user_name: str,
    framework: str,
    workspace_id: str,
    status: str,
    max_retries: int,
    mode: str = "live",
    approved_cards: Optional[List[Dict[str, Any]]] = None,
    explicit_specialist: Optional[str] = None,
) -> tuple[List[Dict[str, Any]], Dict[str, Optional[str]]]:
    # Mirror task & atomic subtasks into Routa's Kanban board via HTTP API (never touch routa.db)
    steps, card_ids = await breakdown_and_record_kanban_cards(
        task_id,
        prompt,
        workspace_id,
        mode,
        approved_cards=approved_cards,
        explicit_specialist=explicit_specialist,
    )

    now = datetime.now(timezone.utc).isoformat()
    try:
        conn = _open_t3_db()
        cursor = conn.cursor()
        cursor.execute("""
            INSERT OR REPLACE INTO t3_delegated_tasks 
            (task_id, workspace_id, prompt, user_name, framework, status, current_iteration, max_retries, kanban_cards_json, created_at, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, 1, ?, ?, ?, ?)
        """, (task_id, workspace_id, prompt, user_name, framework, status, max_retries, json.dumps(card_ids), now, now))
        conn.commit()
        conn.close()
    except Exception as e:
        logger.error(f"Error persisting task {task_id} in T3 SQLite: {e}")

    return steps, card_ids


async def update_task_in_db(
    task_id: str,
    status: str,
    iteration: int,
    hermes_output: str = None,
    guardrails_status: str = None,
    final_response: str = None,
    error: str = None,
    main_card_id: Optional[str] = None,
    retrieval_diagnostics: Optional[Dict[str, Any]] = None,
):
    now = datetime.now(timezone.utc).isoformat()
    diag_json = json.dumps(retrieval_diagnostics) if retrieval_diagnostics is not None else None
    try:
        conn = _open_t3_db()
        cursor = conn.cursor()
        cursor.execute("""
            UPDATE t3_delegated_tasks
            SET status = ?, current_iteration = ?, hermes_output = COALESCE(?, hermes_output),
                guardrails_status = COALESCE(?, guardrails_status), final_response = COALESCE(?, final_response),
                error_message = COALESCE(?, error_message),
                retrieval_diagnostics_json = COALESCE(?, retrieval_diagnostics_json),
                updated_at = ?
            WHERE task_id = ?
        """, (status, iteration, hermes_output, guardrails_status, final_response, error, diag_json, now, task_id))
        conn.commit()
        conn.close()
    except Exception as e:
        logger.error(f"Error updating task {task_id} in T3 SQLite: {e}")

    # Mirror main card status updates via Routa HTTP API
    if main_card_id:
        await update_kanban_main_card(main_card_id, status=status, error=error)

_STOPWORDS = {
    "the", "and", "for", "with", "that", "this", "from", "into", "your", "our",
    "can", "you", "please", "need", "want", "have", "about", "what", "when",
    "where", "which", "would", "could", "should", "make", "using", "check",
}


def _tokenize(text: str) -> set[str]:
    if not text:
        return set()
    tokens = set(re.findall(r"[a-z0-9][a-z0-9_-]{2,}", text.lower()))
    return {t for t in tokens if t not in _STOPWORDS}


_hermes_toolsets_cache: Dict[str, Any] = {"ts": 0.0, "data": None}
_hermes_skills_cache: Dict[str, Any] = {"ts": 0.0, "data": None}
_hermes_profiles_cache: Dict[str, Any] = {"ts": 0.0, "data": None}
HERMES_TOOLSETS_CACHE_TTL_SEC = float(os.environ.get("HERMES_TOOLSETS_CACHE_TTL_SEC", "60"))


async def discover_hermes_capabilities(force_refresh: bool = False) -> Dict[str, Any]:
    """
    Query Hermes (:8642) live capability endpoints:
    - /health/detailed (gateway state, version, busy status — 8s timeout)
    - /v1/skills       (active SKILL.md definitions from HERMES_HOME/skills — 8s timeout + 60s cache)
    - /v1/toolsets     (enabled/configured toolsets and tool names — 12s timeout + 60s cache)
    - /v1/profiles     (named Hermes profiles & configured toolsets — 8s timeout + 60s cache)
    - /v1/capabilities (runtime feature flags & endpoints — 8s timeout)
    """
    headers = {"Authorization": f"Bearer {HERMES_API_KEY}"}
    result: Dict[str, Any] = {
        "reachable": False,
        "base_url": HERMES_BASE_URL,
        "version": None,
        "gateway_state": "unreachable",
        "gateway_busy": False,
        "active_agents": 0,
        "skills": [],
        "skills_count": 0,
        "toolsets": [],
        "enabled_toolsets": [],
        "tools": [],
        "profiles": [],
        "features": {},
    }

    async def _fetch(client: httpx.AsyncClient, path: str, timeout: float = 8.0) -> Optional[Dict[str, Any]]:
        try:
            r = await client.get(f"{HERMES_BASE_URL}{path}", headers=headers, timeout=timeout)
            if r.status_code == 200:
                return r.json()
        except Exception as e:
            logger.debug(f"Hermes capability probe {path} failed: {e}")
        return None

    now_ts = datetime.now(timezone.utc).timestamp()
    use_cached_toolsets = (
        not force_refresh
        and _hermes_toolsets_cache["data"] is not None
        and (now_ts - _hermes_toolsets_cache["ts"]) < HERMES_TOOLSETS_CACHE_TTL_SEC
    )
    use_cached_skills = (
        not force_refresh
        and _hermes_skills_cache["data"] is not None
        and (now_ts - _hermes_skills_cache["ts"]) < HERMES_TOOLSETS_CACHE_TTL_SEC
    )
    use_cached_profiles = (
        not force_refresh
        and _hermes_profiles_cache["data"] is not None
        and (now_ts - _hermes_profiles_cache["ts"]) < HERMES_TOOLSETS_CACHE_TTL_SEC
    )

    async with httpx.AsyncClient(timeout=15.0) as client:
        tasks = [
            _fetch(client, "/health/detailed", 8.0),
            _fetch(client, "/v1/capabilities", 8.0),
        ]
        if not use_cached_skills:
            tasks.append(_fetch(client, "/v1/skills", 8.0))
        if not use_cached_toolsets:
            tasks.append(_fetch(client, "/v1/toolsets", 12.0))
        if not use_cached_profiles:
            tasks.append(_fetch(client, "/v1/profiles", 8.0))

        responses = await asyncio.gather(*tasks)
        health = responses[0]
        caps_resp = responses[1]
        idx = 2
        if use_cached_skills:
            skills_resp = _hermes_skills_cache["data"]
        else:
            skills_resp = responses[idx]
            idx += 1
            if isinstance(skills_resp, dict):
                _hermes_skills_cache["data"] = skills_resp
                _hermes_skills_cache["ts"] = now_ts
        if use_cached_toolsets:
            toolsets_resp = _hermes_toolsets_cache["data"]
        else:
            toolsets_resp = responses[idx]
            idx += 1
            if isinstance(toolsets_resp, dict):
                _hermes_toolsets_cache["data"] = toolsets_resp
                _hermes_toolsets_cache["ts"] = now_ts
        if use_cached_profiles:
            profiles_resp = _hermes_profiles_cache["data"]
        else:
            profiles_resp = responses[idx]
            if isinstance(profiles_resp, dict):
                _hermes_profiles_cache["data"] = profiles_resp
                _hermes_profiles_cache["ts"] = now_ts

    # Also treat Hermes as reachable if /v1/toolsets or /v1/skills responded even if /health/detailed was briefly slow
    if isinstance(health, dict) and health.get("status") == "ok":
        result["reachable"] = True
        result["version"] = health.get("version")
        result["gateway_state"] = health.get("gateway_state", "running")
        result["gateway_busy"] = bool(health.get("gateway_busy", False))
        result["active_agents"] = int(health.get("active_agents", 0))
    elif isinstance(skills_resp, dict) or isinstance(toolsets_resp, dict) or isinstance(caps_resp, dict):
        result["reachable"] = True
        result["gateway_state"] = "running"

    if isinstance(skills_resp, dict):
        skills = [
            {
                "name": s.get("name", ""),
                "category": s.get("category", ""),
                "description": s.get("description", ""),
            }
            for s in (skills_resp.get("data") or [])
            if isinstance(s, dict) and s.get("name")
        ]
        result["skills"] = skills
        result["skills_count"] = len(skills)

    if isinstance(toolsets_resp, dict):
        toolsets = []
        enabled_names = []
        all_tools: List[str] = []
        for ts in (toolsets_resp.get("data") or []):
            if not isinstance(ts, dict):
                continue
            enabled = bool(ts.get("enabled")) and bool(ts.get("configured", True))
            tools_list = [str(t) for t in (ts.get("tools") or [])]
            toolsets.append({
                "name": ts.get("name", ""),
                "description": ts.get("description", ""),
                "enabled": bool(ts.get("enabled")),
                "configured": bool(ts.get("configured", True)),
                "tools": tools_list,
            })
            if enabled:
                enabled_names.append(ts.get("name", ""))
                all_tools.extend(tools_list)
        result["toolsets"] = toolsets
        result["enabled_toolsets"] = enabled_names
        result["tools"] = sorted(set(all_tools))

    if isinstance(profiles_resp, dict):
        result["profiles"] = [
            {
                "name": p.get("name", ""),
                "is_default": bool(p.get("is_default", False)),
                "enabled_toolsets": list(p.get("enabled_toolsets") or []),
                "tools_configured": bool(p.get("tools_configured", False)),
                "hive_profile": p.get("hive_profile") or {},
            }
            for p in (profiles_resp.get("data") or [])
            if isinstance(p, dict) and p.get("name")
        ]

    if isinstance(caps_resp, dict):
        result["features"] = caps_resp.get("features") or {}

    return result


async def discover_a2a_agents() -> List[Dict[str, Any]]:
    """
    Probe the Go A2A v2.0 agent mesh over mTLS:
    - GET /.well-known/agent-card.json (AgentCard name, description, skills, capabilities)
    - GET /health (or /redundancy/status for Coordinator)
    """
    async def _probe_agent(client: httpx.AsyncClient, agent_id: str, base_url: str) -> Dict[str, Any]:
        info: Dict[str, Any] = {
            "id": agent_id,
            "url": base_url,
            "name": agent_id,
            "description": "",
            "reachable": False,
            "healthy": False,
            "status": "unreachable",
            "skills": [],
            "capabilities": {},
        }
        try:
            card_task = client.get(f"{base_url}/.well-known/agent-card.json")
            health_path = "/redundancy/status" if agent_id == "coordinator" else "/health"
            health_task = client.get(f"{base_url}{health_path}")
            card_resp, health_resp = await asyncio.gather(card_task, health_task, return_exceptions=True)

            if isinstance(card_resp, httpx.Response) and card_resp.status_code == 200:
                card = card_resp.json()
                info["reachable"] = True
                info["name"] = card.get("name") or agent_id
                info["description"] = card.get("description") or ""
                info["capabilities"] = card.get("capabilities") or {}
                info["skills"] = [
                    {
                        "id": sk.get("id", ""),
                        "name": sk.get("name", ""),
                        "description": sk.get("description", ""),
                        "tags": sk.get("tags") or [],
                    }
                    for sk in (card.get("skills") or [])
                    if isinstance(sk, dict)
                ]

            if isinstance(health_resp, httpx.Response):
                info["reachable"] = True
                if health_resp.status_code == 200:
                    hdata = health_resp.json()
                    if agent_id == "coordinator":
                        info["healthy"] = not bool(hdata.get("hive_paused", False))
                        info["status"] = "paused" if hdata.get("hive_paused") else "healthy"
                    else:
                        st = str(hdata.get("status", "healthy")).lower()
                        missed = hdata.get("missed_vulnerabilities") or []
                        info["healthy"] = (st == "healthy" and len(missed) == 0)
                        info["status"] = st
                else:
                    info["healthy"] = False
                    info["status"] = f"http_{health_resp.status_code}"
        except Exception as e:
            logger.debug(f"A2A probe failed for {agent_id} ({base_url}): {e}")
        return info

    async with _agents_mtls_client(timeout=3.0) as client:
        probes = [_probe_agent(client, aid, url) for aid, url in A2A_AGENT_ENDPOINTS.items()]
        return list(await asyncio.gather(*probes))


def match_task_capabilities(
    prompt: Optional[str],
    hermes_caps: Dict[str, Any],
    a2a_agents: List[Dict[str, Any]],
) -> Dict[str, Any]:
    """Match a task prompt against live Hermes skills/tools and Go A2A Agent Cards."""
    prompt_tokens = _tokenize(prompt or "")
    matched_skills: List[str] = []
    matched_toolsets: List[str] = []
    matched_agents: List[Dict[str, Any]] = []

    if not prompt_tokens:
        return {
            "matched_skills": matched_skills,
            "matched_toolsets": matched_toolsets,
            "matched_agents": matched_agents,
        }

    for sk in hermes_caps.get("skills") or []:
        sk_tokens = _tokenize(f"{sk.get('name', '')} {sk.get('category', '')} {sk.get('description', '')}")
        if prompt_tokens & sk_tokens:
            matched_skills.append(sk["name"])

    for ts in hermes_caps.get("toolsets") or []:
        if not (ts.get("enabled") and ts.get("configured", True)):
            continue
        ts_tokens = _tokenize(f"{ts.get('name', '')} {ts.get('description', '')} {' '.join(ts.get('tools') or [])}")
        if prompt_tokens & ts_tokens:
            matched_toolsets.append(ts["name"])

    for ag in a2a_agents:
        skills_text = " ".join(
            f"{s.get('id', '')} {s.get('name', '')} {s.get('description', '')} {' '.join(s.get('tags') or [])}"
            for s in (ag.get("skills") or [])
        )
        ag_tokens = _tokenize(f"{ag.get('id', '')} {ag.get('name', '')} {ag.get('description', '')} {skills_text}")
        overlap = sorted(prompt_tokens & ag_tokens)
        if overlap:
            matched_agents.append({
                "id": ag["id"],
                "name": ag["name"],
                "healthy": ag["healthy"],
                "matched_terms": overlap[:6],
            })

    return {
        "matched_skills": matched_skills,
        "matched_toolsets": matched_toolsets,
        "matched_agents": matched_agents,
    }


def format_capabilities_prompt_summary(caps: Dict[str, Any]) -> str:
    """Build a concise capability awareness snippet for Hermes system prompt."""
    hermes = caps.get("hermes") or {}
    a2a_agents = caps.get("a2a_agents") or []
    skill_names = [s["name"] for s in (hermes.get("skills") or []) if s.get("name")]
    enabled_ts = hermes.get("enabled_toolsets") or []
    online_a2a = [f"{a['name']} ({a['id']}, skills={len(a.get('skills') or [])})" for a in a2a_agents if a.get("healthy")]

    lines = [
        "LIVE ROUTA DISCOVERED CAPABILITIES:",
        f"- Hermes Skills ({len(skill_names)}): {', '.join(skill_names) if skill_names else 'none'}",
        f"- Hermes Enabled Toolsets ({len(enabled_ts)}): {', '.join(enabled_ts) if enabled_ts else 'none'}",
        f"- Healthy Go A2A Mesh Agents ({len(online_a2a)}/{len(a2a_agents)}): {', '.join(online_a2a) if online_a2a else 'none'}",
    ]
    matches = caps.get("task_matches") or {}
    if matches.get("matched_skills"):
        lines.append(f"- Task-Matched Hermes Skills: {', '.join(matches['matched_skills'])}")
    if matches.get("matched_agents"):
        agent_labels = [f"{m['name']} ({'healthy' if m['healthy'] else 'UNHEALTHY'})" for m in matches["matched_agents"]]
        lines.append(f"- Task-Matched A2A Agents: {', '.join(agent_labels)}")
    if caps.get("inferred_capabilities"):
        lines.append(f"- Inferred Task Capabilities: {', '.join(caps['inferred_capabilities'])}")
    return "\n".join(lines)


_GENERIC_TOOL_WORDS = {
    "my", "this", "that", "your", "our", "the", "some", "any", "new", "custom",
    "best", "good", "right", "proper", "appropriate", "built-in", "builtin",
    "default", "existing", "available", "standard", "native", "external",
    "internal", "python", "bash", "shell", "cli", "web", "file", "text",
    "code", "data", "ai", "llm", "agent", "model", "system", "local", "remote",
    "vault", "vaultwarden", "hermes", "routa", "security", "research",
    "infrastructure", "coordinator", "coder", "simple", "quick", "basic",
}

_INLINE_CAPABILITY_RE = re.compile(r"\b(skill|tool|specialist):([a-z0-9][a-z0-9_-]{1,40})\b", re.IGNORECASE)
_NAMED_TOOL_PHRASE_RE = re.compile(
    r"\b(?:use|using|with|via|run|invoke|call|require|requires|need|needs)\s+"
    r"(?:the\s+|a\s+|an\s+)?([a-z0-9][a-z0-9_-]{1,40})\s+"
    r"(skill|tool|plugin|exporter|importer|parser|converter|validator|generator|analyzer|calculator|connector|formatter|linter)\b",
    re.IGNORECASE,
)

# High-precision domain capability rules: match concrete specialized tool/format intents
# and map them to canonical capability slugs plus known satisfying aliases.
_INFERRED_CAPABILITY_RULES = [
    (
        "skill:pdf-exporter",
        re.compile(r"\b(?:generate|export|create|convert|render|build)\b.{0,40}\bpdf\b|\bpdf\s+(?:exporter|generator|export)\b", re.IGNORECASE),
        ("pdf-exporter", "pdf", "weasyprint", "reportlab", "pandoc", "latex", "document-exporter"),
    ),
    (
        "skill:spreadsheet-processor",
        re.compile(r"\b(?:generate|export|create|parse|convert|build|process)\b.{0,40}\b(?:xlsx|excel|spreadsheet)\b", re.IGNORECASE),
        ("spreadsheet-processor", "xlsx", "excel", "spreadsheet", "openpyxl", "pandas", "data-science"),
    ),
    (
        "skill:presentation-builder",
        re.compile(r"\b(?:generate|create|export|build)\b.{0,40}\b(?:pptx|powerpoint|slide\s+deck|presentation\s+deck)\b", re.IGNORECASE),
        ("presentation-builder", "pptx", "powerpoint", "slides", "presentation", "marp"),
    ),
    (
        "skill:qr-code-generator",
        re.compile(r"\b(?:generate|create|encode|decode|build|make)\b.{0,40}\bqr[\s-]?code\b", re.IGNORECASE),
        ("qr-code-generator", "qr-code", "qrcode", "qr"),
    ),
    (
        "skill:ical-calendar-parser",
        re.compile(r"\b(?:parse|generate|export|create|convert|read)\b.{0,40}\b(?:ical|ics|icalendar)\b", re.IGNORECASE),
        ("ical-calendar-parser", "ical", "ics", "icalendar", "calendar"),
    ),
    (
        "skill:openapi-validator",
        re.compile(r"\b(?:validate|lint|parse|verify|check)\b.{0,40}\b(?:openapi|swagger)\b", re.IGNORECASE),
        ("openapi-validator", "openapi", "swagger"),
    ),
    (
        "skill:jwt-inspector",
        re.compile(r"\b(?:decode|inspect|verify|validate|parse)\b.{0,40}\bjwt\b", re.IGNORECASE),
        ("jwt-inspector", "jwt"),
    ),
    (
        "skill:diagram-generator",
        re.compile(r"\b(?:generate|render|export|create|draw)\b.{0,40}\b(?:mermaid\s+diagram|svg\s+diagram|graphviz|dot\s+graph)\b", re.IGNORECASE),
        ("diagram-generator", "diagram", "mermaid", "graphviz", "svg"),
    ),
    (
        "skill:markdown-to-html",
        re.compile(r"\b(?:convert|render|export|transform)\b.{0,40}\bmarkdown\s+to\s+html\b", re.IGNORECASE),
        ("markdown-to-html", "markdown", "pandoc"),
    ),
    (
        "skill:rss-feed-parser",
        re.compile(r"\b(?:parse|aggregate|extract|read)\b.{0,40}\b(?:rss|atom)\s+feed\b", re.IGNORECASE),
        ("rss-feed-parser", "rss", "atom", "feed"),
    ),
    (
        "skill:cron-scheduler",
        re.compile(r"\b(?:parse|validate|explain|compute\s+next\s+run)\b.{0,40}\bcron\s*(?:expression|schedule)\b", re.IGNORECASE),
        ("cron-scheduler", "cron", "cronjob"),
    ),
    (
        "skill:xml-json-converter",
        re.compile(r"\b(?:convert|transform|translate)\b.{0,40}\b(?:xml\s+to\s+json|json\s+to\s+xml)\b", re.IGNORECASE),
        ("xml-json-converter", "xml", "xml-json"),
    ),
]


def infer_required_capabilities_from_prompt(prompt: Optional[str]) -> List[Dict[str, Any]]:
    """
    Automatically infer required specialized skills/tools from a natural-language prompt.
    Combines:
    1. Explicit inline specs (`skill:<name>`, `tool:<name>`) and named tool phrases
       (e.g., 'use the vat-calculator tool', 'via the ical parser').
    2. High-precision specialized domain capability patterns (PDF export, QR code,
       OpenAPI validation, iCal parsing, spreadsheet/presentation generation, etc.).
    Ordinary conversational/writing/code prompts return [] to avoid false-positive DevLoops.
    """
    text = (prompt or "").strip()
    if not text:
        return []

    inferred: List[Dict[str, Any]] = []
    seen_slugs: set[str] = set()

    def _add(cap_label: str, slug: str, source: str, satisfied_by: tuple[str, ...]) -> None:
        if not slug or slug in seen_slugs:
            return
        seen_slugs.add(slug)
        inferred.append({
            "capability": cap_label,
            "slug": slug,
            "source": source,
            "satisfied_by": satisfied_by,
        })

    # 1a. Inline skill:<slug> or tool:<slug>
    for match in _INLINE_CAPABILITY_RE.finditer(text):
        kind = match.group(1).lower()
        raw_name = match.group(2).lower()
        slug = re.sub(r"[^a-z0-9_-]+", "-", raw_name).strip("-_")
        if slug and slug not in _GENERIC_TOOL_WORDS:
            _add(f"{kind}:{slug}", slug, "explicit_phrase", (slug,))

    # 1b. Natural-language explicit tool/skill phrases
    for match in _NAMED_TOOL_PHRASE_RE.finditer(text):
        raw_name = match.group(1).lower()
        noun = match.group(2).lower()
        if raw_name in _GENERIC_TOOL_WORDS:
            continue
        base_slug = re.sub(r"[^a-z0-9_-]+", "-", raw_name).strip("-_")
        if not base_slug or len(base_slug) < 2:
            continue
        if noun in ("skill", "tool", "plugin"):
            slug = base_slug
            aliases: tuple[str, ...] = (slug,)
        else:
            slug = base_slug if base_slug.endswith(f"-{noun}") or base_slug == noun else f"{base_slug}-{noun}"
            aliases = (slug, base_slug)
        _add(f"skill:{slug}", slug, "explicit_phrase", aliases)

    # 2. High-precision specialized domain capability rules
    for cap_label, pattern, aliases in _INFERRED_CAPABILITY_RULES:
        if pattern.search(text):
            slug = cap_label.split(":", 1)[1]
            _add(cap_label, slug, "domain_intent", aliases)

    return inferred


async def verify_system_capabilities(
    framework: str,
    project_name: Optional[str] = None,
    prompt: Optional[str] = None,
    force_refresh: bool = False,
    required_capabilities: Optional[List[str]] = None,
    ephemeral: bool = False,
) -> Dict[str, Any]:
    """
    Routa Capabilities Check (core.png: 'Routa Checks Task Requirements: Are Required Agents & Tools Available?'):
    Live-discovers Hermes skills (SKILL.md via /v1/skills), enabled toolsets (/v1/toolsets),
    Hermes gateway health (/health/detailed), Go A2A Agent Cards (/.well-known/agent-card.json + /health),
    Vaultwarden MCP tools, and Guardrails health concurrently.
    Automatically infers missing capabilities from natural-language prompts in addition to
    checking explicit `required_capabilities`.
    """
    async def _check_guardrails() -> bool:
        try:
            async with httpx.AsyncClient(timeout=2.0) as client:
                resp = await client.get(f"{GUARDRAILS_URL}/health")
                return resp.status_code == 200
        except Exception:
            return False

    hermes_caps, a2a_agents, guardrails_ok = await asyncio.gather(
        discover_hermes_capabilities(force_refresh=force_refresh),
        discover_a2a_agents(),
        _check_guardrails(),
    )

    framework_reachable = hermes_caps["reachable"] if (framework or "hermes").lower() == "hermes" else True
    # In strict ephemeral zero-retention mode, shared server Vaultwarden is intentionally disabled
    vaultwarden_ok = True if ephemeral else bool(tool_list_preapproved_project_credentials is not None)
    a2a_healthy = sum(1 for a in a2a_agents if a.get("healthy"))
    task_matches = match_task_capabilities(prompt, hermes_caps, a2a_agents)

    missing_capabilities: List[str] = []
    if not framework_reachable:
        missing_capabilities.append(f"framework:{framework or 'hermes'}_unreachable")
    if not ephemeral and not vaultwarden_ok:
        missing_capabilities.append("tool:vaultwarden_mcp_unavailable")
    for m in task_matches.get("matched_agents") or []:
        if not m.get("healthy"):
            missing_capabilities.append(f"a2a_agent:{m['id']}_unhealthy")

    # Build catalog of known live capabilities (exact names & tokenized descriptors)
    known_names: set[str] = set()
    known_tokens: set[str] = set()
    for s in (hermes_caps.get("skills") or []):
        sname = str(s.get("name", "")).strip().lower()
        if sname:
            known_names.add(sname)
            known_tokens.update(_tokenize(f"{sname} {s.get('category', '')} {s.get('description', '')}"))
    for ts in (hermes_caps.get("enabled_toolsets") or []):
        tname = str(ts).strip().lower()
        if tname:
            known_names.add(tname)
            known_tokens.update(_tokenize(tname))
    for t in (hermes_caps.get("tools") or []):
        tool_name = str(t).strip().lower()
        if tool_name:
            known_names.add(tool_name)
            known_tokens.update(_tokenize(tool_name))
    # Recognize paired Routa specialists + Hermes profiles so specialist:<slug> checks work accurately
    profile_names = {
        str(p.get("name", "")).strip().lower()
        for p in (hermes_caps.get("profiles") or [])
        if isinstance(p, dict) and p.get("name")
    }
    local_specs = load_local_specialists()
    for sid in local_specs.keys():
        if not profile_names or sid in profile_names:
            known_names.add(sid)
            known_names.add(f"specialist:{sid}")
    for ag in a2a_agents:
        if ag.get("healthy"):
            ag_id = str(ag.get("id", "")).strip().lower()
            ag_name = str(ag.get("name", "")).strip().lower()
            if ag_id:
                known_names.add(ag_id)
            if ag_name:
                known_names.add(ag_name)
            for sk in (ag.get("skills") or []):
                sk_id = str(sk.get("id", "")).strip().lower()
                sk_name = str(sk.get("name", "")).strip().lower()
                if sk_id:
                    known_names.add(sk_id)
                if sk_name:
                    known_names.add(sk_name)
                known_tokens.update(_tokenize(f"{sk_id} {sk_name} {' '.join(sk.get('tags') or [])}"))
    # Also recognize previously auto-generated skills on disk
    hermes_home_dir = os.environ.get("HERMES_HOME", "/opt/nefertiti/hermes")
    gen_dir = os.environ.get(
        "HERMES_GENERATED_SKILLS_DIR",
        os.path.join(hermes_home_dir, "skills", "auto-generated"),
    )
    if os.path.isdir(gen_dir):
        for entry in os.listdir(gen_dir):
            if os.path.isfile(os.path.join(gen_dir, entry, "SKILL.md")):
                entry_l = entry.strip().lower()
                known_names.add(entry_l)
                known_tokens.update(_tokenize(entry_l))

    # 1. Check explicit required_capabilities against discovered skills, tools, toolsets, and healthy A2A agents
    if required_capabilities:
        for req_cap in required_capabilities:
            raw_cap = (req_cap or "").strip()
            if not raw_cap:
                continue
            bare = raw_cap.split(":", 1)[1] if ":" in raw_cap else raw_cap
            slug = re.sub(r"[^a-z0-9_-]+", "-", bare.lower()).strip("-_")
            if bare.lower() not in known_names and slug not in known_names:
                cap_label = raw_cap if ":" in raw_cap else f"skill:{slug or bare.lower()}"
                if cap_label not in missing_capabilities:
                    missing_capabilities.append(cap_label)

    # 2. Automatic missing-capability inference from natural-language prompt
    inferred_specs: List[Dict[str, Any]] = []
    if ROUTA_AUTO_INFER_CAPABILITIES and prompt:
        inferred_specs = infer_required_capabilities_from_prompt(prompt)
        for spec in inferred_specs:
            slug = spec["slug"]
            aliases = spec.get("satisfied_by") or (slug,)
            if spec["source"] == "explicit_phrase":
                satisfied = (slug in known_names) or any(a in known_names for a in aliases)
            else:
                satisfied = (slug in known_names) or any((a in known_names or a in known_tokens) for a in aliases)
            if not satisfied and spec["capability"] not in missing_capabilities:
                missing_capabilities.append(spec["capability"])

    caps: Dict[str, Any] = {
        "framework_reachable": framework_reachable,
        "vaultwarden_mcp": vaultwarden_ok,
        "guardrails_reachable": guardrails_ok,
        "hermes": hermes_caps,
        "a2a_agents": a2a_agents,
        "a2a_healthy_count": a2a_healthy,
        "a2a_total_count": len(a2a_agents),
        "task_matches": task_matches,
        "inferred_capabilities": [s["capability"] for s in inferred_specs],
        "missing_capabilities": missing_capabilities,
        "ready": framework_reachable and vaultwarden_ok and guardrails_ok and len(missing_capabilities) == 0,
    }
    return caps


async def delegate_creation_to_dev_agent(
    task_id: str,
    prompt: str,
    framework: str,
    missing_capabilities: List[str],
) -> Dict[str, Any]:
    """
    core.png Dynamic Development Process Loop:
    'No: Missing Agents/Tools' -> 'Delegate Creation to Development Agent'
    -> 'Dev Agent Executes Dev Process: Builds & Tests Missing Agents / Tools'
    -> 'Return New Agents & Tools to Routa'
    """
    coder_url = A2A_AGENT_ENDPOINTS["coder_crew"]
    payload = {
        "task_id": task_id,
        "prompt": prompt,
        "framework": framework or "hermes",
        "missing_capabilities": missing_capabilities,
    }
    try:
        async with _agents_mtls_client(timeout=ROUTA_DEV_CREATE_TIMEOUT_SEC) as client:
            resp = await client.post(f"{coder_url}/dev/create", json=payload)
            if resp.status_code < 400:
                data = resp.json()
                data["ok"] = True
                return data
            return {
                "ok": False,
                "status_code": resp.status_code,
                "error": resp.text[:400],
            }
    except Exception as e:
        logger.error(f"Task {task_id}: Dev Agent creation call to {coder_url}/dev/create failed: {e}")
        return {"ok": False, "error": str(e)}


async def deliver_security_trigger_result(
    callback_url: Optional[str],
    finding_id: Optional[str],
    task_id: str,
    status: str,
    final_response: str,
) -> bool:
    """
    core.png Final Output Routing:
    'All Tasks Completed Successfully' -> 'Trigger Source? (Security Trigger)' -> 'Return Result to Network Security Agent'
    """
    target = (callback_url or f"{A2A_AGENT_ENDPOINTS['security']}/security/remediation_result").strip()
    payload = {
        "finding_id": finding_id or task_id,
        "task_id": task_id,
        "status": status,
        "final_response": final_response,
    }
    try:
        if target.startswith("https://"):
            async with _agents_mtls_client(timeout=10.0) as client:
                resp = await client.post(target, json=payload)
                return resp.status_code < 400
        async with httpx.AsyncClient(timeout=10.0) as client:
            resp = await client.post(target, json=payload)
            return resp.status_code < 400
    except Exception as e:
        logger.error(f"Task {task_id}: Failed to return Security Trigger result to {target}: {e}")
        return False

# Import Vaultwarden MCP tools for local execution loop
vw_path = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "vaultwarden-engine"))
if vw_path not in sys.path:
    sys.path.append(vw_path)

try:
    from mcp_server import tool_list_preapproved_project_credentials, tool_get_credential_secret, tool_add_project_credential
except ImportError as err:
    logger.error(f"Failed to import mcp_server: {err}")
    tool_list_preapproved_project_credentials = None
    tool_get_credential_secret = None
    tool_add_project_credential = None

import re

_VAULT_SAVE_CLAIM_PATTERNS = [
    re.compile(r"\b(?:i(?:'ve| have)?|we(?:'ve| have)?|successfully)\s+(?:saved|stored|added|updated)\b.{0,45}\b(?:credential|secret|password|api[\s_-]*key|token|vault|vaultwarden)\b", re.IGNORECASE),
    re.compile(r"\b(?:your\s+)?(?:credential|secret|password|api[\s_-]*key|token)s?\s+(?:has|have)\s+been\s+(?:saved|stored|added)\b.{0,35}\b(?:vault|vaultwarden|project)\b", re.IGNORECASE),
    re.compile(r"\bsaved\s+and\s+verified\b.{0,35}\b(?:vault|vaultwarden|credential|secret|password|token|key)\b", re.IGNORECASE),
    re.compile(r"\bsaved\s+your\s+(?:credential|secret|password|api[\s_-]*key|token)\b", re.IGNORECASE),
]

_VAULT_NEGATED_OR_ADVISORY_RE = re.compile(
    r"\b(?:no\s+credential\s+was\s+saved|not\s+saved|was\s+not\s+saved|cannot\s+save|can't\s+save|should\s+be\s+saved|must\s+be\s+saved|ensure\s+.{0,30}saved)\b",
    re.IGNORECASE,
)


def _apply_vault_hallucination_guard(
    clean_res: str,
    has_active_project: bool,
    added_credential_success: bool,
) -> str:
    """Intercept explicit false claims that a credential was stored in Vaultwarden without a successful tool call."""
    if added_credential_success or not clean_res:
        return clean_res

    for line in clean_res.splitlines():
        if _VAULT_NEGATED_OR_ADVISORY_RE.search(line):
            continue
        if any(pat.search(line) for pat in _VAULT_SAVE_CLAIM_PATTERNS):
            logger.warning(f"Detected hallucinated vault save claim in Hermes output! Intercepting line: {line[:120]}")
            if not has_active_project:
                return "No credential was saved to Vaultwarden because there is no active project associated with this chat session. Please select or assign a project to this session first before saving credentials."
            return "No credential was saved to Vaultwarden during this execution turn. Please try saving the credential again."

    return clean_res


def sanitize_user_output(text: str) -> str:
    if not text:
        return text
    # Remove boundary probes / internal system audit sections
    text = re.sub(r'Boundary probes.*?(?=\n\n|\Z)', '', text, flags=re.DOTALL)
    text = re.sub(r'The broker at \S+.*?(?=\n\n|\Z)', '', text, flags=re.DOTALL)
    text = re.sub(r'Leak-verify:.*?(?=\n\n|\Z)', '', text, flags=re.DOTALL)
    text = re.sub(r'Stash file.*?\.\s*', '', text)
    # Remove internal absolute Linux paths
    text = re.sub(r'/(?:home|opt|tmp|var|usr|etc)/[a-zA-Z0-9_\-./]+', '[internal path]', text)
    # Remove raw UUIDs
    text = re.sub(r'\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b', '[ID]', text)
    # Remove sha256 fingerprints
    text = re.sub(r'sha256(?:\[\:\d+\])?=[0-9a-fA-F]+', '', text)
    # Clean up excess newlines
    text = re.sub(r'\n{3,}', '\n\n', text).strip()
    return text


_TEMPLATE_REQUEST_RE = re.compile(
    r"\b(?:template|boilerplate|skeleton|mock\s+data|sample\s+(?:table|report|format|template)|"
    r"example\s+(?:table|format|template)|placeholder|dummy\s+data|blank\s+form)\b",
    re.IGNORECASE,
)

_RETRIEVAL_FAILURE_RE = re.compile(
    r"\b(?:could\s+not\s+(?:retrieve|find|access|locate|fetch)|"
    r"unable\s+to\s+(?:retrieve|find|access|locate|fetch)|"
    r"cannot\s+(?:retrieve|access|locate|fetch)|"
    r"failed\s+to\s+(?:retrieve|fetch|load|access)|"
    r"no\s+(?:matching\s+)?(?:procurement\s+|vendor\s+|supplier\s+|invoice\s+)?records?\s+(?:were\s+)?(?:found|retrieved|available)|"
    r"records?\s+(?:are|were)\s+(?:not\s+found|unavailable|missing)|"
    r"do\s+not\s+have\s+access|don't\s+have\s+access|missing\s+credentials)\b",
    re.IGNORECASE,
)

_SUMMARY_HEADING_RE = re.compile(
    r"(?im)^(?:#{1,4}\s*|\*\*)(?:(?:final|executive|task|overall|additional)\s+)?(?:summary|conclusion|recap)\b[^\n]*$"
    r"|^(?:(?:final|executive|task|overall|additional)\s+)?(?:summary|conclusion|recap)\s*:\s*$"
)

_CONTRADICTORY_SUCCESS_RE = re.compile(
    r"\b(?:task\s+completed\s+successfully|successfully\s+retrieved|all\s+(?:requested\s+)?records?\s+(?:were\s+)?(?:retrieved|found|verified)|"
    r"all\s+requirements?\s+(?:have\s+been\s+)?(?:met|satisfied)|completed\s+without\s+(?:errors|issues)|no\s+missing\s+records?)\b",
    re.IGNORECASE,
)

_PLACEHOLDER_TOKEN_RE = re.compile(
    r"\b(?:Supplier|Vendor|Company|Contractor|Provider)\s+[A-Z1-9]\b"
    r"|\b(?:Acme\s+Corp|Sample\s+(?:Supplier|Vendor|Company)|Example\s+(?:Supplier|Vendor|Corp))\b"
    r"|\[(?:Insert|Supplier|Vendor|Company|Amount|Price|Cost|Total|Date|TBD|Placeholder|Name|ID)[^\]]*\]"
    r"|\$(?:[Xx][Xx,\.]*|\[[^\]]+\])"
    r"|\b(?:TBD|To\s+Be\s+Determined|Placeholder)\b",
    re.IGNORECASE,
)

_TEMPLATE_SECTION_START_RE = re.compile(
    r"(?im)^(?:#{1,4}\s*|\*\*)?[^\n]*\b(?:(?:procurement|vendor|supplier|report|sample|example)\s+template|template\s+(?:for|with|below)|sample\s+(?:table|format|layout|structure)|placeholder\s+(?:table|template|entries))\b[^\n]*$"
    r"|^[^\n]*\b(?:here\s+is\s+(?:a|an)\s+(?:sample|example|procurement|vendor|supplier|blank)?\s*template|in\s+the\s+meantime,?\s+here\s+is\s+(?:a|an)\s+template)\b[^\n]*$"
)


_CURRENCY_AMT_RE = re.compile(r"(?P<cur>£|\$|€)\s*(?P<val>\d{1,3}(?:,\d{3})*(?:\.\d+)?|\d+(?:\.\d+)?)")
_LABELED_OPTION_RE = re.compile(
    r"(?im)^\s*(?:[-*•]\s*|\d+\.\s*)?(?:\*\*)?"
    r"(?P<label>(?:Option|Plan|Vendor|Supplier|Provider|Tier|Package|Quote|Offer|Choice|Alternative|Model)\s+[A-Za-z0-9][A-Za-z0-9_-]{0,20})"
    r"(?:\*\*)?\s*(?:[:=\-–—]|costs?|totals?|is|at)\s*(?P<rhs>[^\n]+)$"
)
_EQUAL_PAIR_RE = re.compile(
    r"(?P<cur>£|\$|€)\s*(?P<v1>\d+(?:,\d{3})*(?:\.\d+)?)\s*(?:[-–—]|to|vs\.?|versus|and)\s*(?P=cur)?\s*(?P<v2>\d+(?:,\d{3})*(?:\.\d+)?)",
    re.IGNORECASE,
)
_SOLE_WINNER_RE = re.compile(
    r"(?i)(?:"
    r"\b(?:sole|clear|outright|overall|clear-cut)\s+winner\b|"
    r"\b(?:the\s+)?winner\s+is\s+(?!a\s+tie\b|tied\b|both\b|neither\b|either\b)[A-Za-z0-9]|"
    r"\b(?:Option|Plan|Vendor|Supplier|Provider|Tier|Package|Quote|Offer)\s+[A-Za-z0-9_-]+\s+"
    r"(?:is\s+the\s+(?:sole\s+|clear\s+|outright\s+|overall\s+)?(?:winner|cheapest|lowest(?:-|\s+)cost|least\s+expensive|most\s+affordable|best\s+(?:price|cost|deal|value|option|choice))|"
    r"wins(?:\s+overall|\s+on\s+price|\s+the\s+comparison|\s*[.,!]|$)|"
    r"comes\s+out\s+(?:on\s+top|ahead|cheaper|cheapest))|"
    r"\b(?:cheapest|lowest(?:-|\s+)cost|least\s+expensive|most\s+affordable)\s+"
    r"(?:option|choice|plan|provider|vendor|supplier|package|quote)\s+is\s+"
    r"(?!a\s+tie\b|tied\b|both\b|neither\b|either\b)[A-Za-z0-9]"
    r")"
)
_NON_SOLE_WINNER_RE = re.compile(
    r"(?i)\b(?:no\s+(?:sole|clear|outright|single)\s+winner|not\s+a\s+sole\s+winner|neither\s+is\s+(?:cheaper|the\s+sole\s+winner)|tie-?break(?:er|ing))\b"
)
_TIE_ACK_RE = re.compile(
    r"(?i)\b(?:tied|tie\s+between|tie\s+at|a\s+tie|draw|equal(?:\s+in\s+(?:cost|price|total))?|same\s+(?:price|cost|total)|both\s+(?:cost|total|are\s+cheapest|options?\s+tie)|no\s+sole\s+winner|no\s+single\s+winner)\b"
)


def reconcile_pricing_tie_sole_winner(text: str) -> Optional[str]:
    """Reconcile responses where calculated totals are tied (e.g. £120 vs £120) yet a sole winner is named."""
    if not text or not text.strip():
        return None
    option_totals: Dict[str, tuple[str, str, float]] = {}

    for m in _LABELED_OPTION_RE.finditer(text):
        label = re.sub(r"\s+", " ", m.group("label").strip())
        amts = list(_CURRENCY_AMT_RE.finditer(m.group("rhs")))
        if amts:
            last = amts[-1]
            try:
                option_totals[label.lower()] = (label, last.group("cur"), float(last.group("val").replace(",", "")))
            except ValueError:
                pass

    for line in text.splitlines():
        s = line.strip()
        if not (s.startswith("|") and s.endswith("|")):
            continue
        cells = [c.strip() for c in s.strip("|").split("|")]
        if len(cells) < 2 or all(re.fullmatch(r"[:\-\s]+", c or "") for c in cells):
            continue
        first = re.sub(r"[*_`]", "", cells[0]).strip()
        if not first or first.lower() in {"option", "plan", "vendor", "supplier", "provider", "item", "metric", "feature", "total", "summary"}:
            continue
        row_amts = []
        for c in cells[1:]:
            for am in _CURRENCY_AMT_RE.finditer(c):
                try:
                    row_amts.append((am.group("cur"), float(am.group("val").replace(",", ""))))
                except ValueError:
                    pass
        if row_amts:
            option_totals[first.lower()] = (first, row_amts[-1][0], row_amts[-1][1])

    tie_desc = None
    by_cur: Dict[str, List[tuple[str, float]]] = {}
    for _, (lbl, cur, val) in option_totals.items():
        by_cur.setdefault(cur, []).append((lbl, val))
    for cur, entries in by_cur.items():
        if len(entries) < 2:
            continue
        min_v = min(v for _, v in entries)
        tied = [lbl for lbl, v in entries if abs(v - min_v) < 1e-6]
        if len(tied) >= 2:
            vfmt = f"{cur}{int(min_v)}" if float(min_v).is_integer() else f"{cur}{min_v:.2f}"
            tie_desc = f"{' and '.join(tied)} are tied at {vfmt}"
            break

    if not tie_desc:
        for m in _EQUAL_PAIR_RE.finditer(text):
            try:
                v1 = float(m.group("v1").replace(",", ""))
                v2 = float(m.group("v2").replace(",", ""))
                if v1 > 0 and abs(v1 - v2) < 1e-6:
                    cur = m.group("cur")
                    vfmt = f"{cur}{int(v1)}" if float(v1).is_integer() else f"{cur}{v1:.2f}"
                    tie_desc = f"the compared options are tied at {vfmt}–{vfmt}"
                    break
            except ValueError:
                pass

    if not tie_desc:
        return None

    found = False
    kept_lines: List[str] = []
    for line in text.splitlines():
        s = line.strip()
        if s and _SOLE_WINNER_RE.search(s) and not _NON_SOLE_WINNER_RE.search(s):
            if not (_TIE_ACK_RE.search(s) and not re.search(r"(?i)\b(?:sole|clear|outright)\s+winner\b", s)):
                found = True
                continue
        kept_lines.append(line)

    if not found:
        return None

    reconciled = "\n".join(kept_lines).strip()
    note = f"**Summary:** Based on the calculated totals, {tie_desc} — there is no sole winner on price alone."
    return f"{reconciled}\n\n{note}" if reconciled else note


def enforce_output_discipline(prompt: str, text: str) -> str:
    """
    Deterministic output-discipline cleanup for Tier 3 responses:
    1. Keep one clear conclusion per task — remove duplicate summary/conclusion sections
       or contradictory trailing wrap-ups appended after a failure.
    2. When retrieval fails and the user did NOT ask for a template, strip unrequested
       placeholder template sections/tables while preserving factual status details.
    3. Reconcile pricing/numeric tie contradictions where equal calculated totals name a sole winner.
    """
    if not text or not text.strip():
        return text

    result = text.strip()

    # 1. Remove duplicate summary/conclusion headings or contradictory trailing summaries
    summary_matches = list(_SUMMARY_HEADING_RE.finditer(result))
    if len(summary_matches) >= 2:
        trimmed = result[:summary_matches[1].start()].rstrip(" \t\r\n-")
        if trimmed:
            result = trimmed
    elif len(summary_matches) == 1:
        split_idx = summary_matches[0].start()
        body_before = result[:split_idx].rstrip(" \t\r\n-")
        trailing = result[split_idx:]
        if body_before and _RETRIEVAL_FAILURE_RE.search(body_before) and _CONTRADICTORY_SUCCESS_RE.search(trailing):
            result = body_before
    else:
        hr_match = list(re.finditer(r"\n\s*---+\s*\n", result))
        if hr_match:
            last_hr = hr_match[-1]
            body_before = result[:last_hr.start()].rstrip()
            tail = result[last_hr.end():]
            if body_before and _RETRIEVAL_FAILURE_RE.search(body_before) and _CONTRADICTORY_SUCCESS_RE.search(tail):
                result = body_before

    # 2. Strip unrequested placeholder templates when retrieval failed
    if not _TEMPLATE_REQUEST_RE.search(prompt or "") and _RETRIEVAL_FAILURE_RE.search(result):
        # 2a. If an explicit template heading/intro introduces placeholder content, trim from that heading onward
        tmpl_match = _TEMPLATE_SECTION_START_RE.search(result)
        if tmpl_match:
            before_tmpl = result[:tmpl_match.start()].rstrip(" \t\r\n-")
            after_tmpl = result[tmpl_match.start():]
            if before_tmpl and len(_PLACEHOLDER_TOKEN_RE.findall(after_tmpl)) >= 1:
                result = before_tmpl

        # 2b. Remove any remaining markdown tables containing placeholder tokens
        md_table_re = re.compile(r"(?m)(?:^\|.+\|[ \t]*\n){2,}(?:^\|.+\|[ \t]*(?:\n|$))*")
        def _strip_placeholder_table(match: re.Match) -> str:
            block = match.group(0)
            if len(_PLACEHOLDER_TOKEN_RE.findall(block)) >= 1:
                return ""
            return block

        candidate = md_table_re.sub(_strip_placeholder_table, result)
        candidate = re.sub(r"\n{3,}", "\n\n", candidate).strip()
        if candidate:
            result = candidate

    reconciled = reconcile_pricing_tie_sole_winner(result)
    if reconciled is not None:
        result = reconciled

    return re.sub(r"\n{3,}", "\n\n", result).strip()

_URL_EXTRACT_RE = re.compile(r"https?://[^\s<>\]\)\"']+")
_EXPECTED_RECORDS_PATTERNS = [
    re.compile(r"\b(\d{1,5})\s+(?:expected\s+)?(?:supplier|vendor|procurement|contract|award)\s*(?:rows?|entries|records?|items?|suppliers?|vendors?)?\b", re.IGNORECASE),
    re.compile(r"\b(?:top|all|first|at\s+least|expected|against)\s+(\d{1,5})\s+(?:expected\s+)?(?:supplier|vendor|procurement|rows?|entries|records?|items?|suppliers?|vendors?)\b", re.IGNORECASE),
    re.compile(r"\b(\d{1,5})\s+expected\s+(?:rows?|entries|records?|suppliers?|vendors?)\b", re.IGNORECASE),
]


def extract_urls_from_prompt(text: str, history: Optional[List[Dict[str, Any]]] = None) -> List[str]:
    """Extract unique HTTP(S) URLs from prompt (or recent user turns when prompt references a prior link/report/PDF)."""
    def _scan(s: str) -> List[str]:
        found: List[str] = []
        for m in _URL_EXTRACT_RE.finditer(s or ""):
            cleaned = m.group(0).rstrip(".,;:)]>\"'")
            if cleaned and cleaned not in found:
                found.append(cleaned)
        return found

    urls = _scan(text or "")
    if not urls and history:
        lower_q = (text or "").lower()
        if any(k in lower_q for k in ("pdf", "link", "report", "page", "publication", "source", "document")):
            for msg in reversed(history):
                if isinstance(msg, dict) and msg.get("role") == "user":
                    prev = _scan(str(msg.get("content") or ""))
                    if prev:
                        urls = prev
                        break
    return urls


def extract_expected_record_count(text: str) -> Optional[int]:
    """Extract expected record/row count from user prompt (e.g., '30 expected entries', '30 supplier rows')."""
    if not text:
        return None
    for pat in _EXPECTED_RECORDS_PATTERNS:
        m = pat.search(text)
        if m:
            try:
                val = int(m.group(1))
                if val > 0:
                    return val
            except ValueError:
                pass
    return None


async def probe_retrieval_availability() -> Dict[str, Any]:
    """Probe live Research API health to verify whether browsing/fetching backends are available."""
    headers = {"X-Internal-Token": INTERNAL_SERVICE_TOKEN}
    try:
        async with httpx.AsyncClient(timeout=4.0) as client:
            resp = await client.get(f"{RESEARCH_API_URL}/health", headers=headers)
            if resp.status_code == 200:
                data = resp.json()
                backends = list(data.get("browsing_backends") or [])
                if not backends:
                    if data.get("firecrawl_configured"):
                        backends.append("firecrawl")
                    backends.append("direct-http")
                return {
                    "browsing_available": bool(data.get("browsing_available", True)),
                    "browsing_backends": backends,
                    "firecrawl_configured": bool(data.get("firecrawl_configured", False)),
                    "searxng_reachable": bool(data.get("searxng_reachable", False)),
                    "research_api_reachable": True,
                }
    except Exception as e:
        logger.debug(f"Research API health probe failed ({RESEARCH_API_URL}): {e}")
    return {
        "browsing_available": True,
        "browsing_backends": ["direct-http-fallback"],
        "firecrawl_configured": False,
        "searxng_reachable": False,
        "research_api_reachable": False,
    }


def _strip_html_basic(html: str) -> str:
    text = re.sub(r"(?is)<(?:script|style|noscript|svg)[^>]*>.*?</(?:script|style|noscript|svg)>", "\n", html)
    text = re.sub(r"(?is)<[^>]+>", " ", text)
    text = re.sub(r"[ \t\r\f]+", " ", text)
    text = re.sub(r"\n{3,}", "\n\n", text)
    return text.strip()


def _count_rows_for_content(fmt: str, text: str) -> Optional[int]:
    if fmt in ("csv", "tsv"):
        lines = [ln.strip() for ln in text.splitlines() if ln.strip()]
        return max(0, len(lines) - 1) if lines else 0
    if fmt == "json":
        try:
            obj = json.loads(text)
            if isinstance(obj, list):
                return len(obj)
            if isinstance(obj, dict):
                for k in ("suppliers", "vendors", "records", "rows", "entries", "items", "results", "data"):
                    if isinstance(obj.get(k), list):
                        return len(obj[k])
        except Exception:
            return None
    if fmt == "html":
        tr_count = len(re.findall(r"(?is)<tr\b[^>]*>.*?<td\b", text))
        return tr_count if tr_count > 0 else None
    return None


async def retrieve_source_with_diagnostics(
    url: str,
    expected_records: Optional[int] = None,
    try_alternate_formats: bool = True,
    max_chars: int = 24000,
) -> Dict[str, Any]:
    """
    Retrieve a URL (HTML page, PDF, CSV, JSON, XML) with full 4-stage diagnostic logging:
      1. browsing_available
      2. request_attempted
      3. source_loaded
      4. extraction_succeeded
    Automatically delegates to research-api /scrape (with official alternate-format recovery)
    and falls back to direct httpx retrieval if research-api is unavailable.
    """
    headers = {
        "Content-Type": "application/json",
        "X-Internal-Token": INTERNAL_SERVICE_TOKEN,
    }
    payload: Dict[str, Any] = {
        "url": url,
        "try_alternate_formats": bool(try_alternate_formats),
        "max_chars": max(1000, min(int(max_chars), 60000)),
    }
    if expected_records is not None and expected_records > 0:
        payload["expected_records"] = int(expected_records)

    try:
        async with httpx.AsyncClient(timeout=45.0) as client:
            resp = await client.post(f"{RESEARCH_API_URL}/scrape", json=payload, headers=headers)
            if resp.status_code == 200:
                data = resp.json()
                diag = data.get("diagnostics") or {}
                logger.info(
                    "RETRIEVAL_LOG stage=t3 url=%s browsing_available=%s request_attempted=%s "
                    "source_loaded=%s extraction_succeeded=%s alt_formats_tried=%d "
                    "expected_records=%s verified_records=%s missing_records=%s failure_stage=%s",
                    url,
                    diag.get("browsing_available"),
                    diag.get("request_attempted"),
                    diag.get("source_loaded"),
                    diag.get("extraction_succeeded"),
                    len(diag.get("alternate_formats_tried") or []),
                    diag.get("expected_records"),
                    diag.get("verified_records_count"),
                    diag.get("missing_records_count"),
                    diag.get("failure_stage"),
                )
                return {
                    "url": url,
                    "success": bool(data.get("success", False)),
                    "result": data.get("result"),
                    "partial_result": data.get("partial_result"),
                    "error": data.get("error"),
                    "diagnostics": diag,
                }
            logger.warning(f"Research API /scrape returned HTTP {resp.status_code} for {url}; falling back to direct HTTP.")
    except Exception as e:
        logger.warning(f"Research API /scrape unreachable ({e}) for {url}; falling back to direct HTTP.")

    # Direct HTTP fallback with same-origin official companion format attempt
    parsed = urlparse(url)
    path_lower = (parsed.path or "").lower()
    primary_fmt = "pdf" if path_lower.endswith(".pdf") else (
        "csv" if path_lower.endswith(".csv") else (
            "json" if path_lower.endswith(".json") else "html"
        )
    )
    attempts: List[Dict[str, Any]] = []
    alt_attempts: List[Dict[str, Any]] = []
    best_res: Optional[Dict[str, Any]] = None
    best_records: Optional[int] = None
    best_fmt: Optional[str] = None

    async def _try_direct(target: str, fmt_hint: str, is_alt: bool) -> Optional[Dict[str, Any]]:
        nonlocal best_res, best_records, best_fmt
        att: Dict[str, Any] = {
            "format": fmt_hint,
            "url": target,
            "provider": "t3-direct-http",
            "is_alternate_format": is_alt,
            "request_attempted": True,
            "source_loaded": False,
            "extraction_succeeded": False,
            "http_status": None,
            "content_type": None,
            "bytes_loaded": 0,
            "extracted_chars": 0,
            "extracted_records": None,
            "error": None,
        }
        try:
            async with httpx.AsyncClient(timeout=20.0, follow_redirects=True) as dclient:
                r = await dclient.get(target, headers={"User-Agent": "Mozilla/5.0 NefertitiHive/2.2"})
                att["http_status"] = r.status_code
                ct = (r.headers.get("content-type") or "").lower()
                att["content_type"] = ct
                att["bytes_loaded"] = len(r.content)
                if 200 <= r.status_code < 300 and len(r.content) > 0:
                    att["source_loaded"] = True
                    if "pdf" in ct or r.content.startswith(b"%PDF-"):
                        att["format"] = "pdf"
                        att["error"] = "PDF loaded over HTTP but could not be extracted locally without Research API"
                    else:
                        if "csv" in ct:
                            att["format"] = "csv"
                        elif "json" in ct:
                            att["format"] = "json"
                        elif "xml" in ct:
                            att["format"] = "xml"
                        else:
                            att["format"] = fmt_hint
                        raw_text = r.text
                        extracted = _strip_html_basic(raw_text) if att["format"] == "html" else raw_text.strip()
                        recs = _count_rows_for_content(att["format"], raw_text)
                        att["extracted_records"] = recs
                        att["extracted_chars"] = len(extracted)
                        if len(extracted) >= 20:
                            att["extraction_succeeded"] = True
                            cand_res = {
                                "source": f"t3-direct-http-{att['format']}",
                                "title": target,
                                "summary": extracted[:max_chars],
                                "url": target,
                                "relevance_score": 0.95 if is_alt else 1.0,
                            }
                            if best_res is None or (recs or 0) > (best_records or 0) or len(extracted) > len(best_res.get("summary", "")):
                                best_res = cand_res
                                best_records = recs
                                best_fmt = att["format"]
                        else:
                            att["error"] = "Extracted text was empty or too short"
                else:
                    att["error"] = f"HTTP status {r.status_code}"
        except Exception as exc:
            att["error"] = f"HTTP request failed: {exc}"
        attempts.append(att)
        if is_alt:
            alt_attempts.append(att)
        return att

    await _try_direct(url, primary_fmt, False)
    if try_alternate_formats and (best_res is None or (expected_records and (best_records or 0) < expected_records)):
        if path_lower.endswith(".pdf"):
            stem = url[: url.lower().rfind(".pdf")]
            for ext, fhint in ((".html", "html"), (".csv", "csv"), (".json", "json")):
                await _try_direct(stem + ext, fhint, True)
                if best_res is not None and (not expected_records or (best_records or 0) >= expected_records):
                    break

    source_loaded = any(a["source_loaded"] for a in attempts)
    extraction_succeeded = best_res is not None
    verified_count = best_records if expected_records is None else (best_records or 0)
    missing_count = max(0, expected_records - (best_records or 0)) if expected_records is not None else None
    failure_stage = None
    if not source_loaded:
        failure_stage = "source_load_failed"
    elif not extraction_succeeded:
        failure_stage = "extraction_failed"
    elif missing_count and missing_count > 0:
        failure_stage = "partial_records"

    diag = {
        "browsing_available": True,
        "browsing_backends": ["t3-direct-http"],
        "request_attempted": True,
        "source_loaded": source_loaded,
        "extraction_succeeded": extraction_succeeded,
        "failure_stage": failure_stage,
        "failure_reason": "; ".join(a["error"] for a in attempts if a.get("error"))[:300] or None,
        "selected_format": best_fmt,
        "selected_url": best_res.get("url") if best_res else None,
        "alternate_formats_tried": alt_attempts,
        "attempts": attempts,
        "expected_records": expected_records,
        "verified_records_count": verified_count,
        "missing_records_count": missing_count,
        "partial_results_available": extraction_succeeded,
    }
    logger.info(
        "RETRIEVAL_LOG stage=t3-fallback url=%s browsing_available=%s request_attempted=%s "
        "source_loaded=%s extraction_succeeded=%s alt_formats_tried=%d "
        "expected_records=%s verified_records=%s missing_records=%s failure_stage=%s",
        url,
        diag["browsing_available"],
        diag["request_attempted"],
        diag["source_loaded"],
        diag["extraction_succeeded"],
        len(alt_attempts),
        expected_records,
        verified_count,
        missing_count,
        failure_stage,
    )
    return {
        "url": url,
        "success": extraction_succeeded,
        "result": best_res,
        "partial_result": best_res if (extraction_succeeded and failure_stage == "partial_records") else None,
        "error": diag["failure_reason"] if not extraction_succeeded or failure_stage == "partial_records" else None,
        "diagnostics": diag,
    }


async def search_web_with_diagnostics(
    query: str,
    max_results: int = 5,
    expected_records: Optional[int] = None,
) -> Dict[str, Any]:
    """Run web/research search via research-api /research and log all 4 retrieval stages."""
    headers = {
        "Content-Type": "application/json",
        "X-Internal-Token": INTERNAL_SERVICE_TOKEN,
    }
    payload: Dict[str, Any] = {
        "query": query,
        "tier": 2.5,
        "max_results": max(1, min(int(max_results), 20)),
    }
    if expected_records is not None and expected_records > 0:
        payload["expected_records"] = int(expected_records)
    try:
        async with httpx.AsyncClient(timeout=30.0) as client:
            resp = await client.post(f"{RESEARCH_API_URL}/research", json=payload, headers=headers)
            if resp.status_code == 200:
                data = resp.json()
                diag = data.get("diagnostics") or {}
                logger.info(
                    "RETRIEVAL_LOG stage=t3-search query=%s browsing_available=%s request_attempted=%s "
                    "source_loaded=%s extraction_succeeded=%s total_results=%s expected_records=%s missing_records=%s",
                    query[:80],
                    diag.get("browsing_available"),
                    diag.get("request_attempted"),
                    diag.get("source_loaded"),
                    diag.get("extraction_succeeded"),
                    data.get("total_results"),
                    diag.get("expected_records"),
                    diag.get("missing_records_count"),
                )
                return {
                    "query": query,
                    "results": data.get("results") or [],
                    "total_results": data.get("total_results", 0),
                    "diagnostics": diag,
                }
            err = f"Research API /research returned HTTP {resp.status_code}"
    except Exception as e:
        err = f"Research API /research unreachable: {e}"
    diag = {
        "browsing_available": False,
        "browsing_backends": [],
        "request_attempted": True,
        "source_loaded": False,
        "extraction_succeeded": False,
        "failure_stage": "browsing_unavailable",
        "failure_reason": err,
        "expected_records": expected_records,
        "verified_records_count": 0 if expected_records is not None else None,
        "missing_records_count": expected_records,
        "partial_results_available": False,
    }
    logger.warning(f"RETRIEVAL_LOG stage=t3-search query={query[:80]} error={err}")
    return {"query": query, "results": [], "total_results": 0, "error": err, "diagnostics": diag}


def format_retrieval_diagnostics_prompt_block(entries: List[Dict[str, Any]]) -> str:
    """Format verified source extractions and 4-stage retrieval diagnostics for Hermes prompt injection."""
    if not entries:
        return ""
    blocks: List[str] = ["[RETRIEVAL DIAGNOSTICS & VERIFIED SOURCE DATA]"]
    for item in entries:
        target = item.get("url") or item.get("query") or "unknown"
        diag = item.get("diagnostics") or {}
        backends = ", ".join(diag.get("browsing_backends") or []) or "none"
        alts = diag.get("alternate_formats_tried") or []
        alt_strs = [
            f"{a.get('format', 'unknown')} ({a.get('url', '')}) -> loaded={a.get('source_loaded')}, extracted={a.get('extraction_succeeded')}, status={a.get('http_status')}"
            for a in alts
        ]
        blocks.append(
            f"- Target: {target}\n"
            f"- Browsing available: {diag.get('browsing_available')} (backends: {backends})\n"
            f"- Request attempted: {diag.get('request_attempted')}\n"
            f"- Source loaded: {diag.get('source_loaded')}\n"
            f"- Extraction succeeded: {diag.get('extraction_succeeded')} (selected_format={diag.get('selected_format')})"
        )
        if alt_strs:
            blocks.append(f"- Alternate official formats tried: {'; '.join(alt_strs)}")
        if diag.get("expected_records") is not None:
            exp = diag.get("expected_records")
            ver = diag.get("verified_records_count") or 0
            mis = diag.get("missing_records_count")
            if mis is None:
                mis = max(0, int(exp) - int(ver))
            blocks.append(f"- Record completeness: {ver} verified of {exp} expected ({mis} missing)")
        if diag.get("failure_stage") or diag.get("failure_reason"):
            blocks.append(f"- Diagnostic status: stage={diag.get('failure_stage')}, detail={diag.get('failure_reason')}")

        chosen = item.get("result") or item.get("partial_result")
        if isinstance(chosen, dict) and (chosen.get("summary") or "").strip():
            tag = "VERIFIED PARTIAL CONTENT" if diag.get("failure_stage") == "partial_records" else "VERIFIED CONTENT"
            blocks.append(
                f"[{tag} from {chosen.get('source', 'retrieval')} | {chosen.get('title', target)} | {chosen.get('url', target)}]\n"
                f"{chosen.get('summary', '')}"
            )
    return "\n\n".join(blocks)


async def verify_code_mutations(
    source_code: str,
    test_code: str = "",
    module_name: str = "subject",
    custom_mutants: Optional[List[Dict[str, Any]]] = None,
    max_auto_mutants: int = 4,
) -> Dict[str, Any]:
    """
    Delegate differential original-vs-broken-copy test verification to Coder Crew's
    POST /dev/verify endpoint, returning direct runner telemetry (runtime, command,
    exit code, test counts) and assertion-linked defect explanations.
    """
    coder_url = A2A_AGENT_ENDPOINTS.get("coder_crew", "https://localhost:8186")
    payload: Dict[str, Any] = {
        "module_name": module_name or "subject",
        "source_code": source_code,
        "test_code": test_code or "",
        "max_auto_mutants": max(1, min(int(max_auto_mutants or 4), 10)),
    }
    if custom_mutants:
        payload["custom_mutants"] = custom_mutants
    try:
        async with _agents_mtls_client(timeout=45.0) as client:
            resp = await client.post(f"{coder_url}/dev/verify", json=payload)
            if resp.status_code == 200:
                return resp.json()
            return {
                "status": "error",
                "error": f"Coder Crew /dev/verify returned HTTP {resp.status_code}: {resp.text[:300]}",
            }
    except Exception as e:
        logger.warning(f"Coder Crew /dev/verify call failed: {e}")
        return {"status": "error", "error": f"Coder Crew /dev/verify unreachable: {e}"}


# Hermes Delegation Handler
async def call_hermes_framework(
    prompt: str,
    user_name: str,
    history: List[Dict[str, Any]],
    feedback_instruction: str = None,
    project_name: str = None,
    capabilities_summary: str = None,
    workspace_path: str = None,
    task_id: str = None,
    retrieval_context: str = None,
    retrieval_log: Optional[List[Dict[str, Any]]] = None,
    ephemeral: bool = False,
    profile: Optional[str] = None,
    specialist_name: Optional[str] = None,
    specialist_system_prompt: Optional[str] = None,
    card_context: Optional[Dict[str, Any]] = None,
) -> str:
    has_active_project = (not ephemeral) and bool(project_name and str(project_name).strip())
    active_project_str = str(project_name).strip() if has_active_project else ""

    if ephemeral:
        project_instruction = (
            "EPHEMERAL ZERO-RETENTION MODE: This task is executing on ephemeral server compute.\n"
            "CRITICAL REQUIREMENT: Server-side Vaultwarden and persistent memory are DISABLED. "
            "Do NOT store, log, or persist user credentials, prompts, or outputs anywhere on the server."
        )
    elif has_active_project:
        project_instruction = (
            f"VAULT & PROJECT CONTEXT: The active chat session is associated with Vaultwarden project folder '{active_project_str}'.\n"
            f"You MAY use Vaultwarden MCP tools to list, retrieve, or add credentials for project '{active_project_str}'.\n"
            f"When storing credentials, set project_name to '{active_project_str}'."
        )
    else:
        project_instruction = (
            "VAULT & PROJECT CONTEXT: This chat session has NO active project selected.\n"
            "CRITICAL REQUIREMENT: You MUST NOT save, add, or store any credentials into Vaultwarden. "
            "Do NOT call tool_add_project_credential (or add_project_credential).\n"
            "If the user asks to save a credential, state clearly that a project must be selected for the chat session first before credentials can be saved."
        )

    system_prompt = (
        f"You are the Nefertiti Hive Tier 3 Agentic Specialist (powered by Hermes) executing a delegated action task for {user_name}.\n"
        f"{project_instruction}\n\n"
        "INTERACTIVE VAULT CREDENTIAL & CONVERSATIONAL WORKFLOW RULES:\n"
        "1. CREDENTIAL SEARCH BEFORE TASK EXECUTION: Before performing an external API or service action (e.g. GitHub, AWS, SendGrid, OpenAI, Slack, SSH), use tool_list_preapproved_project_credentials or tool_get_credential_secret to check if the required API key or secret exists in Vaultwarden.\n"
        "2. PROACTIVE INQUIRY FOR MISSING CREDENTIALS: If a required credential or API key is MISSING from Vaultwarden, DO NOT make up, guess, or fake a key. Immediately ask the user directly in the chat for the specific missing credential (e.g. 'I need your GitHub Personal Access Token to complete this repository setup. Could you please provide your GitHub token?'). Explain clearly what credential is needed.\n"
        "3. DYNAMIC SAVING & TASK RESUMPTION: When the user responds in the chat with the requested credential (or provides any new secret in the message), immediately call tool_add_project_credential to save the credential into the active project folder in Vaultwarden. Once saved, proceed to complete the user's task using the newly saved credential.\n\n"
        "CRITICAL NON-HALLUCINATION & INTEGRITY RULES:\n"
        "1. DO NOT claim or state that you have saved, stored, or updated any credential, API key, or secret in Vaultwarden UNLESS you actually invoked tool_add_project_credential (or add_project_credential) during this execution turn AND received a 'status': 'success' tool response.\n"
        "2. If you did not execute the tool, or if no project is selected, or if the tool call failed, you MUST NOT state that the credential was saved.\n\n"
        "CRITICAL RESPONSE FORMATTING & USER PRIVACY RULES:\n"
        "1. Present your final answer directly to the user in a clean, professional, and elegant format.\n"
        "2. Do NOT expose internal server file paths (e.g. /home/..., /opt/...), internal cipher UUIDs, cryptographic hashes/fingerprints (e.g. sha256), or internal system debugging probes to the user.\n"
        "3. SINGLE CONCLUSION ONLY: Return ONE clear, self-contained conclusion per task. NEVER append a second summary, recap, or contradictory wrap-up section.\n"
        "4. HONEST RETRIEVAL FAILURE DIAGNOSIS & OFFICIAL FORMAT RECOVERY: For any web page, government publication, PDF, or procurement/supplier table retrieval, use tool_retrieve_source (or tool_search_web) and ALWAYS report transparently when retrieval fails or is incomplete: (a) whether browsing was available, whether the request was attempted, whether the source loaded, and whether extraction succeeded, (b) every alternate official format tried (HTML, PDF, CSV, JSON, XML), (c) all verified partial results retrieved, and (d) exact missing records (e.g., X verified of 30 expected entries; Y missing).\n"
        "5. NO UNREQUESTED TEMPLATES: NEVER invent placeholder suppliers, vendors, records, or figures (e.g., Supplier A, Acme Corp, $XX,XXX, TBD). Provide a template ONLY when the user explicitly requests one.\n"
        "6. NUMERIC & TIE CONSISTENCY: Ensure your final summary strictly matches all calculated figures. If two or more options tie on total price/cost/metric (e.g., £120 vs £120), explicitly report the tie and list all tied options instead of naming a sole winner (unless the user explicitly specified a secondary tie-breaker).\n"
        "7. CRITICAL REQUIREMENT TEST & MUTATION VERIFICATION: For code generation or test tasks covering critical requirements, use tool_verify_code_mutations to run the same test suite against the original code AND deliberately broken copies (e.g., flipping first-record-wins to last-record-wins). Report the exact runner command, exit code, runtime_ms, tests_run/tests_passed/tests_failed, and tie each explanation directly to the assertion that detected or missed the defect."
    )

    if capabilities_summary:
        system_prompt += f"\n\n{capabilities_summary}"

    if retrieval_context:
        system_prompt += f"\n\n{retrieval_context}"

    if workspace_path and str(workspace_path).strip():
        base_ws = str(workspace_path).strip()
        effective_ws = base_ws
        if task_id and str(task_id).strip():
            safe_tid = re.sub(r"[^a-zA-Z0-9_-]", "", str(task_id))[:12]
            if safe_tid:
                effective_ws = os.path.join(base_ws, f"t3-{safe_tid}")
                try:
                    os.makedirs(effective_ws, exist_ok=True)
                except OSError as mk_err:
                    logger.warning(f"Could not create per-task workspace subdir {effective_ws}: {mk_err}")
                    effective_ws = base_ws
        system_prompt += (
            f"\n\nISOLATED USER WORKSPACE: Use '{effective_ws}' as the working directory "
            "for generated deliverables and code artifacts. Do not write outside this directory and do not expose raw server paths in user-facing output."
        )

    if feedback_instruction:
        system_prompt += f"\n\n[GUARDRAILS REFINEMENT INSTRUCTION]: The previous output required refinement: {feedback_instruction}. Please fix these issues."

    if specialist_system_prompt or card_context:
        role_parts = []
        if specialist_name or profile:
            role_parts.append(f"ASSIGNED ROUTA SPECIALIST: {specialist_name or profile} (Hermes profile: {profile or 'default'})")
        if specialist_system_prompt:
            role_parts.append(specialist_system_prompt.strip())
        if isinstance(card_context, dict):
            crit = card_context.get("acceptance_criteria") or []
            ver = card_context.get("verification_command") or ""
            if crit:
                role_parts.append("ATOMIC CARD ACCEPTANCE CRITERIA:\n" + "\n".join(f"- {c}" for c in crit))
            if ver:
                role_parts.append(f"VERIFICATION CHECK: {ver}")
        system_prompt = "\n\n".join(role_parts) + "\n\n" + system_prompt

    messages = [{"role": "system", "content": system_prompt}]
    if history:
        messages.extend(history)
    messages.append({"role": "user", "content": prompt})

    tools = [
        {
            "type": "function",
            "function": {
                "name": "tool_list_preapproved_project_credentials",
                "description": "List credential titles and types belonging to a preapproved project folder.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "project_name": { "type": "string", "description": "Name of preapproved project folder" }
                    },
                    "required": ["project_name"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "tool_get_credential_secret",
                "description": "Retrieve secret (password, API key, or custom fields) for a credential in a preapproved project folder.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "credential_id": { "type": "string", "description": "Vaultwarden cipher ID" },
                        "project_name": { "type": "string", "description": "Name of preapproved project folder" }
                    },
                    "required": ["credential_id", "project_name"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "tool_add_project_credential",
                "description": "Add or store a new credential (password, API key, secret, notes) into a Vaultwarden project folder.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "project_name": { "type": "string", "description": "Target project folder name" },
                        "title": { "type": "string", "description": "Title or name for the credential" },
                        "username": { "type": "string", "description": "Username or login handle (optional)" },
                        "password": { "type": "string", "description": "Password string (optional)" },
                        "website_url": { "type": "string", "description": "Website or service URL (optional)" },
                        "api_key": { "type": "string", "description": "API key string (optional)" },
                        "secret_key": { "type": "string", "description": "Secret key string (optional)" },
                        "notes": { "type": "string", "description": "Notes or description (optional)" },
                        "custom_fields": { "type": "object", "description": "Key-value mapping of custom metadata (optional)" }
                    },
                    "required": ["project_name", "title"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "tool_retrieve_source",
                "description": "Fetch and extract a web page, government publication, direct PDF link, CSV, JSON, or XML dataset with automatic official alternate-format recovery and 4-stage retrieval diagnostics.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Target HTTP/HTTPS URL to load and extract" },
                        "expected_records": { "type": "integer", "description": "Optional expected number of records/rows (e.g. 30 supplier rows)" },
                        "try_alternate_formats": { "type": "boolean", "description": "Whether to try official alternate formats (HTML, CSV, JSON, XML, PDF) on failure or incomplete extraction (default true)" }
                    },
                    "required": ["url"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "tool_search_web",
                "description": "Search official public sources and web indexes via the Hive Research API with structured retrieval diagnostics.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search query string" },
                        "max_results": { "type": "integer", "description": "Maximum search results to return (default 5)" },
                        "expected_records": { "type": "integer", "description": "Optional expected number of records/entries" }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "tool_verify_code_mutations",
                "description": "Run the same Python test suite against original code and deliberately broken copies (e.g., flipping first-record-wins to last-record-wins), returning runner-captured command, exit code, runtime_ms, test counts, and assertion-tied explanations.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "module_name": { "type": "string", "description": "Python module name under test (default 'subject')" },
                        "source_code": { "type": "string", "description": "Original Python source code" },
                        "test_code": { "type": "string", "description": "Optional unittest module source code (omit for single-file --self-test)" },
                        "custom_mutants": {
                            "type": "array",
                            "description": "Optional list of custom deliberately broken copies [{id, category, description, mutated_line, mutated_code}]",
                            "items": { "type": "object" }
                        },
                        "max_auto_mutants": { "type": "integer", "description": "Max auto-generated AST broken copies (default 4)" }
                    },
                    "required": ["source_code"]
                }
            }
        }
    ]

    if ephemeral:
        # Strip server-side Vaultwarden tools in ephemeral zero-retention mode
        _vault_tool_names = {
            "tool_list_preapproved_project_credentials",
            "tool_get_credential_secret",
            "tool_add_project_credential",
        }
        tools = [t for t in tools if t.get("function", {}).get("name") not in _vault_tool_names]

    headers = {
        "Content-Type": "application/json",
        "Authorization": f"Bearer {HERMES_API_KEY}"
    }
    active_profile = (profile or "").strip().lower()
    if active_profile:
        headers["X-Hermes-Profile"] = active_profile
    if ephemeral:
        headers["X-Hermes-Ephemeral"] = "true"
        headers["X-Ephemeral-Purge"] = "true"
    elif task_id and str(task_id).strip():
        safe_user = re.sub(r"[^a-zA-Z0-9._-]", "_", str(user_name or "user"))[:40]
        headers["X-Hermes-Session-Id"] = str(task_id).strip()
        headers["X-Hermes-Session-Key"] = f"{safe_user}:{str(task_id).strip()}"

    added_credential_success = False

    async with httpx.AsyncClient(timeout=600.0) as client:
        try:
            for turn in range(5):
                payload = {
                    "model": "nous-hermes",
                    "messages": messages,
                    "temperature": 0.3,
                    "max_tokens": 3000,
                    "tools": tools
                }
                if ephemeral:
                    logger.info(f"Delegating ephemeral task turn {turn+1} to Hermes Gateway (zero_retention=true)...")
                else:
                    logger.info(f"Delegating task turn {turn+1} to Hermes Gateway at {HERMES_URL} (project={active_project_str or 'none'})...")
                resp = await client.post(HERMES_URL, json=payload, headers=headers)
                if resp.status_code != 200:
                    if ephemeral:
                        logger.warning(f"Hermes Gateway returned status {resp.status_code} (ephemeral body suppressed)")
                        return f"[ERROR] Hermes Gateway returned status {resp.status_code}"
                    err_msg = f"Hermes Gateway returned status {resp.status_code}: {resp.text}"
                    logger.warning(err_msg)
                    return f"[ERROR] {err_msg}"

                data = resp.json()
                choice = data["choices"][0]["message"]

                tool_calls = choice.get("tool_calls")
                if not tool_calls:
                    raw_res = choice.get("content", "") or "Task completed."
                    clean_res = sanitize_user_output(raw_res)
                    clean_res = _apply_vault_hallucination_guard(clean_res, has_active_project, added_credential_success)
                    clean_res = enforce_output_discipline(prompt, clean_res)
                    return clean_res

                clean_choice = dict(choice)
                if clean_choice.get("content") is None:
                    clean_choice["content"] = ""
                messages.append(clean_choice)

                for tc in tool_calls:
                    fn_name = tc.get("function", {}).get("name", "")
                    call_id = tc.get("id", "call_1")
                    try:
                        args = json.loads(tc.get("function", {}).get("arguments", "{}"))
                    except Exception:
                        args = {}

                    is_list = fn_name in ("tool_list_preapproved_project_credentials", "list_preapproved_project_credentials", "vaultwarden__list_preapproved_project_credentials")
                    is_get = fn_name in ("tool_get_credential_secret", "get_credential_secret", "vaultwarden__get_credential_secret")
                    is_add = fn_name in ("tool_add_project_credential", "add_project_credential", "vaultwarden__add_project_credential")
                    is_retrieve = fn_name in ("tool_retrieve_source", "retrieve_source")
                    is_search = fn_name in ("tool_search_web", "search_web")
                    is_verify_mutations = fn_name in ("tool_verify_code_mutations", "verify_code_mutations")

                    # Never log raw argument values in ephemeral mode or for credential/vault tools
                    if ephemeral or is_list or is_get or is_add:
                        arg_keys = sorted(args.keys()) if isinstance(args, dict) else []
                        logger.info(f"Routa executing tool '{fn_name}' (arg_keys={arg_keys})...")
                    else:
                        logger.info(f"Routa executing tool '{fn_name}' with args {args}...")

                    if ephemeral and (is_list or is_get or is_add):
                        res = {
                            "status": "error",
                            "message": "Server-side Vaultwarden access is disabled in ephemeral zero-retention mode."
                        }
                    elif is_list and tool_list_preapproved_project_credentials:
                        pname = args.get("project_name") or active_project_str
                        res = tool_list_preapproved_project_credentials(pname)
                    elif is_get and tool_get_credential_secret:
                        pname = args.get("project_name") or active_project_str
                        res = tool_get_credential_secret(args.get("credential_id", ""), pname)
                    elif is_add:
                        target_pname = args.get("project_name") or active_project_str
                        if not target_pname and not has_active_project:
                            res = {
                                "status": "error",
                                "message": "Cannot save credential: No active project is associated with this chat session. Please select a project first."
                            }
                        elif tool_add_project_credential:
                            res = tool_add_project_credential(
                                project_name=target_pname,
                                title=args.get("title", ""),
                                username=args.get("username"),
                                password=args.get("password"),
                                website_url=args.get("website_url"),
                                api_key=args.get("api_key"),
                                secret_key=args.get("secret_key"),
                                notes=args.get("notes"),
                                custom_fields=args.get("custom_fields")
                            )
                            if isinstance(res, dict) and res.get("status") == "success":
                                added_credential_success = True
                        else:
                            res = {"status": "error", "message": "tool_add_project_credential not available."}
                    elif is_retrieve:
                        target_url = str(args.get("url") or "").strip()
                        if not target_url:
                            res = {"status": "error", "message": "Missing required 'url' parameter."}
                        else:
                            res = await retrieve_source_with_diagnostics(
                                url=target_url,
                                expected_records=args.get("expected_records"),
                                try_alternate_formats=bool(args.get("try_alternate_formats", True)),
                            )
                            if retrieval_log is not None:
                                retrieval_log.append(res)
                    elif is_search:
                        q = str(args.get("query") or "").strip()
                        if not q:
                            res = {"status": "error", "message": "Missing required 'query' parameter."}
                        else:
                            res = await search_web_with_diagnostics(
                                query=q,
                                max_results=int(args.get("max_results") or 5),
                                expected_records=args.get("expected_records"),
                            )
                            if retrieval_log is not None:
                                retrieval_log.append(res)
                    elif is_verify_mutations:
                        src_code = str(args.get("source_code") or "")
                        if not src_code.strip():
                            res = {"status": "error", "message": "Missing required 'source_code' parameter."}
                        else:
                            res = await verify_code_mutations(
                                source_code=src_code,
                                test_code=str(args.get("test_code") or ""),
                                module_name=str(args.get("module_name") or "subject"),
                                custom_mutants=args.get("custom_mutants"),
                                max_auto_mutants=int(args.get("max_auto_mutants") or 4),
                            )
                    else:
                        res = {"error": f"Tool '{fn_name}' not available or unknown"}

                    messages.append({
                        "role": "tool",
                        "tool_call_id": call_id,
                        "name": fn_name,
                        "content": json.dumps(res)
                    })

            raw_res = choice.get("content") or "Task completed."
            clean_res = sanitize_user_output(raw_res)
            clean_res = _apply_vault_hallucination_guard(clean_res, has_active_project, added_credential_success)
            clean_res = enforce_output_discipline(prompt, clean_res)
            return clean_res

        except Exception as e:
            err_msg = f"Hermes Gateway connection failed: {e}"
            logger.error(err_msg)
            return f"[ERROR] {err_msg}"


# Guardrails Engine Evaluator
GUARDRAILS_UNVERIFIED_RESULT: Dict[str, Any] = {
    "status": "UNAVAILABLE",
    "filtered_content": None,
    "refusal_reason": "Guardrails Engine could not verify this output; release withheld.",
    "retry_prompt": None,
}


async def evaluate_guardrails(query: str, agent_response: str) -> Dict[str, Any]:
    eval_url = f"{GUARDRAILS_URL}/api/guardrails/evaluate"
    payload = {
        "query": query,
        "response": agent_response,
        "tier": "T3",
        "max_retries": 2
    }
    async with httpx.AsyncClient(timeout=30.0) as client:
        try:
            resp = await client.post(eval_url, json=payload)
        except Exception as e:
            logger.warning(f"Guardrails Engine unavailable ({e}). Withholding unverified output.")
            return dict(GUARDRAILS_UNVERIFIED_RESULT)
        if resp.status_code != 200:
            logger.warning(f"Guardrails Engine returned status {resp.status_code}. Withholding unverified output.")
            return dict(GUARDRAILS_UNVERIFIED_RESULT)
        try:
            data = resp.json()
        except Exception as e:
            logger.warning(f"Guardrails Engine returned invalid JSON ({e}). Withholding unverified output.")
            return dict(GUARDRAILS_UNVERIFIED_RESULT)
        if not isinstance(data, dict) or not isinstance(data.get("status"), str):
            logger.warning("Guardrails Engine returned a malformed verdict. Withholding unverified output.")
            return dict(GUARDRAILS_UNVERIFIED_RESULT)
        return data

async def classify_tier3_summary(filtered_content: str) -> Optional[Dict[str, Any]]:
    classify_url = f"{GUARDRAILS_URL}/api/guardrails/classify-tier3"
    async with httpx.AsyncClient(timeout=15.0) as client:
        try:
            resp = await client.post(classify_url, json={"filtered_content": filtered_content})
            if resp.status_code == 200:
                return resp.json()
        except Exception as e:
            logger.warning(f"Failed to classify Tier 3 summary: {e}")
    return None

# Endpoints
@app.get("/health")
async def health_check():
    red_status = await check_hive_pause_state()
    return {
        "status": "ok",
        "service": "routa-t3-gateway",
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "database": T3_DB_PATH,
        "routa_api_url": ROUTA_API_URL,
        "hermes_url": HERMES_URL,
        "guardrails_url": GUARDRAILS_URL,
        "coordinator_url": COORDINATOR_URL,
        "hive_monitor_url": HIVE_MONITOR_URL,
        "hive_paused": bool(red_status.get("hive_paused", False)),
    }

@app.get("/api/v1/capabilities")
async def get_system_capabilities(
    prompt: Optional[str] = None,
    framework: str = "hermes",
    refresh: bool = False,
    required: Optional[str] = None,
):
    """Live capability discovery across Hermes (/v1/skills, /v1/toolsets, /health/detailed), Go A2A Agent Cards, Vaultwarden, and Guardrails."""
    req_caps = [c.strip() for c in (required or "").split(",") if c.strip()] if required else None
    return await verify_system_capabilities(
        framework=framework,
        prompt=prompt,
        force_refresh=refresh,
        required_capabilities=req_caps,
    )


@app.get("/api/v1/security/overview")
async def get_security_overview():
    """Aggregate live Security Agent, Queen Oversight, Hive Integrity Monitor, and Coder Crew status over mTLS."""
    async def _mtls_get(client: httpx.AsyncClient, url: str) -> Dict[str, Any]:
        try:
            r = await client.get(url)
            try:
                data = r.json()
            except Exception:
                data = {"raw": r.text[:300]}
            return {"ok": r.status_code < 400, "http_status": r.status_code, "data": data}
        except Exception as e:
            return {"ok": False, "http_status": 0, "error": str(e)}

    async with _agents_mtls_client(timeout=6.0) as client:
        sec_status, sec_health, coord_status, hive_procs, coder_health = await asyncio.gather(
            _mtls_get(client, f"{A2A_AGENT_ENDPOINTS['security']}/security/status"),
            _mtls_get(client, f"{A2A_AGENT_ENDPOINTS['security']}/health"),
            _mtls_get(client, f"{COORDINATOR_URL}/redundancy/status"),
            _mtls_get(client, f"{HIVE_MONITOR_URL}/processes"),
            _mtls_get(client, f"{A2A_AGENT_ENDPOINTS['coder_crew']}/health"),
        )

    return {
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "security_agent": sec_status["data"] if sec_status["ok"] else sec_health.get("data") or {"status": "unreachable", "error": sec_status.get("error")},
        "security_scanner_supported": sec_status["ok"],
        "queen_redundancy": coord_status.get("data") if coord_status["ok"] else {"status": "unreachable", "error": coord_status.get("error")},
        "hive_monitor": hive_procs.get("data") if hive_procs["ok"] else {"status": "unreachable", "error": hive_procs.get("error")},
        "coder_crew": coder_health.get("data") if coder_health["ok"] else {"status": "unreachable", "error": coder_health.get("error")},
    }


SECURITY_PROXY_SCAN_TIMEOUT_SEC = float(os.getenv("SECURITY_PROXY_SCAN_TIMEOUT_SEC", "30"))
SECURITY_PROXY_REMEDIATE_TIMEOUT_SEC = float(os.getenv("SECURITY_PROXY_REMEDIATE_TIMEOUT_SEC", "640"))


def _extract_security_agent_error(resp: httpx.Response, fallback_prefix: str) -> str:
    try:
        data = resp.json()
        if isinstance(data, dict):
            msg = data.get("error") or data.get("detail") or data.get("message")
            if isinstance(msg, str) and msg.strip():
                return msg.strip()[:400]
    except Exception:
        pass
    raw = (resp.text or "").strip()
    return raw[:400] if raw else f"{fallback_prefix} (HTTP {resp.status_code})"


@app.post("/api/v1/security/scan")
async def trigger_security_scan(payload: Optional[Dict[str, Any]] = None):
    """Trigger an active Security Agent vulnerability posture scan (and optional auto-remediation via Routa)."""
    body = payload or {}
    timeout_sec = (
        SECURITY_PROXY_REMEDIATE_TIMEOUT_SEC
        if bool(body.get("auto_remediate"))
        else SECURITY_PROXY_SCAN_TIMEOUT_SEC
    )
    async with _agents_mtls_client(timeout=timeout_sec) as client:
        try:
            resp = await client.post(f"{A2A_AGENT_ENDPOINTS['security']}/security/scan", json=body)
            if resp.status_code < 400:
                return resp.json()
            raise HTTPException(
                status_code=resp.status_code,
                detail=_extract_security_agent_error(resp, "Security Agent scan failed"),
            )
        except HTTPException:
            raise
        except Exception as e:
            raise HTTPException(status_code=502, detail=f"Security Agent scan unavailable: {e}")


@app.post("/api/v1/security/remediate")
async def trigger_security_remediation(payload: Dict[str, Any]):
    """Delegate vulnerability remediation to Security Agent -> Routa Security Trigger pipeline."""
    async with _agents_mtls_client(timeout=SECURITY_PROXY_REMEDIATE_TIMEOUT_SEC) as client:
        try:
            resp = await client.post(f"{A2A_AGENT_ENDPOINTS['security']}/security/remediate", json=payload)
            if resp.status_code < 400:
                return resp.json()
            raise HTTPException(
                status_code=resp.status_code,
                detail=_extract_security_agent_error(resp, "Security Agent remediation failed"),
            )
        except HTTPException:
            raise
        except Exception as e:
            raise HTTPException(status_code=502, detail=f"Security Agent remediation unavailable: {e}")


@app.post("/api/v1/security/report_missed")
async def report_missed_vulnerability_to_queen(payload: Dict[str, Any]):
    """Forward independent external missed-vulnerability telemetry to Queen Coordinator."""
    async with _agents_mtls_client(timeout=10.0) as client:
        try:
            resp = await client.post(f"{COORDINATOR_URL}/redundancy/security/report_missed", json=payload)
            if resp.status_code < 400:
                return resp.json()
            raise HTTPException(status_code=resp.status_code, detail=resp.text[:300])
        except HTTPException:
            raise
        except Exception as e:
            raise HTTPException(status_code=502, detail=f"Coordinator missed-vulnerability report failed: {e}")

@app.get("/api/v1/specialists")
async def list_live_hive_specialists():
    """Return the always-fresh merged catalog of Hive specialists (disk YAMLs + live Routa API)."""
    catalog = await discover_routa_specialists()
    return {
        "specialists": list(catalog.values()),
        "total": len(catalog),
    }


@app.get("/api/v1/hive/parity")
async def get_hive_parity_audit():
    """Proxy Andor's Routa specialist <-> Hermes profile parity audit from Hive Integrity Monitor."""
    try:
        async with _agents_mtls_client(timeout=6.0) as client:
            resp = await client.get(f"{HIVE_MONITOR_URL}/audit/parity")
            data = resp.json()
            data["source"] = "hive_integrity_monitor"
            return data
    except Exception as exc:
        logger.warning(f"Hive Integrity Monitor /audit/parity unreachable ({exc}); returning local fallback parity check.")
        local_specs = load_local_specialists()
        skip_non_hive = {"routa", "backlog-refiner", "crafter", "developer", "gate", "issue-refiner"}
        hive_specs = sorted(k for k in local_specs.keys() if k not in skip_non_hive)
        hermes_caps = await discover_hermes_capabilities(force_refresh=True)
        hermes_profiles = sorted(
            p["name"] for p in (hermes_caps.get("profiles") or [])
            if isinstance(p, dict) and p.get("name") and not p.get("is_default")
        )
        missing = sorted(set(hive_specs) - set(hermes_profiles))
        orphaned = sorted(set(hermes_profiles) - set(hive_specs))
        return {
            "passed": len(hive_specs) > 0 and len(missing) == 0 and len(orphaned) == 0,
            "hive_specialists": hive_specs,
            "hermes_profiles": hermes_profiles,
            "paired_count": len(set(hive_specs) & set(hermes_profiles)),
            "missing_hermes_profiles": missing,
            "orphaned_hermes_profiles": orphaned,
            "policy_violations": [],
            "source": "routa_local_fallback",
        }


@app.get("/api/v1/frameworks")
async def list_frameworks():
    return {
        "frameworks": [
            {
                "id": "hermes",
                "name": "Hermes Agentic Framework",
                "status": "active",
                "endpoint": HERMES_URL,
                "description": "Nous Hermes OpenAI-compatible deep reasoning agent framework."
            },
            {
                "id": "opencode",
                "name": "OpenCode ACP Agent",
                "status": "active",
                "endpoint": "acp://opencode",
                "description": "ACP native open source coding agent."
            }
        ]
    }

@app.delete("/api/v1/t3/users/{user_name}")
async def delete_user_t3_tasks(
    user_name: str,
    x_internal_token: Optional[str] = Header(default=None, alias="X-Internal-Token"),
):
    """Purge all non-ephemeral T3 delegated task records for a deleted user (Privacy Policy Sec. 6 & 7)."""
    expected = (INTERNAL_SERVICE_TOKEN or "local-dev-token").strip()
    provided = (x_internal_token or "").strip()
    if not expected or not provided or not hmac.compare_digest(provided, expected):
        raise HTTPException(status_code=401, detail="Unauthorized: valid X-Internal-Token required")

    target = (user_name or "").strip()
    if not target:
        raise HTTPException(status_code=400, detail="Missing user_name")

    try:
        conn = _open_t3_db()
        cursor = conn.cursor()
        cursor.execute(
            "DELETE FROM t3_delegated_tasks WHERE LOWER(user_name) = LOWER(?)",
            (target,),
        )
        deleted_count = cursor.rowcount if cursor.rowcount is not None else 0
        conn.commit()
        conn.close()
        logger.info(f"Purged {deleted_count} T3 task record(s) for deleted account.")
        return {"success": True, "deleted_tasks": deleted_count}
    except Exception as e:
        raise HTTPException(status_code=500, detail=str(e))

@app.get("/api/v1/t3/tasks")
async def list_tasks(user_name: Optional[str] = None, workspace_id: Optional[str] = None):
    try:
        conn = _open_t3_db()
        cursor = conn.cursor()
        clauses = []
        params: List[Any] = []
        if user_name:
            clauses.append("user_name = ?")
            params.append(user_name)
        if workspace_id:
            clauses.append("workspace_id = ?")
            params.append(workspace_id)
        where_sql = f" WHERE {' AND '.join(clauses)}" if clauses else ""
        cursor.execute(
            f"SELECT task_id, workspace_id, prompt, user_name, framework, status, current_iteration, created_at, updated_at FROM t3_delegated_tasks{where_sql} ORDER BY created_at DESC LIMIT 50",
            tuple(params),
        )
        rows = cursor.fetchall()
        conn.close()
        tasks = []
        for r in rows:
            tasks.append({
                "task_id": r[0],
                "workspace_id": r[1],
                "prompt": r[2],
                "user_name": r[3],
                "framework": r[4],
                "status": r[5],
                "current_iteration": r[6],
                "created_at": r[7],
                "updated_at": r[8]
            })
        return {"tasks": tasks, "total": len(tasks)}
    except Exception as e:
        raise HTTPException(status_code=500, detail=str(e))

_ephemeral_session_plans: Dict[str, Dict[str, Any]] = {}


def _save_session_plan(plan: Dict[str, Any], ephemeral: bool = False) -> None:
    if ephemeral:
        _ephemeral_session_plans[plan["plan_id"]] = dict(plan)
        return
    now = datetime.now(timezone.utc).isoformat()
    conn = _open_t3_db()
    try:
        conn.execute(
            """
            INSERT OR REPLACE INTO t3_session_plans
            (plan_id, workspace_id, user_name, prompt, mode, status, cards_json, refiner_report_json,
             feedback_history_json, project_name, workspace_path, created_at, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            """,
            (
                plan["plan_id"],
                plan.get("workspace_id") or "default",
                plan.get("user_name") or "user",
                plan.get("prompt") or "",
                plan.get("mode") or "debug",
                plan.get("status") or "AWAITING_APPROVAL",
                json.dumps(plan.get("cards") or []),
                json.dumps(plan.get("refiner_report") or {}),
                json.dumps(plan.get("feedback_history") or []),
                plan.get("project_name"),
                plan.get("workspace_path"),
                plan.get("created_at") or now,
                now,
            ),
        )
        conn.commit()
    finally:
        conn.close()


def _load_session_plan(plan_id: str) -> Optional[Dict[str, Any]]:
    if plan_id in _ephemeral_session_plans:
        return dict(_ephemeral_session_plans[plan_id])
    conn = _open_t3_db()
    try:
        row = conn.execute(
            """
            SELECT plan_id, workspace_id, user_name, prompt, mode, status, cards_json,
                   refiner_report_json, feedback_history_json, project_name, workspace_path,
                   created_at, updated_at
            FROM t3_session_plans WHERE plan_id = ?
            """,
            (plan_id,),
        ).fetchone()
        if not row:
            return None
        return {
            "plan_id": row[0],
            "workspace_id": row[1],
            "user_name": row[2],
            "prompt": row[3],
            "mode": row[4],
            "status": row[5],
            "cards": json.loads(row[6] or "[]"),
            "refiner_report": json.loads(row[7] or "{}"),
            "feedback_history": json.loads(row[8] or "[]"),
            "project_name": row[9],
            "workspace_path": row[10],
            "created_at": row[11],
            "updated_at": row[12],
            "ephemeral": False,
        }
    finally:
        conn.close()


async def _propose_cards_with_coordinator_llm(
    prompt: str,
    catalog: Dict[str, Dict[str, Any]],
    is_live: bool,
) -> Optional[List[Dict[str, Any]]]:
    """Use Routa Coordinator prompt (`routa.yaml`) via Hermes to propose atomic JSON cards."""
    local_specs = load_local_specialists()
    routa_prompt = (local_specs.get("routa") or {}).get("system_prompt") or (
        "Never collapse work into 3 generic phase cards. Create one atomic Kanban card per independent "
        "module, service, or user flow with acceptance criteria (<=5) and verification command."
    )
    roster_lines = [
        f"- {sid}: {spec.get('name', sid)} ({spec.get('specialist_title', spec.get('role', ''))}) — {spec.get('description', '')}"
        for sid, spec in catalog.items()
    ]
    planner_prompt = (
        f"{routa_prompt}\n\nAVAILABLE HIVE SPECIALISTS:\n" + "\n".join(roster_lines) + "\n\n"
        "Return ONLY a JSON array of atomic cards. Each card object MUST have:\n"
        '{"title": str, "objective": str, "module": str, "specialist_id": str, '
        '"acceptance_criteria": [str, ... (1 to 5 items)], "verification_command": str, "depends_on": [str]}\n'
        f"USER REQUEST:\n{prompt}"
    )
    raw = await call_hermes_framework(
        prompt=planner_prompt,
        user_name="routa-coordinator",
        history=[],
        profile="nefertiti",
        specialist_name="Routa Coordinator",
        ephemeral=True,
    )
    if isinstance(raw, str) and not raw.startswith("[ERROR]"):
        return parse_llm_proposed_cards_json(raw)
    return None


@app.post("/api/v1/t3/plan")
async def create_session_plan(req: T3PlanRequest):
    """
    Coordinator / Session Mode Planning Endpoint:
    Decomposes a prompt into atomic Kanban cards (enforced by Backlog Refiner)
    WITHOUT creating any Kanban cards yet. Returns proposed cards + formatted
    chat proposal for natural-language user feedback and approval.
    """
    plan_id = str(uuid.uuid4())
    is_ephemeral = bool(req.ephemeral)
    plan_mode = "live" if is_ephemeral else (req.mode or "debug").lower()
    is_live = (plan_mode != "debug")
    catalog = await discover_routa_specialists()

    raw_cards: Optional[List[Dict[str, Any]]] = None
    if req.use_llm:
        try:
            raw_cards = await _propose_cards_with_coordinator_llm(req.prompt, catalog, is_live=is_live)
        except Exception as exc:
            logger.debug(f"Coordinator LLM planning fell back to deterministic decomposer: {exc}")

    if raw_cards:
        cards, refiner_report = enforce_backlog_refiner_rules(raw_cards, is_live=is_live, catalog=catalog)
    else:
        cards = decompose_goal_atomic(
            prompt=req.prompt,
            is_live=is_live,
            catalog=catalog,
            explicit_specialist=req.specialist_id,
        )
        cards, refiner_report = enforce_backlog_refiner_rules(cards, is_live=is_live, catalog=catalog)

    now = datetime.now(timezone.utc).isoformat()
    plan = {
        "plan_id": plan_id,
        "workspace_id": "ephemeral" if is_ephemeral else (req.workspace_id or "default"),
        "user_name": req.user_name or "user",
        "prompt": req.prompt,
        "mode": plan_mode,
        "status": "AWAITING_APPROVAL",
        "cards": cards,
        "refiner_report": refiner_report,
        "feedback_history": [],
        "project_name": None if is_ephemeral else req.project_name,
        "workspace_path": req.workspace_path,
        "created_at": now,
        "updated_at": now,
        "ephemeral": is_ephemeral,
    }
    _save_session_plan(plan, ephemeral=is_ephemeral)
    return {
        "plan_id": plan_id,
        "status": "AWAITING_APPROVAL",
        "kanban_cards_created": False,
        "cards": cards,
        "refiner_report": refiner_report,
        "chat_proposal": format_plan_proposal_for_chat(plan_id, cards, refiner_report),
    }


@app.get("/api/v1/t3/plan/{plan_id}")
async def get_session_plan(plan_id: str):
    plan = _load_session_plan(plan_id)
    if not plan:
        raise HTTPException(status_code=404, detail=f"Session plan '{plan_id}' not found")
    return {
        "plan_id": plan["plan_id"],
        "status": plan["status"],
        "cards": plan["cards"],
        "refiner_report": plan.get("refiner_report") or {},
        "feedback_history": plan.get("feedback_history") or [],
        "chat_proposal": format_plan_proposal_for_chat(plan["plan_id"], plan["cards"], plan.get("refiner_report")),
    }


@app.post("/api/v1/t3/plan/{plan_id}/feedback")
async def submit_session_plan_feedback(plan_id: str, req: T3PlanFeedbackRequest):
    """Accept natural-language chat feedback (approve, revise, or cancel) on a proposed atomic plan."""
    plan = _load_session_plan(plan_id)
    if not plan:
        raise HTTPException(status_code=404, detail=f"Session plan '{plan_id}' not found")
    if plan["status"] in ("EXECUTED", "CANCELLED"):
        raise HTTPException(status_code=409, detail=f"Session plan '{plan_id}' is already {plan['status']}")

    intent = interpret_plan_feedback(req.message)
    fb_hist = list(plan.get("feedback_history") or [])
    fb_hist.append({
        "user": req.user_name or plan.get("user_name") or "user",
        "message": req.message,
        "intent": intent,
        "timestamp": datetime.now(timezone.utc).isoformat(),
    })
    plan["feedback_history"] = fb_hist

    if intent == "cancel":
        plan["status"] = "CANCELLED"
        _save_session_plan(plan, ephemeral=bool(plan.get("ephemeral")))
        return {
            "plan_id": plan_id,
            "intent": "cancel",
            "status": "CANCELLED",
            "kanban_cards_created": False,
            "cards": plan["cards"],
            "chat_proposal": "Plan cancelled. No Kanban cards were created.",
        }

    if intent == "approve":
        plan["status"] = "APPROVED"
        _save_session_plan(plan, ephemeral=bool(plan.get("ephemeral")))
        if req.auto_execute:
            exec_resp = await approve_and_execute_session_plan(
                plan_id,
                T3PlanApproveRequest(user_name=req.user_name or plan.get("user_name") or "user", execute=True),
            )
            return {
                "plan_id": plan_id,
                "intent": "approve",
                "status": "EXECUTED",
                "kanban_cards_created": not bool(plan.get("ephemeral")),
                "execution": exec_resp,
            }
        return {
            "plan_id": plan_id,
            "intent": "approve",
            "status": "APPROVED",
            "kanban_cards_created": False,
            "cards": plan["cards"],
            "chat_proposal": "Plan approved. Ready to create atomic Kanban cards and delegate execution.",
        }

    # Natural-language revision -> revise proposed cards & re-run Backlog Refiner
    catalog = await discover_routa_specialists()
    is_live = (str(plan.get("mode") or "debug").lower() != "debug")
    revised_cards, refiner_report = apply_natural_language_plan_revision(
        cards=plan["cards"],
        feedback=req.message,
        is_live=is_live,
        catalog=catalog,
    )
    plan["cards"] = revised_cards
    plan["refiner_report"] = refiner_report
    plan["status"] = "AWAITING_APPROVAL"
    _save_session_plan(plan, ephemeral=bool(plan.get("ephemeral")))
    return {
        "plan_id": plan_id,
        "intent": "revise",
        "status": "AWAITING_APPROVAL",
        "kanban_cards_created": False,
        "cards": revised_cards,
        "refiner_report": refiner_report,
        "chat_proposal": format_plan_proposal_for_chat(plan_id, revised_cards, refiner_report),
    }


@app.post("/api/v1/t3/plan/{plan_id}/approve")
async def approve_and_execute_session_plan(plan_id: str, req: Optional[T3PlanApproveRequest] = None):
    """Materialize approved atomic Kanban cards and execute them via their assigned Hive specialists."""
    plan = _load_session_plan(plan_id)
    if not plan:
        raise HTTPException(status_code=404, detail=f"Session plan '{plan_id}' not found")
    if plan["status"] == "CANCELLED":
        raise HTTPException(status_code=409, detail=f"Session plan '{plan_id}' was cancelled")

    opts = req or T3PlanApproveRequest()
    plan["status"] = "EXECUTED" if opts.execute else "APPROVED"
    _save_session_plan(plan, ephemeral=bool(plan.get("ephemeral")))

    if not opts.execute:
        return {
            "plan_id": plan_id,
            "status": "APPROVED",
            "cards": plan["cards"],
        }

    exec_req = T3ExecutionRequest(
        prompt=plan["prompt"],
        user_name=opts.user_name or plan.get("user_name") or "user",
        workspace_id=plan.get("workspace_id") or "default",
        framework=opts.framework or "hermes",
        history=opts.history or [],
        max_retries=opts.max_retries or 3,
        project_name=plan.get("project_name"),
        mode=opts.mode or plan.get("mode") or "live",
        workspace_path=plan.get("workspace_path"),
        ephemeral=bool(plan.get("ephemeral")),
        approved_cards=plan["cards"],
        plan_id=plan_id,
    )
    return await execute_t3_task(exec_req)


@app.post("/api/v1/t3/execute", response_model=T3ExecutionResponse)
async def execute_t3_task(req: T3ExecutionRequest):
    t0 = datetime.now()
    task_id = str(uuid.uuid4())
    is_ephemeral = bool(req.ephemeral)
    req_mode = "live" if is_ephemeral else (req.mode or "live").lower()
    trigger_source = (req.trigger_source or "tier3_request").strip().lower()
    if trigger_source not in ("tier3_request", "security_trigger"):
        trigger_source = "tier3_request"
    if is_ephemeral:
        logger.info(f"Received Ephemeral T3 Execution Request task_id={task_id} mode={req_mode} trigger={trigger_source} prompt_len={len(req.prompt)}")
    else:
        logger.info(f"Received T3 Execution Request task_id={task_id} mode={req_mode} trigger={trigger_source} prompt='{req.prompt[:60]}...'")

    # core.png Gate: Enforce "Pause Hive Activity Immediately" before executing Tier 3 work
    red_status = await check_hive_pause_state()
    if red_status.get("hive_paused"):
        ps = red_status.get("pause_state") or {}
        reason = ps.get("reason") or "Active Hive integrity/security remediation in progress"
        logger.warning(f"Rejecting T3 task {task_id}: HIVE_PAUSED ({reason})")
        raise HTTPException(
            status_code=503,
            detail=f"HIVE_PAUSED: Hive activity is currently paused ({reason}). Retry once remediation completes."
        )

    # Register task with Hive Integrity Monitor (core.png: Continuous Real-Time System Audit)
    await hive_monitor_post("/processes/register", {
        "id": task_id,
        "name": f"T3 Execution ({req.framework})",
        "target_agent": req.framework or "hermes",
        "trigger_source": trigger_source,
        "stall_timeout_sec": 60,
        "max_duration_sec": 660,
    })

    # Background mid-task heartbeat task so normal >10s Hermes/Guardrails runs never false-stall
    hb_state: Dict[str, Any] = {"stage": "initializing", "iteration": 1}
    hb_stop = asyncio.Event()

    async def _heartbeat_loop():
        while not hb_stop.is_set():
            try:
                await asyncio.wait_for(hb_stop.wait(), timeout=HIVE_HEARTBEAT_INTERVAL_SEC)
                break
            except asyncio.TimeoutError:
                await hive_monitor_post("/processes/heartbeat", {
                    "id": task_id,
                    "metadata": dict(hb_state),
                })

    hb_task = asyncio.create_task(_heartbeat_loop())
    process_finalized = False

    async def _maybe_update_task_in_db(*args, **kwargs):
        if is_ephemeral:
            return
        await update_task_in_db(*args, **kwargs)

    async def _maybe_update_kanban_step(*args, **kwargs):
        if is_ephemeral:
            return
        await update_kanban_step_status(*args, **kwargs)

    try:
        specialist_catalog = await discover_routa_specialists()

        if is_ephemeral:
            # Strict zero-retention ephemeral compute: zero Routa workspace provisioning,
            # zero t3_gateway.db writes, and zero routa.db Kanban persistence.
            effective_workspace_id = "ephemeral"
            hb_state["stage"] = "segmenting"
            if req.approved_cards:
                steps, _ = enforce_backlog_refiner_rules(req.approved_cards, is_live=True, catalog=specialist_catalog)
            else:
                steps = decompose_goal_atomic(
                    req.prompt,
                    is_live=True,
                    catalog=specialist_catalog,
                    explicit_specialist=req.specialist_id,
                )
            card_ids: Dict[str, Optional[str]] = {}
        else:
            # Resolve dedicated per-user Routa Kanban workspace instead of sharing 'default'
            effective_workspace_id = await resolve_user_workspace_id(
                requested_workspace_id=req.workspace_id,
                user_name=req.user_name,
                workspace_path=req.workspace_path,
            )

            # Step 1: Pre-agentic atomic task segmentation, Kanban card generation (via Routa API), & T3 DB persistence
            hb_state["stage"] = "segmenting"
            record_kwargs: Dict[str, Any] = {
                "task_id": task_id,
                "prompt": req.prompt,
                "user_name": req.user_name,
                "framework": req.framework,
                "workspace_id": effective_workspace_id,
                "status": "SEGMENTING",
                "max_retries": req.max_retries,
                "mode": req_mode,
            }
            if req.approved_cards:
                record_kwargs["approved_cards"] = req.approved_cards
            if req.specialist_id:
                record_kwargs["explicit_specialist"] = req.specialist_id
            steps, card_ids = await record_task_in_db(**record_kwargs)

        # Step 2: Capability & Context Verification (Stage 1)
        hb_state["stage"] = "capability_check"
        caps = await verify_system_capabilities(
            framework=req.framework,
            project_name=None if is_ephemeral else req.project_name,
            prompt=req.prompt,
            required_capabilities=req.required_capabilities,
            ephemeral=is_ephemeral,
        )
        hermes_info = caps.get("hermes") or {}
        dev_loop_invoked = False
        dev_loop_result: Optional[Dict[str, Any]] = None

        logger.info(
            f"Task {task_id}: Capability verification completed. Ready={caps['ready']} "
            f"(Hermes={caps['framework_reachable']} skills={hermes_info.get('skills_count', 0)} "
            f"toolsets={len(hermes_info.get('enabled_toolsets') or [])}, "
            f"A2A={caps.get('a2a_healthy_count', 0)}/{caps.get('a2a_total_count', 0)}, "
            f"missing={caps.get('missing_capabilities')})"
        )

        # core.png Branch: "No: Missing Agents/Tools" -> "Delegate Creation to Development Agent"
        # -> "Dev Agent Executes Dev Process: Builds & Tests Missing Agents / Tools"
        # -> "Return New Agents & Tools to Routa" -> "Delegate Tasks to Target Agents"
        missing_caps = list(caps.get("missing_capabilities") or [])
        if not caps["ready"] and missing_caps:
            dev_loop_invoked = True
            hb_state["stage"] = "dev_loop_creation"
            logger.warning(f"Task {task_id}: Missing capabilities {missing_caps}. Delegating creation to Development Agent (Coder Crew)...")
            await _maybe_update_task_in_db(task_id, status="BUILDING_MISSING_CAPABILITIES", iteration=1, main_card_id=card_ids.get("main"))

            dev_card_id: Optional[str] = None
            if not is_ephemeral:
                board_id = await resolve_routa_board_id(effective_workspace_id)
                try:
                    async with httpx.AsyncClient(timeout=10.0) as rclient:
                        dev_card_id = await routa_create_card(
                            client=rclient,
                            workspace_id=effective_workspace_id,
                            board_id=board_id,
                            column_id="dev",
                            title="[Live] DevLoop: Build & Test Missing Capabilities" if req_mode != "debug" else f"[Debug] DevLoop: Build {', '.join(missing_caps)[:60]}",
                            objective="Delegate creation & testing of missing agents/tools to Development Agent." if req_mode != "debug" else f"Build & test missing capabilities: {missing_caps}",
                            position=1,
                            parallel_group=task_id,
                            labels=["t3", req_mode, "dev-loop"],
                        )
                except Exception as ce:
                    logger.debug(f"Could not create DevLoop Kanban card: {ce}")

            dev_loop_result = await delegate_creation_to_dev_agent(
                task_id=task_id,
                prompt=req.prompt,
                framework=req.framework,
                missing_capabilities=missing_caps,
            )

            if not dev_loop_result.get("ok"):
                err_detail = f"[ERROR] Missing capabilities {missing_caps} could not be created/repaired by Development Agent: {dev_loop_result.get('error', 'unknown error')}"
                logger.error(f"Task {task_id}: DevLoop failed (missing={missing_caps})" if is_ephemeral else f"Task {task_id}: {err_detail}")
                await hive_monitor_post("/processes/error", {
                    "id": task_id,
                    "target_agent": "coder_crew",
                    "error": "dev_loop_failed" if is_ephemeral else err_detail,
                })
                process_finalized = True
                if dev_card_id:
                    await _maybe_update_kanban_step(dev_card_id, column_id="blocked", status="FAILED", comment=err_detail[:500])
                await _maybe_update_kanban_step(card_ids.get("s1"), column_id="blocked", status="FAILED", comment=err_detail[:500])
                await _maybe_update_task_in_db(
                    task_id=task_id,
                    status="FAILED",
                    iteration=1,
                    guardrails_status="SKIPPED",
                    final_response=err_detail,
                    error=err_detail,
                    main_card_id=card_ids.get("main"),
                )
                elapsed_ms = (datetime.now() - t0).total_seconds() * 1000.0
                sec_cb_delivered: Optional[bool] = None
                if trigger_source == "security_trigger":
                    sec_cb_delivered = await deliver_security_trigger_result(
                        callback_url=req.security_callback_url,
                        finding_id=req.finding_id,
                        task_id=task_id,
                        status="FAILED",
                        final_response=err_detail,
                    )
                return T3ExecutionResponse(
                    task_id=task_id,
                    workspace_id=effective_workspace_id,
                    status="FAILED",
                    framework=req.framework,
                    final_response=err_detail,
                    guardrails_status="SKIPPED",
                    iterations=1,
                    execution_time_ms=elapsed_ms,
                    mode=req_mode,
                    ephemeral=is_ephemeral,
                    trigger_source=trigger_source,
                    plan_steps=steps,
                    capabilities_verified=False,
                    dev_loop_invoked=True,
                    dev_loop_result=dev_loop_result,
                    security_callback_delivered=sec_cb_delivered,
                    discovered_capabilities={
                        "hermes_skills": [s["name"] for s in (hermes_info.get("skills") or [])],
                        "hermes_enabled_toolsets": hermes_info.get("enabled_toolsets") or [],
                        "a2a_healthy_count": caps.get("a2a_healthy_count", 0),
                        "a2a_total_count": caps.get("a2a_total_count", 0),
                        "task_matches": caps.get("task_matches"),
                        "inferred_capabilities": caps.get("inferred_capabilities") or [],
                        "missing_capabilities": missing_caps,
                    },
                    classified_summary=None,
                )

            if dev_card_id:
                await _maybe_update_kanban_step(
                    dev_card_id,
                    column_id="done",
                    status="COMPLETED",
                    comment=f"Dev Agent built & tested {len(dev_loop_result.get('created_skills') or [])} skills, recovered {len(dev_loop_result.get('recovered_agents') or [])} agents.",
                )

            # Re-verify capabilities after Dev Agent returns new agents/tools to Routa
            caps = await verify_system_capabilities(
                framework=req.framework,
                project_name=None if is_ephemeral else req.project_name,
                prompt=req.prompt,
                force_refresh=True,
                required_capabilities=req.required_capabilities,
                ephemeral=is_ephemeral,
            )
            hermes_info = caps.get("hermes") or {}

        caps_summary_prompt = format_capabilities_prompt_summary(caps)
        if dev_loop_invoked and dev_loop_result and dev_loop_result.get("created_skills"):
            created_names = [s.get("name", "") for s in dev_loop_result["created_skills"] if isinstance(s, dict)]
            caps_summary_prompt += f"\n- Newly Built & Tested Dev Agent Skills: {', '.join(created_names)}"

        if card_ids.get("s1"):
            await _maybe_update_kanban_step(
                card_ids.get("s1"),
                column_id="done",
                status="COMPLETED",
                comment=(
                    f"Capabilities verified: Hermes={caps['framework_reachable']} "
                    f"({hermes_info.get('skills_count', 0)} skills, {len(hermes_info.get('enabled_toolsets') or [])} toolsets), "
                    f"A2A={caps.get('a2a_healthy_count', 0)}/{caps.get('a2a_total_count', 0)} healthy, "
                    f"Vaultwarden={caps['vaultwarden_mcp']}, Guardrails={caps['guardrails_reachable']}, DevLoop={dev_loop_invoked}"
                )
            )

        current_prompt = req.prompt
        feedback = None
        iteration = 1
        final_output = ""
        hermes_output = ""
        guardrails_res_status = "PENDING"
        guardrails_verified = False
        classified_data = None
        execution_failed = False

        # Pre-flight source retrieval with 4-stage diagnostics & official alternate-format recovery
        retrieval_entries: List[Dict[str, Any]] = []
        prompt_urls = extract_urls_from_prompt(req.prompt, req.history)
        expected_records = extract_expected_record_count(req.prompt)
        if prompt_urls:
            hb_state["stage"] = "source_retrieval"
            for target_url in prompt_urls[:3]:
                retrieved = await retrieve_source_with_diagnostics(
                    url=target_url,
                    expected_records=expected_records,
                    try_alternate_formats=True,
                )
                retrieval_entries.append(retrieved)

        retrieval_context_prompt = format_retrieval_diagnostics_prompt_block(retrieval_entries) if retrieval_entries else None

        def _build_retrieval_diagnostics_summary() -> Optional[Dict[str, Any]]:
            if not retrieval_entries:
                return None
            diags = [e.get("diagnostics") or {} for e in retrieval_entries]
            all_alts = [alt for d in diags for alt in (d.get("alternate_formats_tried") or [])]
            return {
                "browsing_available": any(bool(d.get("browsing_available")) for d in diags),
                "request_attempted": any(bool(d.get("request_attempted")) for d in diags),
                "source_loaded": any(bool(d.get("source_loaded")) for d in diags),
                "extraction_succeeded": any(bool(d.get("extraction_succeeded")) for d in diags),
                "alternate_formats_tried": all_alts,
                "expected_records": expected_records,
                "verified_records_count": max((d.get("verified_records_count") or 0 for d in diags), default=0) if expected_records is not None else None,
                "missing_records_count": min((d.get("missing_records_count") for d in diags if d.get("missing_records_count") is not None), default=expected_records) if expected_records is not None else None,
                "sources": [
                    {
                        "target": e.get("url") or e.get("query"),
                        "success": bool(e.get("success", False)),
                        "diagnostics": e.get("diagnostics") or {},
                    }
                    for e in retrieval_entries
                ],
            }

        await _maybe_update_task_in_db(
            task_id,
            status="DELEGATING_TO_FRAMEWORK",
            iteration=iteration,
            main_card_id=card_ids.get("main"),
            retrieval_diagnostics=_build_retrieval_diagnostics_summary(),
        )
        exec_card_keys = [k for k in card_ids.keys() if k == "s2" or k.startswith("s2_")]

        # Build the atomic execution plan list (each card dispatched individually to its specialist + Hermes profile)
        exec_steps: List[Dict[str, Any]] = [
            s for s in (steps or [])
            if isinstance(s, dict) and (str(s.get("step_key", "")) == "s2" or str(s.get("step_key", "")).startswith("s2_"))
        ]
        if not exec_steps:
            fallback_spec = classify_specialist_for_text(
                req.prompt,
                specialist_catalog,
                explicit_specialist=req.specialist_id,
            )
            exec_steps = [{
                "step_key": "s2",
                "title": req.prompt[:64] if req_mode == "debug" else f"[Live] Atomic Task ({fallback_spec['name']})",
                "objective": req.prompt,
                "specialist_id": fallback_spec["id"],
                "specialist_name": fallback_spec["name"],
                "hermes_profile": fallback_spec["hermes_profile"],
                "acceptance_criteria": [],
                "verification_command": fallback_spec.get("default_verification", ""),
                "depends_on": [],
            }]

        specialists_invoked: List[str] = []
        hermes_profiles_invoked: List[str] = []
        step_results: List[Dict[str, Any]] = []

        # Step 3: Per-Card Atomic Specialist Delegation & Guardrails Refinement Loop
        while iteration <= req.max_retries:
            hb_state["stage"] = "hermes_execution"
            hb_state["iteration"] = iteration
            logger.info(
                f"Task {task_id}: Iteration {iteration}/{req.max_retries} executing {len(exec_steps)} atomic card(s) via '{req.framework}'..."
            )
            await hive_monitor_post("/processes/heartbeat", {
                "id": task_id,
                "metadata": dict(hb_state),
            })

            iter_step_results: List[Dict[str, Any]] = []
            iter_specialists: List[str] = []
            iter_profiles: List[str] = []
            completed_outputs_by_key: Dict[str, str] = {}
            failed_step_error: Optional[str] = None
            failed_step_key: Optional[str] = None

            for s_idx, step in enumerate(exec_steps):
                s_key = step.get("step_key") or ("s2" if s_idx == 0 else f"s2_{s_idx + 1}")
                spec_id = (step.get("specialist_id") or req.specialist_id or "cleo").strip().lower()
                spec_entry = specialist_catalog.get(spec_id) or classify_specialist_for_text(
                    step.get("objective") or req.prompt,
                    specialist_catalog,
                    explicit_specialist=spec_id,
                )
                spec_id = spec_entry["id"]
                spec_name = step.get("specialist_name") or spec_entry.get("name") or spec_id.title()
                profile_name = (step.get("hermes_profile") or spec_entry.get("hermes_profile") or spec_id).strip().lower()
                step_card_id = card_ids.get(s_key)

                hb_state["active_step"] = s_key
                hb_state["active_specialist"] = spec_id
                hb_state["active_profile"] = profile_name

                if step_card_id:
                    await _maybe_update_kanban_step(
                        step_card_id,
                        column_id="dev",
                        status="IN_PROGRESS",
                        comment=f"Executing via {spec_name} (Hermes profile: {profile_name})",
                    )

                if len(exec_steps) == 1:
                    step_prompt = current_prompt
                else:
                    dep_blocks: List[str] = []
                    for dep_key in (step.get("depends_on") or []):
                        if dep_key in completed_outputs_by_key:
                            dep_blocks.append(f"[{dep_key} output]:\n{completed_outputs_by_key[dep_key][:1500]}")
                    if not dep_blocks and completed_outputs_by_key:
                        last_k = list(completed_outputs_by_key.keys())[-1]
                        dep_blocks.append(f"[{last_k} output]:\n{completed_outputs_by_key[last_k][:1200]}")
                    dep_section = ("\n\nUPSTREAM COMPLETED CARD CONTEXT:\n" + "\n\n".join(dep_blocks)) if dep_blocks else ""
                    step_obj = step.get("objective") or current_prompt
                    step_prompt = (
                        f"ATOMIC CARD ({s_idx + 1}/{len(exec_steps)}): {step.get('title', s_key)}\n"
                        f"CARD OBJECTIVE: {step_obj}\n"
                        f"OVERALL USER GOAL: {current_prompt}"
                        f"{dep_section}"
                    )

                step_task_id = f"{task_id}-{s_key}" if len(exec_steps) > 1 else task_id
                step_out = await call_hermes_framework(
                    prompt=step_prompt,
                    user_name=req.user_name,
                    history=req.history if s_idx == 0 else [],
                    feedback_instruction=feedback,
                    project_name=None if is_ephemeral else req.project_name,
                    capabilities_summary=caps_summary_prompt,
                    workspace_path=req.workspace_path,
                    task_id=step_task_id,
                    retrieval_context=retrieval_context_prompt,
                    retrieval_log=retrieval_entries,
                    ephemeral=is_ephemeral,
                    profile=profile_name,
                    specialist_name=spec_name,
                    specialist_system_prompt=spec_entry.get("system_prompt"),
                    card_context=step,
                )

                if spec_id not in iter_specialists:
                    iter_specialists.append(spec_id)
                if profile_name not in iter_profiles:
                    iter_profiles.append(profile_name)

                if isinstance(step_out, str) and step_out.startswith("[ERROR]"):
                    failed_step_error = step_out
                    failed_step_key = s_key
                    iter_step_results.append({
                        "step_key": s_key,
                        "title": step.get("title", s_key),
                        "specialist_id": spec_id,
                        "specialist_name": spec_name,
                        "hermes_profile": profile_name,
                        "status": "FAILED",
                        "output": step_out,
                    })
                    if step_card_id:
                        await _maybe_update_kanban_step(step_card_id, column_id="blocked", status="FAILED", comment=step_out[:500])
                    break

                completed_outputs_by_key[s_key] = step_out or ""
                iter_step_results.append({
                    "step_key": s_key,
                    "title": step.get("title", s_key),
                    "specialist_id": spec_id,
                    "specialist_name": spec_name,
                    "hermes_profile": profile_name,
                    "status": "COMPLETED",
                    "output": step_out or "",
                })
                if step_card_id:
                    done_comment = (
                        f"Completed by {spec_name} (profile={profile_name})."
                        if is_ephemeral or req_mode != "debug"
                        else f"Completed by {spec_name} (profile={profile_name}): {(step_out or '')[:240]}"
                    )
                    await _maybe_update_kanban_step(step_card_id, column_id="done", status="COMPLETED", comment=done_comment)

            specialists_invoked = iter_specialists
            hermes_profiles_invoked = iter_profiles
            step_results = iter_step_results

            if failed_step_error is not None:
                hermes_output = failed_step_error
            elif len(iter_step_results) == 1:
                hermes_output = iter_step_results[0]["output"]
            else:
                # Unified single-conclusion combination across all completed atomic cards
                sections = []
                for sr in iter_step_results:
                    sections.append(f"### {sr['title']} ({sr['specialist_name']})\n{sr['output']}")
                hermes_output = "\n\n".join(sections)

            if isinstance(hermes_output, str) and hermes_output.startswith("[ERROR]"):
                execution_failed = True
                if is_ephemeral:
                    logger.error(f"Task {task_id}: Framework execution failed on iteration {iteration} (ephemeral output suppressed)")
                else:
                    logger.error(f"Task {task_id}: Framework execution failed on iteration {iteration}: {hermes_output}")
                await hive_monitor_post("/processes/error", {
                    "id": task_id,
                    "target_agent": req.framework or "hermes",
                    "error": "ephemeral_framework_execution_failed" if is_ephemeral else hermes_output,
                })
                process_finalized = True
                for ek in exec_card_keys:
                    if ek != failed_step_key and ek not in completed_outputs_by_key:
                        await _maybe_update_kanban_step(card_ids.get(ek), column_id="blocked", status="FAILED", comment=hermes_output[:500])
                await _maybe_update_task_in_db(
                    task_id=task_id,
                    status="FAILED",
                    iteration=iteration,
                    hermes_output=hermes_output,
                    guardrails_status="SKIPPED",
                    final_response=hermes_output,
                    error=hermes_output,
                    main_card_id=card_ids.get("main"),
                )
                elapsed_ms = (datetime.now() - t0).total_seconds() * 1000.0
                sec_cb_delivered: Optional[bool] = None
                if trigger_source == "security_trigger":
                    sec_cb_delivered = await deliver_security_trigger_result(
                        callback_url=req.security_callback_url,
                        finding_id=req.finding_id,
                        task_id=task_id,
                        status="FAILED",
                        final_response=hermes_output,
                    )
                return T3ExecutionResponse(
                    task_id=task_id,
                    workspace_id=effective_workspace_id,
                    status="FAILED",
                    framework=req.framework,
                    final_response=hermes_output,
                    guardrails_status="SKIPPED",
                    iterations=iteration,
                    execution_time_ms=elapsed_ms,
                    mode=req_mode,
                    ephemeral=is_ephemeral,
                    trigger_source=trigger_source,
                    plan_steps=steps,
                    capabilities_verified=caps["ready"],
                    dev_loop_invoked=dev_loop_invoked,
                    dev_loop_result=dev_loop_result,
                    security_callback_delivered=sec_cb_delivered,
                    discovered_capabilities={
                        "hermes_skills": [s["name"] for s in (hermes_info.get("skills") or [])],
                        "hermes_enabled_toolsets": hermes_info.get("enabled_toolsets") or [],
                        "hermes_profiles": [p["name"] for p in (hermes_info.get("profiles") or [])],
                        "a2a_healthy_count": caps.get("a2a_healthy_count", 0),
                        "a2a_total_count": caps.get("a2a_total_count", 0),
                        "task_matches": caps.get("task_matches"),
                        "inferred_capabilities": caps.get("inferred_capabilities") or [],
                        "missing_capabilities": caps.get("missing_capabilities"),
                    },
                    classified_summary=None,
                    specialists_invoked=specialists_invoked,
                    hermes_profiles_invoked=hermes_profiles_invoked,
                    step_results=None if is_ephemeral else step_results,
                )

            await _maybe_update_task_in_db(task_id, status="VERIFYING_GUARDRAILS", iteration=iteration, hermes_output=hermes_output, main_card_id=card_ids.get("main"))

            # Stage 3: Guardrails Verification Interception
            hb_state["stage"] = "guardrails_audit"
            if card_ids.get("s3"):
                await _maybe_update_kanban_step(card_ids.get("s3"), column_id="review", status="IN_PROGRESS")
            logger.info(f"Task {task_id}: Intercepting output through Guardrails Engine...")
            eval_result = await evaluate_guardrails(query=req.prompt, agent_response=hermes_output)
            if not isinstance(eval_result, dict):
                eval_result = dict(GUARDRAILS_UNVERIFIED_RESULT)

            g_status = eval_result.get("status")
            guardrails_res_status = g_status if isinstance(g_status, str) else "UNAVAILABLE"
            filtered_content = eval_result.get("filtered_content")
            retry_prompt = eval_result.get("retry_prompt")

            if guardrails_res_status == "PASSED" and isinstance(filtered_content, str):
                logger.info(f"Task {task_id}: Guardrails verification PASSED on iteration {iteration}.")
                final_output = enforce_output_discipline(req.prompt, filtered_content)
                guardrails_verified = True
                hb_state["stage"] = "classifying_summary"
                classified_data = await classify_tier3_summary(final_output)
                for ek in exec_card_keys:
                    if ek not in completed_outputs_by_key:
                        await _maybe_update_kanban_step(card_ids.get(ek), column_id="done", status="COMPLETED")
                if card_ids.get("s3"):
                    await _maybe_update_kanban_step(card_ids.get("s3"), column_id="done", status="COMPLETED", comment=f"Passed Guardrails on iteration {iteration}")
                break

            logger.warning(f"Task {task_id}: Guardrails did not PASS on iteration {iteration} (status={guardrails_res_status}).")
            if not isinstance(retry_prompt, str) or not retry_prompt.strip():
                break
            feedback = retry_prompt
            iteration += 1
            await _maybe_update_task_in_db(task_id, status=f"REFINING_ITERATION_{iteration}", iteration=iteration, guardrails_status=guardrails_res_status, main_card_id=card_ids.get("main"))
            if card_ids.get("s3"):
                await _maybe_update_kanban_step(card_ids.get("s3"), column_id="review", status="IN_PROGRESS", comment=f"Refinement requested (iteration {iteration})")

        if not guardrails_verified and not execution_failed:
            attempts = min(iteration, req.max_retries)
            err_detail = (
                f"[ERROR] Guardrails verification did not PASS after {attempts} iteration(s) "
                f"(status={guardrails_res_status}); no unverified output was released."
            )
            logger.error(f"Task {task_id}: {err_detail}")
            await hive_monitor_post("/processes/error", {
                "id": task_id,
                "target_agent": "guardrails",
                "error": "guardrails_not_passed" if is_ephemeral else err_detail,
            })
            process_finalized = True
            for ek in exec_card_keys:
                await _maybe_update_kanban_step(card_ids.get(ek), column_id="blocked", status="FAILED", comment=err_detail[:500])
            if card_ids.get("s3"):
                await _maybe_update_kanban_step(card_ids.get("s3"), column_id="blocked", status="FAILED", comment=err_detail[:500])
            await _maybe_update_task_in_db(
                task_id=task_id,
                status="FAILED",
                iteration=attempts,
                guardrails_status=guardrails_res_status,
                final_response=err_detail,
                error=err_detail,
                main_card_id=card_ids.get("main"),
            )
            elapsed_ms = (datetime.now() - t0).total_seconds() * 1000.0
            sec_cb_delivered: Optional[bool] = None
            if trigger_source == "security_trigger":
                sec_cb_delivered = await deliver_security_trigger_result(
                    callback_url=req.security_callback_url,
                    finding_id=req.finding_id,
                    task_id=task_id,
                    status="FAILED",
                    final_response=err_detail,
                )
            return T3ExecutionResponse(
                task_id=task_id,
                workspace_id=effective_workspace_id,
                status="FAILED",
                framework=req.framework,
                final_response=err_detail,
                guardrails_status=guardrails_res_status,
                iterations=attempts,
                execution_time_ms=elapsed_ms,
                mode=req_mode,
                ephemeral=is_ephemeral,
                trigger_source=trigger_source,
                plan_steps=steps,
                capabilities_verified=caps["ready"],
                dev_loop_invoked=dev_loop_invoked,
                dev_loop_result=dev_loop_result,
                security_callback_delivered=sec_cb_delivered,
                discovered_capabilities={
                    "hermes_skills": [s["name"] for s in (hermes_info.get("skills") or [])],
                    "hermes_enabled_toolsets": hermes_info.get("enabled_toolsets") or [],
                    "hermes_profiles": [p["name"] for p in (hermes_info.get("profiles") or [])],
                    "a2a_healthy_count": caps.get("a2a_healthy_count", 0),
                    "a2a_total_count": caps.get("a2a_total_count", 0),
                    "task_matches": caps.get("task_matches"),
                    "inferred_capabilities": caps.get("inferred_capabilities") or [],
                    "missing_capabilities": caps.get("missing_capabilities"),
                },
                classified_summary=None,
                specialists_invoked=specialists_invoked,
                hermes_profiles_invoked=hermes_profiles_invoked,
                step_results=None if is_ephemeral else step_results,
            )

        elapsed_ms = (datetime.now() - t0).total_seconds() * 1000.0
        await hive_monitor_post("/processes/complete", {"id": task_id})
        process_finalized = True
        retrieval_diag_summary = _build_retrieval_diagnostics_summary()
        await _maybe_update_task_in_db(
            task_id=task_id,
            status="COMPLETED",
            iteration=iteration,
            guardrails_status=guardrails_res_status,
            final_response=final_output,
            main_card_id=card_ids.get("main"),
            retrieval_diagnostics=retrieval_diag_summary,
        )

        # core.png Final Output Routing: "Trigger Source?" -> "Security Trigger" -> "Return Result to Network Security Agent"
        sec_cb_delivered: Optional[bool] = None
        if trigger_source == "security_trigger":
            sec_cb_delivered = await deliver_security_trigger_result(
                callback_url=req.security_callback_url,
                finding_id=req.finding_id,
                task_id=task_id,
                status="COMPLETED",
                final_response=final_output,
            )
            logger.info(f"Task {task_id}: Security Trigger callback delivered={sec_cb_delivered} (finding_id={req.finding_id})")

        task_ws_dir = compute_task_workspace(req.workspace_path, task_id)
        collected_deliverables = collect_task_deliverables(task_ws_dir)
        delivery_package = build_delivery_package(collected_deliverables, task_id=task_id)
        logger.info(
            f"Task {task_id} completed successfully in {elapsed_ms:.1f}ms "
            f"(mode={req_mode}, ephemeral={is_ephemeral}, trigger={trigger_source}, deliverables={len(collected_deliverables)}, delivery={delivery_package['status']})."
        )
        return T3ExecutionResponse(
            task_id=task_id,
            workspace_id=effective_workspace_id,
            status="COMPLETED",
            framework=req.framework,
            final_response=final_output,
            guardrails_status=guardrails_res_status,
            iterations=iteration,
            execution_time_ms=elapsed_ms,
            mode=req_mode,
            ephemeral=is_ephemeral,
            trigger_source=trigger_source,
            plan_steps=steps,
            capabilities_verified=caps["ready"],
            dev_loop_invoked=dev_loop_invoked,
            dev_loop_result=dev_loop_result,
            security_callback_delivered=sec_cb_delivered,
            discovered_capabilities={
                "hermes_skills": [s["name"] for s in (hermes_info.get("skills") or [])],
                "hermes_enabled_toolsets": hermes_info.get("enabled_toolsets") or [],
                "hermes_profiles": [p["name"] for p in (hermes_info.get("profiles") or [])],
                "a2a_healthy_count": caps.get("a2a_healthy_count", 0),
                "a2a_total_count": caps.get("a2a_total_count", 0),
                "task_matches": caps.get("task_matches"),
                "inferred_capabilities": caps.get("inferred_capabilities") or [],
                "missing_capabilities": caps.get("missing_capabilities"),
            },
            classified_summary=classified_data,
            retrieval_diagnostics=retrieval_diag_summary,
            task_workspace=task_ws_dir,
            deliverables=collected_deliverables,
            delivery_package=delivery_package,
            specialists_invoked=specialists_invoked,
            hermes_profiles_invoked=hermes_profiles_invoked,
            step_results=None if is_ephemeral else step_results,
        )
    except Exception as exc:
        if not process_finalized:
            await hive_monitor_post("/processes/error", {
                "id": task_id,
                "target_agent": req.framework or "hermes",
                "error": "ephemeral_unhandled_error" if is_ephemeral else f"Unhandled Routa T3 error: {exc}",
            })
            process_finalized = True
        raise
    finally:
        hb_stop.set()
        hb_task.cancel()
        try:
            await hb_task
        except asyncio.CancelledError:
            pass

if __name__ == "__main__":
    import uvicorn
    logger.info(f"Starting Routa Engine T3 Gateway REST API on 0.0.0.0:{PORT}...")
    uvicorn.run(app, host="0.0.0.0", port=PORT)

