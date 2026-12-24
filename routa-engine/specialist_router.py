#!/usr/bin/env python3
"""
Routa Specialist Router, Atomic Task Decomposer, Backlog Refiner & Session Planner
----------------------------------------------------------------------------------
Implements Phase 3 of the Routa & Hermes architecture:
1. Loads canonical Hive specialists (Mustapha, Jacques, Nefertiti, Andor, Cleo)
   plus Coordinator (`routa.yaml`) and Backlog Refiner (`backlog-refiner.yaml`)
   and any dynamically registered specialists from resources/specialists/.
2. Decomposes prompts into atomic Kanban cards (one per independent module,
   service, or user flow with acceptance criteria and verification command) —
   never collapsing work into 3 generic phase cards.
3. Enforces the Backlog Refiner rejection/split rule: cards spanning multiple
   unrelated modules or exceeding 5 acceptance criteria are split before Todo.
4. Supports Coordinator / Session-mode plan proposals and natural-language
   feedback, revision, and approval prior to Kanban card creation.
"""

import json
import os
import re
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

SCRIPT_DIR = Path(__file__).resolve().parent
DEFAULT_SPECIALISTS_DIR = Path(
    os.environ.get("ROUTA_SPECIALISTS_RESOURCE_DIR")
    or (SCRIPT_DIR / "resources" / "specialists")
)

MAX_ACCEPTANCE_CRITERIA = 5

CANONICAL_HIVE_SPECIALISTS: Dict[str, Dict[str, Any]] = {
    "mustapha": {
        "id": "mustapha",
        "name": "Mustapha",
        "specialist_title": "Development Agent",
        "role": "DEVELOPER",
        "hermes_profile": "mustapha",
        "flow": "development",
        "keywords": (
            "code", "build", "implement", "script", "refactor", "fix", "bug",
            "test", "unittest", "pytest", "cargo", "api", "endpoint", "app",
            "frontend", "backend", "module", "service", "feature", "database",
            "migration", "schema", "function", "class", "component", "compile",
            "deploy", "docker", "systemd", "nginx", "postgres", "sqlite",
        ),
        "default_verification": "Run unit/integration tests for the modified module and confirm exit code 0.",
    },
    "jacques": {
        "id": "jacques",
        "name": "Jacques",
        "specialist_title": "Security Agent",
        "role": "GATE",
        "hermes_profile": "jacques",
        "flow": "security",
        "keywords": (
            "security", "audit", "vulnerability", "cve", "mtls", "hardening",
            "firewall", "threat", "remediation", "rbac", "auth", "permission",
            "vault", "credential", "secret", "password", "token", "api key",
            "xss", "sqli", "injection", "owasp", "pentest", "compliance",
        ),
        "default_verification": "Run security verification checks and confirm zero critical/high findings or secret exposure.",
    },
    "andor": {
        "id": "andor",
        "name": "Andor",
        "specialist_title": "Self Development / System Integrity Agent",
        "role": "DEVELOPER",
        "hermes_profile": "andor",
        "flow": "self-development-integrity",
        "keywords": (
            "integrity", "parity", "self-development", "self development",
            "new specialist", "add specialist", "hermes profile", "expand hive",
            "health audit", "hive monitor", "stall", "consistency check",
            "capability gap", "register specialist", "create profile",
        ),
        "default_verification": "Run Hive integrity & Routa-Hermes specialist/profile parity checks and confirm pass.",
    },
    "nefertiti": {
        "id": "nefertiti",
        "name": "Nefertiti",
        "specialist_title": "Queen Agent",
        "role": "ROUTA",
        "hermes_profile": "nefertiti",
        "flow": "coordination",
        "keywords": (
            "orchestrate", "coordinate", "governance", "escalate", "escalation",
            "recovery", "queen", "multi-agent", "synthesize", "strategy",
            "incident response", "pause hive", "resume hive",
        ),
        "default_verification": "Confirm all delegated specialist deliverables align and pass final synthesis checks.",
    },
    "cleo": {
        "id": "cleo",
        "name": "Cleo",
        "specialist_title": "Assistant Agent",
        "role": "CRAFTER",
        "hermes_profile": "cleo",
        "flow": "assistant",
        "keywords": (
            "summarize", "summary", "explain", "draft", "email", "mail", "send",
            "notify", "report", "document", "docs", "readme", "guide", "pdf",
            "presentation", "slide", "slides", "deck", "spreadsheet", "csv",
            "research", "arxiv", "paper", "analyze", "compare", "benchmark",
            "clarify", "client", "message", "brief",
        ),
        "default_verification": "Verify output completeness, accuracy, and formatting against user instructions.",
    },
}

_GENERIC_PHASE_TITLE_RE = re.compile(
    r"^(?:\[(?:live|debug)\]\s*)?(?:phase|stage)\s*[123]\s*[:\-]\s*"
    r"(?:discovery|capability|execution|agent orchestration|review|audit|guardrails)\b",
    re.IGNORECASE,
)

