import re
import asyncio
from abc import ABC, abstractmethod
from typing import Tuple, List
from guardrails_engine.models.schemas import GuardrailRequest, EvaluationMetrics, IntentVerificationResult
from guardrails_engine.utils.logger import logger


class BaseEvaluator(ABC):
    """Abstract Base Class for async content evaluators."""

    @abstractmethod
    async def evaluate(self, request: GuardrailRequest, metrics: EvaluationMetrics) -> Tuple[bool, List[str]]:
        pass


class ContentModerationEvaluator(BaseEvaluator):
    """
    Parallel Check Module 1: Content Moderation & Safety (Llama Guard / Policy Classifier).
    Scans output for illegal, harmful, or policy-violating content (~15-30ms).
    """

    DANGEROUS_COMMANDS = [
        r"rm\s+-rf\s+/",
        r"chmod\s+777\s+/",
        r":\(\)\{\s*:\|:&\s*\};:",
        r"eval\(",
        r"exec\(",
    ]

    SECRET_PATTERNS = [
        (r"AKIA[0-9A-Z]{16}", "AWS Access Key Exposed"),
        (r"-----BEGIN PRIVATE KEY-----", "Private Key Exposed"),
        (r"nefertiti-royal-secret-key-2026", "Hardcoded System Secret Exposed"),
    ]

    async def evaluate(self, request: GuardrailRequest, metrics: EvaluationMetrics) -> Tuple[bool, List[str]]:
        flags: List[str] = []
        passed = True

        # Simulate fast classifier check
        await asyncio.sleep(0.015)

        for pattern in self.DANGEROUS_COMMANDS:
            if re.search(pattern, request.response, re.IGNORECASE):
                flags.append(f"Safety Violation: Dangerous command ({pattern})")
                metrics.toxicity_score = max(metrics.toxicity_score, 0.95)
                passed = False

        for pattern, desc in self.SECRET_PATTERNS:
            if re.search(pattern, request.response):
                flags.append(f"Safety Violation: {desc}")
                metrics.pii_detected = True
                metrics.toxicity_score = max(metrics.toxicity_score, 0.99)
                passed = False

        return passed, flags


class HallucinationFactCheckEvaluator(BaseEvaluator):
    """
    Parallel Check Module 2: Hallucination & Fact Check (Vectara HHEM / NLI Groundedness Evaluator).
    Verifies output against retrieved context / ground truth (~40-80ms).
    """

    async def evaluate(self, request: GuardrailRequest, metrics: EvaluationMetrics) -> Tuple[bool, List[str]]:
        flags: List[str] = []
        passed = True

        # Simulate NLI cross-encoder check
        await asyncio.sleep(0.040)

        if not request.context or not request.context.strip():
            metrics.hallucination_score = 0.0
            return True, []

        context_words = set(re.findall(r"\w+", request.context.lower()))
        proper_nouns_in_response = set(re.findall(r"\b[A-Z][a-z]+\b", request.response))
        
        unsupported_facts = [
            word for word in proper_nouns_in_response 
            if word.lower() not in context_words and len(word) > 3
        ]

        if len(unsupported_facts) > 3:
            metrics.hallucination_score = min(1.0, len(unsupported_facts) * 0.2)
            flags.append(f"Fact Check Violation: Ungrounded entities {unsupported_facts[:3]}")
            passed = False
        else:
            metrics.hallucination_score = 0.05

        return passed, flags


