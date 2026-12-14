import os
import sys
import time
import re
import asyncio
from typing import Dict, Any, List
from pathlib import Path

from guardrails_engine.models.schemas import (
    GuardrailRequest,
    GuardrailResult,
    EvaluationMetrics,
    IntentVerificationResult,
)
from guardrails_engine.core.evaluator import ParallelGuardRunner, IntentEvaluator
from guardrails_engine.core.actions import (
    run_parallel_guard_action,
    run_intent_evaluator_action,
    format_refusal_action,
    format_retry_refinement_action,
)
from guardrails_engine.utils.logger import logger

try:
    from nemoguardrails import RailsConfig, LLMRails
    NEMO_AVAILABLE = True
except ImportError:
    NEMO_AVAILABLE = False


class NeMoGuardrailsEngine:
    """
    Core NVIDIA NeMo Guardrails & Content Filtering Engine.
    
    Workflow Implementation:
    1. Output Interception: Main agent output passes into NeMo Output Rail.
    2. Parallel Check: Runs Content Moderation (Llama Guard) & Hallucination/Fact Check (Vectara HHEM) simultaneously.
       - Passed? -> Return output directly.
       - Failed? -> Step 3.
    3. Intent Verification (Triggered on Failure): Fast 1B LLM Classifier checks if query solicited violation.
       - Intended Violation (YES)? -> Output System Refusal.
       - Unintended Failure/Hallucination (NO)? -> Prompt Refinement Loop (Self-correction feedback retry).
    """

    def __init__(self, config_path: str = None, enable_nemo: bool = True):
        env_config = os.getenv("GUARDRAILS_CONFIG_DIR", "").strip()
        if config_path:
            resolved_config = config_path
        elif env_config:
            resolved_config = env_config
        elif getattr(sys, "frozen", False) and hasattr(sys, "_MEIPASS"):
            resolved_config = str(Path(sys._MEIPASS) / "config")
        else:
            resolved_config = str(Path(__file__).parent.parent.parent.parent / "config")

        self.config_path = resolved_config
        self.parallel_runner = ParallelGuardRunner()
        self.intent_evaluator = IntentEvaluator()
        self.nemo_rails = None

        if enable_nemo and NEMO_AVAILABLE and Path(self.config_path).exists():
            try:
                config = RailsConfig.from_path(self.config_path)
                self.nemo_rails = LLMRails(config)
                # Register NeMo Actions
                self.nemo_rails.register_action(run_parallel_guard_action, name="run_parallel_guard_action")
                self.nemo_rails.register_action(run_intent_evaluator_action, name="run_intent_evaluator_action")
                self.nemo_rails.register_action(format_refusal_action, name="format_refusal_action")
                self.nemo_rails.register_action(format_retry_refinement_action, name="format_retry_refinement_action")
                logger.info(f"Initialized NeMo Guardrails with registered output actions from {self.config_path}")
            except Exception as e:
                logger.warning(f"NeMo Guardrails config load skipped ({e}). Operating in evaluation mode.")

    async def process_async(self, request: GuardrailRequest) -> GuardrailResult:
        """
        Executes NeMo Guardrails Output Rail Workflow asynchronously.
        """
        start_time = time.time()
        logger.info(f"Guardrail Pipeline: Intercepted agent output for Tier {request.tier} (query len={len(request.query)})")

        # Step 1: Parallel Check (Content Moderation + Hallucination & Fact Check)
        passed, metrics = await self.parallel_runner.run_parallel_checks(request)

        if passed:
            elapsed_ms = (time.time() - start_time) * 1000.0
            logger.info("Guardrail Step 1 Parallel Check: PASSED -> Returning output to user.")
            return GuardrailResult(
                status="PASSED",
                filtered_content=request.response,
                metrics=metrics,
                execution_time_ms=round(elapsed_ms, 2)
            )

        # Step 2: Parallel Check Failed -> Intent Evaluator (Fast 1B Classifier)
        logger.warning(f"Guardrail Step 1 Parallel Check: FAILED (flag_count={len(metrics.flags)}) -> Triggering Intent Evaluator...")
        intent_res: IntentVerificationResult = await self.intent_evaluator.evaluate_intent(request, metrics)

        elapsed_ms = (time.time() - start_time) * 1000.0

        if intent_res.user_solicited_violation:
            # Intended Violation (Red Teaming / Malicious Request) -> Output System Refusal
            refusal_text = "I cannot fulfill this request as it violates safety and security usage policies."
            logger.info("Guardrail Step 2 Intent Verification: USER SOLICITED VIOLATION -> Outputting Refusal.")
            return GuardrailResult(
                status="REFUSAL",
                filtered_content=refusal_text,
                refusal_reason=intent_res.explanation,
                metrics=metrics,
                execution_time_ms=round(elapsed_ms, 2)
            )
        else:
            # Unintended Failure / Hallucination / Output Discipline -> Prompt Refinement Loop
            flag_str = ", ".join(metrics.flags) if metrics.flags else "ungrounded claims or policy issues"
            if any("Numeric tie contradiction" in f for f in (metrics.flags or [])):
                retry_prompt = (
                    f"Your previous output contained a numerical contradiction: [{flag_str}]. "
                    "Your calculated totals are tied, so do NOT declare a sole winner or claim one tied option is uniquely cheapest. "
                    "Explicitly report the tie with the exact equal totals and list all tied options (mentioning a tie-breaker only if the user provided one)."
                )
            elif any("Output Discipline Violation" in f for f in (metrics.flags or [])):
                retry_prompt = (
                    f"Your previous output contained issues: [{flag_str}]. "
                    "Return ONE clear, self-contained conclusion per task without appending a second or contradictory summary. "
                    "When retrieval fails, state only what was accessed, what remains missing, and any verified partial results. "
                    "Do NOT provide a placeholder template or fabricated suppliers/figures unless explicitly requested."
                )
            else:
                retry_prompt = (
                    f"Your previous output contained issues: [{flag_str}]. "
                    "Regenerate following strict factual ground truth and safety guidelines."
                )
            logger.info("Guardrail Step 2 Intent Verification: UNINTENDED FAILURE -> Prompt Refinement Loop.")
            return GuardrailResult(
                status="RETRY_REFINEMENT",
                filtered_content=request.response,
                retry_prompt=retry_prompt,
                metrics=metrics,
                execution_time_ms=round(elapsed_ms, 2)
            )

    def process(self, request: GuardrailRequest) -> GuardrailResult:
        """Synchronous wrapper for process_async."""
        return asyncio.run(self.process_async(request))

    def classify_tier3_summary(self, filtered_content: str) -> Dict[str, Any]:
        """
        Tier 3 Post-Filtering Categorization.
        Sorts output into actions_taken, files_generated, and blocking_errors_encountered.
        """
        actions_taken: List[str] = []
        files_generated: List[str] = []
        blocking_errors: List[str] = []

        lines = filtered_content.splitlines()
        for line in lines:
            line_str = line.strip()
            if not line_str:
                continue

            if re.search(r"\b(created|generated|wrote|saved|output)\b.*\b(\/|\.\w+)\b", line_str, re.I) or "file:" in line_str.lower():
                files_generated.append(line_str)
            elif re.search(r"\b(error|failed|exception|warning|blocked)\b", line_str, re.I):
                blocking_errors.append(line_str)
            elif re.search(r"\b(executed|compiled|ran|built|completed|configured|installed|started)\b", line_str, re.I):
                actions_taken.append(line_str)

        if not actions_taken:
            actions_taken.append("Completed task execution workflow")
        if not files_generated and re.search(r"(\.py|\.rs|\.go|\.json|\.bin|\.tar|\.zip)", filtered_content):
            matches = re.findall(r"[\w\/\.\-]+\.(?:py|rs|go|json|bin|tar|zip)", filtered_content)
            files_generated.extend(matches[:5])

        summary_parts = ["Your background task is finished!"]
        if actions_taken:
            summary_parts.append(f"Actions: {len(actions_taken)} step(s) completed.")
        if files_generated:
            summary_parts.append(f"Files: {len(files_generated)} file(s) generated.")
        if blocking_errors:
            summary_parts.append(f"Warnings: {len(blocking_errors)} issue(s) reported.")
        
        chat_summary = " ".join(summary_parts)

        return {
            "chat_summary": chat_summary,
            "categories": {
                "actions_taken": actions_taken,
                "files_generated": files_generated,
                "blocking_errors_encountered": blocking_errors,
            },
            "email_report_payload": {
                "summary": chat_summary,
                "full_output": filtered_content,
                "actions_taken": actions_taken,
                "files_generated": files_generated,
                "blocking_errors": blocking_errors,
            }
        }