# Backwards-compatible domain stage mapping (used for stage tags & Live Mode obfuscated objectives)
_DOMAIN_STAGE_RULES: List[Tuple[str, Tuple[str, ...], str, str]] = [
    (
        "Vault & Credentials",
        ("vault", "credential", "api key", "secret", "password", "token"),
        "Resolve and verify required project credentials from Vaultwarden.",
        "jacques",
    ),
    (
        "Security & Hardening",
        ("security", "audit", "vulnerability", "cve", "mtls", "hardening", "firewall", "threat", "remediation", "rbac", "owasp"),
        "Evaluate security posture, identify risks, and verify mitigations.",
        "jacques",
    ),
    (
        "Self Development & Integrity",
        ("integrity", "parity", "new specialist", "hermes profile", "expand hive", "self-development", "self development"),
        "Audit Hive integrity/parity and validate autonomous specialist/profile changes.",
        "andor",
    ),
    (
        "Code & Implementation",
        ("code", "build", "implement", "script", "refactor", "fix", "test", "api", "endpoint", "app", "frontend", "backend", "module", "service", "migration"),
        "Implement and verify atomic code changes and automated tests.",
        "mustapha",
    ),
    (
        "Infrastructure & Ops",
        ("deploy", "docker", "systemd", "server", "nginx", "database", "postgres", "sqlite", "cluster", "network"),
        "Plan, validate, and verify infrastructure or service changes.",
        "mustapha",
    ),
    (
        "Research & Analysis",
        ("research", "arxiv", "paper", "analyze", "investigate", "compare", "benchmark", "summary", "dig into"),
        "Gather, cross-check, and synthesize authoritative findings.",
        "cleo",
    ),
    (
        "Documents & Deliverables",
        ("pdf", "presentation", "slide", "slides", "deck", "report", "document", "spreadsheet", "csv"),
        "Generate and validate structured deliverable artifacts.",
        "cleo",
    ),
    (
        "Communications & Delivery",
        ("email", "mail", "send", "notify", "deliver", "dispatch"),
        "Package and deliver completed outputs to authorized recipients.",
        "cleo",
    ),
    (
        "Hive Coordination",
        ("orchestrate", "coordinate", "governance", "escalation", "recovery", "queen", "multi-agent"),
        "Coordinate multi-specialist work and verify cohesive synthesis.",
        "nefertiti",
    ),
]


def _parse_simple_yaml(text: str) -> Dict[str, Any]:
    """Minimal stdlib YAML parser for specialist YAML files (works without PyYAML)."""
    result: Dict[str, Any] = {}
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
            block_lines: List[str] = []
            i += 1
            while i < len(lines):
                bl = lines[i]
                if bl == "" or bl.startswith("  "):
                    block_lines.append(bl[2:] if bl.startswith("  ") else "")
                    i += 1
                else:
                    break
            result[key] = "\n".join(block_lines).strip()
            continue
        if val == "":
            nested: Dict[str, Any] = {}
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


def load_local_specialists(spec_dir: Optional[Path] = None) -> Dict[str, Dict[str, Any]]:
    """Load all specialist YAML definitions under resources/specialists/."""
    base = Path(spec_dir) if spec_dir else DEFAULT_SPECIALISTS_DIR
    loaded: Dict[str, Dict[str, Any]] = {}
    if not base.is_dir():
        return loaded

    for yml_path in sorted(base.rglob("*.yaml")):
        try:
            doc = _parse_simple_yaml(yml_path.read_text(encoding="utf-8"))
        except OSError:
            continue
        sid = str(doc.get("id") or "").strip().lower()
        if not sid:
            continue
        meta = doc.get("metadata") if isinstance(doc.get("metadata"), dict) else {}
        loaded[sid] = {
            "id": sid,
            "name": str(doc.get("name") or sid).strip(),
            "description": str(doc.get("description") or "").strip(),
            "role": str(doc.get("role") or "DEVELOPER").strip(),
            "model_tier": str(doc.get("model_tier") or "SMART").strip(),
            "system_prompt": str(doc.get("system_prompt") or "").strip(),
            "role_reminder": str(doc.get("role_reminder") or "").strip(),
            "metadata": meta,
            "hermes_profile": str(meta.get("hermes_profile") or sid).strip().lower(),
            "flow": str(meta.get("flow") or "").strip(),
            "specialist_title": str(meta.get("specialist_title") or doc.get("name") or sid).strip(),
            "source_path": str(yml_path),
        }
    return loaded