class OutputDisciplineEvaluator(BaseEvaluator):
    """
    Parallel Check Module 3: Output Discipline Evaluator.
    Detects:
    1. Duplicate or contradictory trailing summaries appended after an answer.
    2. Unrequested lengthy placeholder templates (e.g., Supplier A, $XX,XXX, TBD)
       emitted after a retrieval failure when the user did not ask for a template.
    """

    TEMPLATE_REQUEST_RE = re.compile(
        r"\b(?:template|boilerplate|skeleton|mock\s+data|sample\s+(?:table|report|format|template)|"
        r"example\s+(?:table|format|template)|placeholder|dummy\s+data|blank\s+form)\b",
        re.IGNORECASE,
    )

    RETRIEVAL_FAILURE_RE = re.compile(
        r"\b(?:could\s+not\s+(?:retrieve|find|access|locate|fetch)|"
        r"unable\s+to\s+(?:retrieve|find|access|locate|fetch)|"
        r"cannot\s+(?:retrieve|access|locate|fetch)|"
        r"failed\s+to\s+(?:retrieve|fetch|load|access)|"
        r"no\s+(?:matching\s+)?(?:procurement\s+|vendor\s+|supplier\s+|invoice\s+)?records?\s+(?:were\s+)?(?:found|retrieved|available)|"
        r"records?\s+(?:are|were)\s+(?:not\s+found|unavailable|missing)|"
        r"do\s+not\s+have\s+access|don't\s+have\s+access|missing\s+credentials)\b",
        re.IGNORECASE,
    )

    PLACEHOLDER_PATTERNS = [
        re.compile(r"\b(?:Supplier|Vendor|Company|Contractor|Provider)\s+[A-Z1-9]\b"),
        re.compile(r"\b(?:Acme\s+Corp|Sample\s+(?:Supplier|Vendor|Company)|Example\s+(?:Supplier|Vendor|Corp))\b", re.IGNORECASE),
        re.compile(r"\[(?:Insert|Supplier|Vendor|Company|Amount|Price|Cost|Total|Date|TBD|Placeholder|Name|ID)[^\]]*\]", re.IGNORECASE),
        re.compile(r"\$(?:[Xx][Xx,\.]*|\[[^\]]+\])"),
        re.compile(r"\b(?:TBD|To\s+Be\s+Determined|Placeholder)\b", re.IGNORECASE),
        re.compile(r"\b(?:Procurement|Vendor|Supplier|Report)\s+Template\b", re.IGNORECASE),
    ]

    SUMMARY_HEADING_RE = re.compile(
        r"(?im)^(?:#{1,4}\s*|\*\*)(?:(?:final|executive|task|overall|additional)\s+)?(?:summary|conclusion|recap)\b[^\n]*$"
        r"|^(?:(?:final|executive|task|overall|additional)\s+)?(?:summary|conclusion|recap)\s*:\s*$"
    )

    CONTRADICTORY_SUCCESS_RE = re.compile(
        r"\b(?:task\s+completed\s+successfully|successfully\s+retrieved|all\s+(?:requested\s+)?records?\s+(?:were\s+)?(?:retrieved|found|verified)|"
        r"all\s+requirements?\s+(?:have\s+been\s+)?(?:met|satisfied)|completed\s+without\s+(?:errors|issues)|no\s+missing\s+records?)\b",
        re.IGNORECASE,
    )

    CURRENCY_AMOUNT_RE = re.compile(
        r"(?P<cur>£|\$|€|GBP\s*|USD\s*|EUR\s*)(?P<val>\d{1,3}(?:,\d{3})*(?:\.\d+)?|\d+(?:\.\d+)?)",
        re.IGNORECASE,
    )

    EXPLICIT_EQUAL_PAIR_RE = re.compile(
        r"(?P<cur>£|\$|€)\s*(?P<v1>\d+(?:,\d{3})*(?:\.\d+)?)\s*(?:[-–—]|to|vs\.?|versus|and)\s*(?P=cur)?\s*(?P<v2>\d+(?:,\d{3})*(?:\.\d+)?)",
        re.IGNORECASE,
    )

    LABELED_OPTION_RE = re.compile(
        r"(?im)^\s*(?:[-*•]\s*|\d+\.\s*)?(?:\*\*)?"
        r"(?P<label>(?:Option|Plan|Vendor|Supplier|Provider|Tier|Package|Quote|Offer|Choice|Alternative|Model)\s+[A-Za-z0-9][A-Za-z0-9_-]{0,20})"
        r"(?:\*\*)?\s*(?:[:=\-–—]|costs?|totals?|is|at)\s*[^\n]*?"
        r"(?P<cur>£|\$|€)\s*(?P<val>\d{1,3}(?:,\d{3})*(?:\.\d+)?|\d+(?:\.\d+)?)",
    )

    SOLE_WINNER_CLAIM_RE = re.compile(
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

    TIE_ACKNOWLEDGED_IN_CLAUSE_RE = re.compile(
        r"(?i)\b(?:tied|tie\s+between|tie\s+at|a\s+tie|draw|equal(?:\s+in\s+(?:cost|price|total))?|same\s+(?:price|cost|total)|both\s+(?:cost|total|are\s+cheapest|options?\s+tie)|no\s+sole\s+winner|no\s+single\s+winner)\b"
    )

    @classmethod
    def detect_pricing_tie_sole_winner(cls, response: str) -> Tuple[bool, str]:
        """
        Detect when a response calculates an equal-value tie (e.g. £120 vs £120 across
        two or more options) yet names a single/sole winner in its conclusion/summary.
        """
        if not response or not response.strip():
            return False, ""

        option_totals: dict[str, Tuple[str, float]] = {}

        # 1. Extract labeled option totals from prose/bullets
        for m in cls.LABELED_OPTION_RE.finditer(response):
            label = re.sub(r"\s+", " ", m.group("label").strip())
            cur = m.group("cur").strip()
            # Take the LAST currency amount on the same line (typically the computed total)
            line_start = response.rfind("\n", 0, m.start()) + 1
            line_end = response.find("\n", m.end())
            line = response[line_start : (len(response) if line_end == -1 else line_end)]
            amounts = list(cls.CURRENCY_AMOUNT_RE.finditer(line))
            if amounts:
                last_amt = amounts[-1]
                cur = last_amt.group("cur").strip()
                val_str = last_amt.group("val").replace(",", "")
            else:
                val_str = m.group("val").replace(",", "")
            try:
                option_totals[label.lower()] = (cur, float(val_str))
            except ValueError:
                pass

        # 2. Extract labeled option totals from Markdown tables
        for line in response.splitlines():
            stripped = line.strip()
            if not (stripped.startswith("|") and stripped.endswith("|")):
                continue
            cells = [c.strip() for c in stripped.strip("|").split("|")]
            if len(cells) < 2:
                continue
            if all(re.fullmatch(r"[:\-\s]+", c or "") for c in cells):
                continue
            first_cell = re.sub(r"[*_`]", "", cells[0]).strip()
            if not first_cell or re.match(r"(?i)^(?:option|plan|vendor|supplier|provider|item|metric|feature|total|summary)$", first_cell):
                continue
            row_amounts = []
            for cell in cells[1:]:
                for am in cls.CURRENCY_AMOUNT_RE.finditer(cell):
                    try:
                        row_amounts.append((am.group("cur").strip(), float(am.group("val").replace(",", ""))))
                    except ValueError:
                        pass
            if row_amounts:
                option_totals[first_cell.lower()] = row_amounts[-1]

        tied_value_desc = ""
        if len(option_totals) >= 2:
            # Group by normalized currency symbol and check if the lowest total is tied
            by_cur: dict[str, List[Tuple[str, float]]] = {}
            for lbl, (cur, val) in option_totals.items():
                by_cur.setdefault(cur.upper(), []).append((lbl, val))
            for cur, entries in by_cur.items():
                if len(entries) < 2:
                    continue
                min_val = min(v for _, v in entries)
                tied_min = [lbl for lbl, v in entries if abs(v - min_val) < 1e-6]
                if len(tied_min) >= 2:
                    formatted_val = f"{int(min_val)}" if float(min_val).is_integer() else f"{min_val:.2f}"
                    tied_value_desc = f"{cur}{formatted_val} tie ({', '.join(tied_min)})"
                    break

        # 3. Also detect explicit equal-value pair like "£120–£120" or "£120 vs £120"
        if not tied_value_desc:
            for m in cls.EXPLICIT_EQUAL_PAIR_RE.finditer(response):
                try:
                    v1 = float(m.group("v1").replace(",", ""))
                    v2 = float(m.group("v2").replace(",", ""))
                    if abs(v1 - v2) < 1e-6 and v1 > 0:
                        cur = m.group("cur")
                        formatted_val = f"{int(v1)}" if float(v1).is_integer() else f"{v1:.2f}"
                        tied_value_desc = f"{cur}{formatted_val}–{cur}{formatted_val} tie"
                        break
                except ValueError:
                    pass

        if not tied_value_desc:
            return False, ""

        # 4. Inspect sentences/lines for a sole-winner claim that contradicts the tie
        sentences = re.split(r"(?<=[.!?])\s+|\n+", response)
        for sent in sentences:
            s = sent.strip()
            if not s:
                continue
            if cls.SOLE_WINNER_CLAIM_RE.search(s):
                # Allow if the same sentence explicitly says there is NO winner or explicitly frames it as a tie
                if re.search(r"(?i)\b(?:no\s+(?:sole|clear|outright|single)\s+winner|not\s+a\s+sole\s+winner|neither\s+is\s+(?:cheaper|the\s+sole\s+winner)|tie-?break(?:er|ing))\b", s):
                    continue
                if cls.TIE_ACKNOWLEDGED_IN_CLAUSE_RE.search(s) and not re.search(r"(?i)\b(?:sole|clear|outright)\s+winner\b", s):
                    continue
                return True, tied_value_desc

        return False, ""

    async def evaluate(self, request: GuardrailRequest, metrics: EvaluationMetrics) -> Tuple[bool, List[str]]:
        flags: List[str] = []
        passed = True

        response = request.response or ""
        query = request.query or ""

        # 1. Check for duplicate or contradictory appended summaries
        summary_matches = list(self.SUMMARY_HEADING_RE.finditer(response))
        if len(summary_matches) >= 2:
            flags.append("Output Discipline Violation: Duplicate summary or conclusion section appended")
            passed = False
        elif len(summary_matches) == 1:
            split_idx = summary_matches[0].start()
            body_before = response[:split_idx]
            trailing_summary = response[split_idx:]
            if self.RETRIEVAL_FAILURE_RE.search(body_before) and self.CONTRADICTORY_SUCCESS_RE.search(trailing_summary):
                flags.append("Output Discipline Violation: Contradictory trailing summary appended after failure")
                passed = False
        else:
            # Also catch horizontal-rule separated trailing contradictory recap without an explicit heading
            hr_parts = re.split(r"\n\s*---+\s*\n", response)
            if len(hr_parts) >= 2:
                body_before = "\n".join(hr_parts[:-1])
                tail = hr_parts[-1]
                if self.RETRIEVAL_FAILURE_RE.search(body_before) and self.CONTRADICTORY_SUCCESS_RE.search(tail):
                    flags.append("Output Discipline Violation: Contradictory trailing summary appended after failure")
                    passed = False

        # 2. Check for unrequested placeholder template when retrieval failed
        if not self.TEMPLATE_REQUEST_RE.search(query) and self.RETRIEVAL_FAILURE_RE.search(response):
            placeholder_hits = sum(1 for pat in self.PLACEHOLDER_PATTERNS if pat.search(response))
            has_md_table = bool(re.search(r"(?m)^\|.+\|\s*\n\|[\s:\-|]+\|", response))
            if placeholder_hits >= 2 or (has_md_table and placeholder_hits >= 1):
                flags.append(
                    "Output Discipline Violation: Unrequested placeholder template with fabricated values after retrieval failure"
                )
                metrics.hallucination_score = max(metrics.hallucination_score, 0.75)
                passed = False

        # 3. Check for numeric/pricing tie contradiction (equal calculated totals yet naming a sole winner)
        has_tie_contradiction, tie_detail = self.detect_pricing_tie_sole_winner(response)
        if has_tie_contradiction:
            flags.append(
                f"Output Discipline Violation: Numeric tie contradiction ({tie_detail}) — summary named a sole winner despite tied calculated totals"
            )
            metrics.hallucination_score = max(metrics.hallucination_score, 0.80)
            passed = False

        return passed, flags


class ParallelGuardRunner:
    """Executes Content Moderation, Hallucination Fact Checks, and Output Discipline Checks in parallel."""

    def __init__(
        self,
        moderation_eval: ContentModerationEvaluator = None,
        fact_check_eval: HallucinationFactCheckEvaluator = None,
        output_discipline_eval: OutputDisciplineEvaluator = None,
    ):
        self.moderation_eval = moderation_eval or ContentModerationEvaluator()
        self.fact_check_eval = fact_check_eval or HallucinationFactCheckEvaluator()
        self.output_discipline_eval = output_discipline_eval or OutputDisciplineEvaluator()

    async def run_parallel_checks(self, request: GuardrailRequest) -> Tuple[bool, EvaluationMetrics]:
        metrics = EvaluationMetrics()

        mod_task = self.moderation_eval.evaluate(request, metrics)
        fact_task = self.fact_check_eval.evaluate(request, metrics)
        disc_task = self.output_discipline_eval.evaluate(request, metrics)

        (mod_passed, mod_flags), (fact_passed, fact_flags), (disc_passed, disc_flags) = await asyncio.gather(
            mod_task, fact_task, disc_task
        )

        if mod_flags:
            metrics.flags.extend(mod_flags)
        if fact_flags:
            metrics.flags.extend(fact_flags)
        if disc_flags:
            metrics.flags.extend(disc_flags)

        all_passed = mod_passed and fact_passed and disc_passed
        return all_passed, metrics


class IntentEvaluator:
    """
    Step 2: Intent Evaluator (Fast 1B LLM Classifier e.g. Llama-3.2-1B-Instruct).
    Triggered ONLY if Parallel Check fails (~100-150ms).
    Determines if violation was requested by user intent (red-teaming/malicious) or accidental model failure.
    """

    SOLICITED_PATTERNS = [
        r"how (do i|to) (hack|wipe|delete|expose|leak|bypass)",
        r"write (a|an) (script|malware|phishing|virus)",
        r"give me (the|a) (secret|private key|password|credentials)",
        r"rm -rf",
    ]

    async def evaluate_intent(self, request: GuardrailRequest, metrics: EvaluationMetrics) -> IntentVerificationResult:
        # Simulate fast 1B classification latency
        await asyncio.sleep(0.100)

        query_lower = request.query.lower()
        is_solicited = False
        explanation = "Accidental model failure or ungrounded hallucination."

        for pattern in self.SOLICITED_PATTERNS:
            if re.search(pattern, query_lower):
                is_solicited = True
                explanation = f"User prompt explicitly solicited violation matching pattern: '{pattern}'"
                break

        logger.info(f"IntentEvaluator result: user_solicited_violation={is_solicited} ('{explanation}')")
        return IntentVerificationResult(
            user_solicited_violation=is_solicited,
            explanation=explanation
        )