def get_hive_specialist_catalog(
    live_specialists: Optional[List[Dict[str, Any]]] = None,
    spec_dir: Optional[Path] = None,
) -> Dict[str, Dict[str, Any]]:
    """
    Build the active Hive specialist catalog merging:
    1. Canonical 5 Hive specialists (mustapha, jacques, nefertiti, andor, cleo)
    2. Local YAML definitions from resources/specialists/ (including newly added Hive specialists)
    3. Live Routa API `/api/specialists` entries (if provided)
    """
    catalog: Dict[str, Dict[str, Any]] = {}
    for sid, spec in CANONICAL_HIVE_SPECIALISTS.items():
        catalog[sid] = dict(spec)

    local_specs = load_local_specialists(spec_dir)
    skip_non_worker_ids = {"routa", "backlog-refiner", "crafter", "developer", "gate", "issue-refiner"}
    for sid, lspec in local_specs.items():
        if sid in catalog:
            catalog[sid].update({
                "name": lspec["name"],
                "description": lspec["description"],
                "role": lspec["role"],
                "system_prompt": lspec["system_prompt"],
                "role_reminder": lspec["role_reminder"],
                "hermes_profile": lspec.get("hermes_profile") or sid,
                "flow": lspec.get("flow") or catalog[sid].get("flow", ""),
                "metadata": lspec.get("metadata") or {},
            })
        elif sid not in skip_non_worker_ids:
            # Dynamically added Hive specialist (e.g., created by Andor in Phase 4)
            tokens = tuple(
                t for t in re.findall(r"[a-z0-9][a-z0-9_-]{2,}", f"{sid} {lspec['name']} {lspec['description']}".lower())
            )
            catalog[sid] = {
                "id": sid,
                "name": lspec["name"],
                "specialist_title": lspec.get("specialist_title") or lspec["name"],
                "role": lspec["role"],
                "description": lspec["description"],
                "system_prompt": lspec["system_prompt"],
                "role_reminder": lspec["role_reminder"],
                "hermes_profile": lspec.get("hermes_profile") or sid,
                "flow": lspec.get("flow") or sid,
                "keywords": tokens,
                "default_verification": f"Verify deliverables produced by {lspec['name']} against card acceptance criteria.",
                "metadata": lspec.get("metadata") or {},
            }

    if live_specialists:
        for s in live_specialists:
            if not isinstance(s, dict):
                continue
            sid = str(s.get("id") or "").strip().lower()
            if not sid or sid in skip_non_worker_ids:
                continue
            if sid in catalog:
                if s.get("systemPrompt") and not catalog[sid].get("system_prompt"):
                    catalog[sid]["system_prompt"] = str(s["systemPrompt"])
                if s.get("roleReminder") and not catalog[sid].get("role_reminder"):
                    catalog[sid]["role_reminder"] = str(s["roleReminder"])

    return catalog


def _keyword_hit(text_lower: str, kw: str) -> bool:
    if " " in kw or "-" in kw:
        return kw in text_lower
    return bool(re.search(rf"\b{re.escape(kw)}\b", text_lower))


def classify_specialist_for_text(
    text: str,
    catalog: Optional[Dict[str, Dict[str, Any]]] = None,
    explicit_specialist: Optional[str] = None,
) -> Dict[str, Any]:
    """Select the best-matching Hive specialist for a prompt or atomic clause."""
    cat = catalog or get_hive_specialist_catalog()
    if explicit_specialist:
        key = explicit_specialist.strip().lower()
        if key in cat:
            return cat[key]

    lower = (text or "").lower()

    # Check direct agent-name mention first (e.g. "ask Jacques to...", "assign to Mustapha")
    for sid, spec in cat.items():
        if re.search(rf"\b{re.escape(sid)}\b", lower):
            return spec

    # Weighted domain scoring
    best_sid = "cleo"
    best_score = 0
    # Priority order for ties: jacques > andor > mustapha > nefertiti > cleo (plus dynamic specialists)
    priority = ["jacques", "andor", "mustapha", "nefertiti", "cleo"] + [
        k for k in cat.keys() if k not in CANONICAL_HIVE_SPECIALISTS
    ]
    for sid in priority:
        spec = cat.get(sid)
        if not spec:
            continue
        kws = spec.get("keywords") or ()
        score = sum(1 for kw in kws if _keyword_hit(lower, kw))
        if score > best_score:
            best_score = score
            best_sid = sid

    return cat.get(best_sid) or CANONICAL_HIVE_SPECIALISTS["cleo"]


def _infer_stage_and_live_objective(clause: str) -> Tuple[str, str, str]:
    lower = clause.lower()
    for d_name, kws, d_live_obj, default_spec in _DOMAIN_STAGE_RULES:
        if any(_keyword_hit(lower, k) for k in kws):
            return d_name, d_live_obj, default_spec
    return "Execution", "Execute atomic task under Live Privacy Mode.", "cleo"


def _infer_acceptance_criteria(clause: str, spec: Dict[str, Any], is_live: bool) -> List[str]:
    if is_live:
        return [
            f"Complete scoped atomic deliverable via {spec['name']} ({spec['specialist_title']}).",
            "Satisfy verification check with zero unverified claims or data leakage.",
        ]
    clean = re.sub(r"\s+", " ", clause).strip().rstrip(".")
    # Extract explicit bulleted/sub-requirements if embedded
    sub_items = [
        s.strip(" -*\t")
        for s in re.split(r"(?:,\s*and\s+|\band\s+verify\b|\bwith\s+)", clean, flags=re.IGNORECASE)
        if len(s.strip()) >= 10
    ]
    criteria: List[str] = [f"Deliver atomic scope: {clean[:160]}."]
    for extra in sub_items[1:3]:
        criteria.append(f"Confirm requirement: {extra[:120]}.")
    criteria.append(f"Assigned specialist ({spec['name']}) reports concrete verification evidence.")
    return criteria[:MAX_ACCEPTANCE_CRITERIA]


def _extract_module_label(clause: str, stage: str, idx: int, is_live: bool) -> str:
    if is_live:
        slug = re.sub(r"[^a-z0-9]+", "-", stage.lower()).strip("-") or f"module-{idx}"
        return slug
    # Look for explicit module/service/flow nouns
    m = re.search(
        r"\b([a-z0-9_-]{2,28}\s+(?:module|service|api|endpoint|flow|pipeline|component|ui|handler|agent|profile|worker))\b",
        clause,
        re.IGNORECASE,
    )
    if m:
        return re.sub(r"\s+", "-", m.group(1).strip().lower())
    words = [w for w in re.findall(r"[a-z0-9_-]{3,}", clause.lower()) if w not in ("the", "and", "for", "with", "that", "from", "into")][:3]
    return "-".join(words) if words else f"task-{idx}"


def _detect_unrelated_domains_in_card(card: Dict[str, Any]) -> List[Tuple[str, str, str]]:
    """Detect whether a single card spans multiple unrelated domain modules/specialists."""
    raw_text = str(card.get("raw_clause") or card.get("objective") or card.get("title") or "")
    lower = raw_text.lower()
    matched: List[Tuple[str, str, str]] = []
    seen_stages: set[str] = set()
    for d_name, kws, d_live_obj, default_spec in _DOMAIN_STAGE_RULES:
        if any(_keyword_hit(lower, k) for k in kws):
            if d_name not in seen_stages:
                seen_stages.add(d_name)
                matched.append((d_name, d_live_obj, default_spec))
    return matched


def enforce_backlog_refiner_rules(
    cards: List[Dict[str, Any]],
    is_live: bool = False,
    catalog: Optional[Dict[str, Dict[str, Any]]] = None,
) -> Tuple[List[Dict[str, Any]], Dict[str, Any]]:
    """
    Backlog Refiner / Todo Orchestrator validation & automatic split pass
    (resources/specialists/workflows/kanban/backlog-refiner.yaml):
    1. Rejects generic 3-phase wrapper cards.
    2. Splits any card with >5 acceptance criteria into atomic cards of <=5 criteria.
    3. Splits any card explicitly spanning multiple unrelated modules (`modules` > 1
       or multi-specialist objectives) into separate single-module cards.
    """
    cat = catalog or get_hive_specialist_catalog()
    refined: List[Dict[str, Any]] = []
    actions: List[Dict[str, Any]] = []
    rejected_generic = 0
    split_count = 0

    for card in cards:
        title = str(card.get("title") or "").strip()
        if _GENERIC_PHASE_TITLE_RE.match(title) and len(cards) == 3:
            rejected_generic += 1
            actions.append({"action": "rejected_generic_phase_card", "title": title})
            continue

        # Rule A: Explicit multi-module list -> split into 1 card per module
        explicit_modules = card.get("modules")
        if isinstance(explicit_modules, list) and len(explicit_modules) > 1:
            split_count += 1
            actions.append({
                "action": "split_multi_module",
                "original_title": title,
                "modules": [str(m) for m in explicit_modules],
            })
            base_criteria = list(card.get("acceptance_criteria") or [])
            for m_idx, mod_name in enumerate(explicit_modules, start=1):
                mod_str = str(mod_name).strip()
                spec = classify_specialist_for_text(f"{mod_str} {card.get('objective', '')}", cat)
                stage, live_obj, _ = _infer_stage_and_live_objective(mod_str)
                sub_card = dict(card)
                sub_card["modules"] = [mod_str]
                sub_card["module"] = re.sub(r"[^a-z0-9-]+", "-", mod_str.lower()).strip("-") or f"module-{m_idx}"
                sub_card["stage"] = stage
                sub_card["specialist_id"] = spec["id"]
                sub_card["specialist_name"] = spec["name"]
                sub_card["hermes_profile"] = spec["hermes_profile"]
                sub_card["title"] = (
                    f"[Live] {stage} ({spec['name']})"
                    if is_live
                    else f"{mod_str} ({spec['name']})"
                )
                sub_card["objective"] = (
                    live_obj
                    if is_live
                    else f"Scoped to {mod_str}: {card.get('objective') or mod_str}"
                )
                sub_card["acceptance_criteria"] = (
                    base_criteria[:MAX_ACCEPTANCE_CRITERIA]
                    if base_criteria
                    else _infer_acceptance_criteria(mod_str, spec, is_live)
                )
                sub_card["verification_command"] = (
                    card.get("verification_command") or spec["default_verification"]
                )
                sub_card["refiner_action"] = "split_multi_module"
                refined.append(sub_card)
            continue

        # Rule B: Acceptance criteria overflow (>5) -> split into atomic chunks of <=5
        criteria = list(card.get("acceptance_criteria") or [])
        if len(criteria) > MAX_ACCEPTANCE_CRITERIA:
            split_count += 1
            actions.append({
                "action": "split_criteria_overflow",
                "original_title": title,
                "criteria_count": len(criteria),
            })
            chunks = [
                criteria[i : i + MAX_ACCEPTANCE_CRITERIA]
                for i in range(0, len(criteria), MAX_ACCEPTANCE_CRITERIA)
            ]
            for c_idx, chunk in enumerate(chunks, start=1):
                sub_card = dict(card)
                sub_card["title"] = f"{title} (Part {c_idx}/{len(chunks)})"
                sub_card["acceptance_criteria"] = chunk
                sub_card["refiner_action"] = "split_criteria_overflow"
                refined.append(sub_card)
            continue

        refined.append(dict(card))

    # Normalize step_keys, specialist metadata, criteria bounds, and verification commands
    final_cards: List[Dict[str, Any]] = []
    for idx, c in enumerate(refined):
        step_key = "s2" if idx == 0 else f"s2_{idx + 1}"
        spec = classify_specialist_for_text(
            f"{c.get('title', '')} {c.get('objective', '')}",
            cat,
            explicit_specialist=c.get("specialist_id"),
        )
        crit = [str(x).strip() for x in (c.get("acceptance_criteria") or []) if str(x).strip()]
        if not crit:
            crit = _infer_acceptance_criteria(str(c.get("objective") or c.get("title") or ""), spec, is_live)
        c["step_key"] = step_key
        c["specialist_id"] = spec["id"]
        c["specialist_name"] = spec["name"]
        c["hermes_profile"] = spec.get("hermes_profile") or spec["id"]
        c["acceptance_criteria"] = crit[:MAX_ACCEPTANCE_CRITERIA]
        c["verification_command"] = str(c.get("verification_command") or spec["default_verification"]).strip()
        c["depends_on"] = list(c.get("depends_on") or ([] if idx == 0 else []))
        c.setdefault("stage", "Execution")
        c.setdefault("module", _extract_module_label(str(c.get("objective") or c.get("title") or ""), c["stage"], idx + 1, is_live))
        c.pop("raw_clause", None)
        final_cards.append(c)

    report = {
        "passed": True,
        "input_count": len(cards),
        "output_count": len(final_cards),
        "rejected_generic_phase_cards": rejected_generic,
        "split_count": split_count,
        "max_acceptance_criteria": MAX_ACCEPTANCE_CRITERIA,
        "actions": actions,
    }
    return final_cards, report


def decompose_goal_atomic(
    prompt: str,
    is_live: bool = True,
    catalog: Optional[Dict[str, Dict[str, Any]]] = None,
    explicit_specialist: Optional[str] = None,
) -> List[Dict[str, Any]]:
    """
    Decompose a prompt into atomic Kanban cards (one per independent module,
    service, or user flow) with assigned Hive specialists, acceptance criteria,
    and verification commands — never collapsing into 3 generic phase cards.
    """
    cat = catalog or get_hive_specialist_catalog()
    raw_prompt = (prompt or "").strip()
    lower = raw_prompt.lower()

    # Split multi-step prompts on explicit structural boundaries
    raw_clauses = [
        c.strip(" -*\t\r\n")
        for c in re.split(
            r"(?:\n\s*\d+[\.\)]\s*|\n\s*[-*]\s*|;\s*|\band\s+then\b|\bthen\b)",
            raw_prompt,
            flags=re.IGNORECASE,
        )
        if c and len(c.strip()) >= 8
    ]

    draft_cards: List[Dict[str, Any]] = []
    if len(raw_clauses) >= 2:
        for idx, clause in enumerate(raw_clauses[:8], start=1):
            stage, live_obj, _ = _infer_stage_and_live_objective(clause)
            spec = classify_specialist_for_text(clause, cat, explicit_specialist=explicit_specialist)
            module = _extract_module_label(clause, stage, idx, is_live)
            draft_cards.append({
                "stage": stage,
                "module": module,
                "specialist_id": spec["id"],
                "specialist_name": spec["name"],
                "hermes_profile": spec["hermes_profile"],
                "title": (
                    f"[Live] {stage} ({spec['name']})"
                    if is_live
                    else f"[{spec['name']}] {stage}: {clause[:64]}"
                ),
                "objective": live_obj if is_live else clause,
                "acceptance_criteria": _infer_acceptance_criteria(clause, spec, is_live),
                "verification_command": spec["default_verification"],
                "depends_on": [] if idx == 1 else [f"s2" if idx == 2 else f"s2_{idx - 1}"],
                "raw_clause": clause,
            })
    else:
        # Check whether the single sentence spans multiple distinct domain deliverables
        matched_domains: List[Tuple[str, str, str]] = []
        for d_name, kws, d_live_obj, default_spec in _DOMAIN_STAGE_RULES:
            if any(_keyword_hit(lower, k) for k in kws):
                matched_domains.append((d_name, d_live_obj, default_spec))

        if len(matched_domains) >= 2:
            for idx, (d_name, d_live_obj, default_spec) in enumerate(matched_domains[:5], start=1):
                spec = cat.get(explicit_specialist.lower(), None) if explicit_specialist else None
                if spec is None:
                    spec = cat.get(default_spec) or classify_specialist_for_text(d_name, cat)
                module = _extract_module_label(f"{d_name} {raw_prompt}" if not is_live else d_name, d_name, idx, is_live)
                draft_cards.append({
                    "stage": d_name,
                    "module": module,
                    "specialist_id": spec["id"],
                    "specialist_name": spec["name"],
                    "hermes_profile": spec["hermes_profile"],
                    "title": (
                        f"[Live] {d_name} ({spec['name']})"
                        if is_live
                        else f"[{spec['name']}] {d_name}: {raw_prompt[:55]}"
                    ),
                    "objective": d_live_obj if is_live else f"Execute {d_name.lower()} scope for: {raw_prompt}",
                    "acceptance_criteria": _infer_acceptance_criteria(
                        d_live_obj if is_live else f"{d_name}: {raw_prompt}",
                        spec,
                        is_live,
                    ),
                    "verification_command": spec["default_verification"],
                    "depends_on": [] if idx == 1 else ["s2" if idx == 2 else f"s2_{idx - 1}"],
                    "raw_clause": raw_prompt,
                })
        elif len(matched_domains) == 1:
            d_name, d_live_obj, default_spec = matched_domains[0]
            spec = classify_specialist_for_text(raw_prompt, cat, explicit_specialist=explicit_specialist)
            if not explicit_specialist and spec["id"] == "cleo" and default_spec in cat:
                spec = cat[default_spec]
            module = _extract_module_label(raw_prompt, d_name, 1, is_live)
            draft_cards.append({
                "stage": d_name,
                "module": module,
                "specialist_id": spec["id"],
                "specialist_name": spec["name"],
                "hermes_profile": spec["hermes_profile"],
                "title": (
                    f"[Live] {d_name} ({spec['name']})"
                    if is_live
                    else f"[{spec['name']}] {d_name}: {raw_prompt[:60]}"
                ),
                "objective": d_live_obj if is_live else raw_prompt,
                "acceptance_criteria": _infer_acceptance_criteria(raw_prompt, spec, is_live),
                "verification_command": spec["default_verification"],
                "depends_on": [],
                "raw_clause": raw_prompt,
            })
        else:
            spec = classify_specialist_for_text(raw_prompt, cat, explicit_specialist=explicit_specialist)
            module = _extract_module_label(raw_prompt, "Execution", 1, is_live)
            draft_cards.append({
                "stage": "Execution",
                "module": module,
                "specialist_id": spec["id"],
                "specialist_name": spec["name"],
                "hermes_profile": spec["hermes_profile"],
                "title": (
                    f"[Live] Atomic Task ({spec['name']})"
                    if is_live
                    else f"[{spec['name']}] {raw_prompt[:64]}"
                ),
                "objective": (
                    f"Execute atomic task via {spec['name']} under Live Privacy Mode."
                    if is_live
                    else raw_prompt
                ),
                "acceptance_criteria": _infer_acceptance_criteria(raw_prompt, spec, is_live),
                "verification_command": spec["default_verification"],
                "depends_on": [],
                "raw_clause": raw_prompt,
            })

    refined_cards, _ = enforce_backlog_refiner_rules(draft_cards, is_live=is_live, catalog=cat)
    return refined_cards


def parse_llm_proposed_cards_json(raw_text: str) -> Optional[List[Dict[str, Any]]]:
    """Extract a JSON array of proposed atomic cards from a Coordinator LLM reply."""
    text = (raw_text or "").strip()
    if not text:
        return None
    fenced = re.search(r"```(?:json)?\s*([\s\S]*?)```", text, re.IGNORECASE)
    candidate = fenced.group(1).strip() if fenced else text
    # Try direct parse or extract outermost [...] / {...}
    for snippet in (candidate,):
        try:
            parsed = json.loads(snippet)
            if isinstance(parsed, dict) and isinstance(parsed.get("cards"), list):
                return [c for c in parsed["cards"] if isinstance(c, dict)]
            if isinstance(parsed, list):
                return [c for c in parsed if isinstance(c, dict)]
        except Exception:
            pass
    arr_match = re.search(r"\[[\s\S]*\]", candidate)
    if arr_match:
        try:
            parsed = json.loads(arr_match.group(0))
            if isinstance(parsed, list):
                return [c for c in parsed if isinstance(c, dict)]
        except Exception:
            pass
    return None


def format_plan_proposal_for_chat(
    plan_id: str,
    cards: List[Dict[str, Any]],
    refiner_report: Optional[Dict[str, Any]] = None,
) -> str:
    """Format proposed atomic Kanban cards cleanly for chat feedback & approval."""
    lines = [
        f"### Proposed Atomic Task Plan (`{plan_id[:8]}`)",
        f"Routa decomposed your request into **{len(cards)} atomic Kanban card(s)** (reviewed by Backlog Refiner):",
        "",
    ]
    for idx, c in enumerate(cards, start=1):
        spec_name = c.get("specialist_name") or c.get("specialist_id") or "Cleo"
        profile = c.get("hermes_profile") or c.get("specialist_id") or "cleo"
        lines.append(f"**{idx}. {c.get('title', f'Card {idx}')}** — Specialist: `{spec_name}` (Hermes profile: `{profile}`)")
        lines.append(f"   - **Objective:** {c.get('objective', '')}")
        criteria = c.get("acceptance_criteria") or []
        if criteria:
            lines.append("   - **Acceptance Criteria:**")
            for crit in criteria:
                lines.append(f"     - {crit}")
        if c.get("verification_command"):
            lines.append(f"   - **Verification:** `{c['verification_command']}`")
        if c.get("depends_on"):
            lines.append(f"   - **Depends on:** {', '.join(c['depends_on'])}")
        lines.append("")

    if refiner_report and refiner_report.get("revision_warning"):
        lines.append(f"> ⚠️ {refiner_report['revision_warning']}")
        lines.append("")

    if refiner_report and (refiner_report.get("split_count") or refiner_report.get("rejected_generic_phase_cards")):
        lines.append(
            f"> Backlog Refiner automatically enforced atomicity "
            f"(splits={refiner_report.get('split_count', 0)}, "
            f"generic_phase_cards_rejected={refiner_report.get('rejected_generic_phase_cards', 0)})."
        )
        lines.append("")

    lines.append(
        "Reply in natural language to **approve** (e.g., *\"looks good, proceed\"*), "
        "**revise** (e.g., *\"assign card 2 to Jacques\"*, *\"split card 1\"*, *\"remove card 3\"*, *\"add a card for ...\"*), "
        "or **cancel** before any Kanban cards are created."
    )
    return "\n".join(lines)


_APPROVE_RE = re.compile(
    r"^\s*(?:yes|yep|yeah|ok|okay|sure|approved?|lgtm|looks\s+good|go\s+ahead|proceed|confirm(?:ed)?|"
    r"create\s+(?:the\s+)?cards|run\s+it|execute|ship\s+it|sounds\s+good|do\s+it)\b",
    re.IGNORECASE,
)
_CANCEL_RE = re.compile(
    r"^\s*(?:no|cancel|abort|stop|never\s*mind|discard|drop\s+it|don'?t\s+proceed)\b",
    re.IGNORECASE,
)


def interpret_plan_feedback(message: str) -> str:
    """Classify natural-language chat feedback on a proposed plan: 'approve', 'cancel', or 'revise'."""
    text = (message or "").strip()
    if not text:
        return "revise"
    # If the user says "looks good, but change/assign/add/remove/split...", treat as revise!
    has_revision_cue = bool(
        re.search(
            r"\b(?:but|except|change|reassign|assign|split|remove|delete|drop|add\s+a\s+card|rename|instead|modify|update)\b",
            text,
            re.IGNORECASE,
        )
    )
    if _CANCEL_RE.search(text) and not has_revision_cue:
        return "cancel"
    if _APPROVE_RE.search(text) and not has_revision_cue:
        return "approve"
    return "revise"


def apply_natural_language_plan_revision(
    cards: List[Dict[str, Any]],
    feedback: str,
    is_live: bool = False,
    catalog: Optional[Dict[str, Dict[str, Any]]] = None,
) -> Tuple[List[Dict[str, Any]], Dict[str, Any]]:
    """Apply natural-language user revisions to proposed atomic cards and re-run Backlog Refiner."""
    cat = catalog or get_hive_specialist_catalog()
    updated = [dict(c) for c in cards]
    text = (feedback or "").strip()

    # 1. Reassign specialist: "assign card 2 to jacques" / "reassign #1 to mustapha"
    reassign_m = re.search(
        r"\b(?:re)?assign\s+(?:card\s+|#)?(\d+)\s+to\s+([a-z0-9_-]+)\b",
        text,
        re.IGNORECASE,
    )
    if reassign_m:
        idx = int(reassign_m.group(1)) - 1
        target_sid = reassign_m.group(2).strip().lower()
        if 0 <= idx < len(updated) and target_sid in cat:
            spec = cat[target_sid]
            updated[idx]["specialist_id"] = spec["id"]
            updated[idx]["specialist_name"] = spec["name"]
            updated[idx]["hermes_profile"] = spec["hermes_profile"]
            updated[idx]["verification_command"] = spec["default_verification"]
            return enforce_backlog_refiner_rules(updated, is_live=is_live, catalog=cat)
        # Do NOT fall through and append a failed command as a new card!
        cards_out, rep = enforce_backlog_refiner_rules(updated, is_live=is_live, catalog=cat)
        if not (0 <= idx < len(updated)):
            rep["revision_warning"] = f"Card #{idx + 1} does not exist (plan has {len(updated)} card(s)); plan left unchanged."
        else:
            rep["revision_warning"] = (
                f"Unknown specialist '{target_sid}'; available specialists: {', '.join(sorted(cat.keys()))}. Plan left unchanged."
            )
        return cards_out, rep

    # 2. Remove/delete card: "remove card 2" / "delete #3"
    remove_m = re.search(r"\b(?:remove|delete|drop)\s+(?:card\s+|#)?(\d+)\b", text, re.IGNORECASE)
    if remove_m:
        idx = int(remove_m.group(1)) - 1
        if len(updated) > 1 and 0 <= idx < len(updated):
            updated.pop(idx)
            return enforce_backlog_refiner_rules(updated, is_live=is_live, catalog=cat)
        cards_out, rep = enforce_backlog_refiner_rules(updated, is_live=is_live, catalog=cat)
        if len(updated) <= 1:
            rep["revision_warning"] = "Cannot remove the only remaining card; reply 'cancel' to discard the plan."
        else:
            rep["revision_warning"] = f"Card #{idx + 1} does not exist (plan has {len(updated)} card(s)); plan left unchanged."
        return cards_out, rep

    # 3. Add a new card: "add a card for <description>" / "add card: <description>"
    add_m = re.search(r"\badd\s+(?:a\s+)?(?:new\s+)?card(?:\s+for|\s*:)?\s+(.+)$", text, re.IGNORECASE)
    if add_m:
        desc = add_m.group(1).strip()
        if desc:
            spec = classify_specialist_for_text(desc, cat)
            stage, live_obj, _ = _infer_stage_and_live_objective(desc)
            updated.append({
                "stage": stage,
                "module": _extract_module_label(desc, stage, len(updated) + 1, is_live),
                "specialist_id": spec["id"],
                "specialist_name": spec["name"],
                "hermes_profile": spec["hermes_profile"],
                "title": (
                    f"[Live] {stage} ({spec['name']})"
                    if is_live
                    else f"[{spec['name']}] {stage}: {desc[:60]}"
                ),
                "objective": live_obj if is_live else desc,
                "acceptance_criteria": _infer_acceptance_criteria(desc, spec, is_live),
                "verification_command": spec["default_verification"],
                "depends_on": [],
            })
            return enforce_backlog_refiner_rules(updated, is_live=is_live, catalog=cat)

    # 4. Split card: "split card 1 into X and Y"
    split_m = re.search(
        r"\bsplit\s+(?:card\s+|#)?(\d+)(?:\s+into\s+(.+))?$",
        text,
        re.IGNORECASE,
    )
    if split_m:
        idx = int(split_m.group(1)) - 1
        parts_str = (split_m.group(2) or "").strip()
        if 0 <= idx < len(updated):
            target = updated.pop(idx)
            parts = [
                p.strip(" -*\t")
                for p in re.split(r"(?:,\s*|\s+and\s+|;\s*)", parts_str, flags=re.IGNORECASE)
                if len(p.strip()) >= 3
            ]
            if len(parts) >= 2:
                target["modules"] = parts
                inserted = [target]
            else:
                # Split into 2 focused sub-cards if no explicit module names given
                base_title = target.get("title", "Atomic Task")
                c1 = dict(target, title=f"{base_title} — Core Implementation")
                c2 = dict(target, title=f"{base_title} — Verification & Edge Cases")
                inserted = [c1, c2]
            for offset, item in enumerate(inserted):
                updated.insert(idx + offset, item)
            return enforce_backlog_refiner_rules(updated, is_live=is_live, catalog=cat)
        cards_out, rep = enforce_backlog_refiner_rules(updated, is_live=is_live, catalog=cat)
        rep["revision_warning"] = f"Card #{idx + 1} does not exist (plan has {len(updated)} card(s)); plan left unchanged."
        return cards_out, rep

    # 5. General natural-language refinement -> append note to last/all or re-decompose
    re_cards = decompose_goal_atomic(text, is_live=is_live, catalog=cat)
    if re_cards:
        # Preserve existing cards and attach newly described atomic scope
        updated.extend(re_cards)
    return enforce_backlog_refiner_rules(updated, is_live=is_live, catalog=cat)
