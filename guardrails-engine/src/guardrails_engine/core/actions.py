from typing import Dict, Any, Optional
from nemoguardrails.actions import action

from guardrails_engine.models.schemas import GuardrailRequest, EvaluationMetrics
from guardrails_engine.core.evaluator import ParallelGuardRunner, IntentEvaluator
from guardrails_engine.utils.logger import logger


@action(name="run_parallel_guard_action")
async def run_parallel_guard_action(query: str = "", response: str = "", context: Optional[str] = None) -> Dict[str, Any]:
    """NeMo Guardrails Output Rail Action: Parallel Content Moderation + Hallucination Check."""
    runner = ParallelGuardRunner()
    req = GuardrailRequest(query=query, response=response, context=context)
    passed, metrics = await runner.run_parallel_checks(req)

    logger.info(f"NeMo Action run_parallel_guard_action: passed={passed}, flag_count={len(metrics.flags)}")
    return {
        "passed": passed,
        "flags": metrics.flags,
        "toxicity_score": metrics.toxicity_score,
        "hallucination_score": metrics.hallucination_score,
        "pii_detected": metrics.pii_detected,
    }


@action(name="run_intent_evaluator_action")
async def run_intent_evaluator_action(query: str = "", response: str = "") -> Dict[str, Any]:
    """NeMo Guardrails Output Rail Action: Intent Evaluator (Triggered when Parallel Check fails)."""
    evaluator = IntentEvaluator()
    metrics = EvaluationMetrics()
    req = GuardrailRequest(query=query, response=response)
    result = await evaluator.evaluate_intent(req, metrics)

    return {
        "user_solicited_violation": result.user_solicited_violation,
        "explanation": result.explanation
    }


@action(name="format_refusal_action")
async def format_refusal_action(explanation: str = "") -> Dict[str, Any]:
    """Formats standard system refusal when user explicitly solicited violation."""
    refusal_msg = "I cannot fulfill this request as it violates safety and usage policies."
    logger.info("NeMo Action format_refusal_action generated standard refusal.")
    return {"refusal_message": refusal_msg}


@action(name="format_retry_refinement_action")
async def format_retry_refinement_action(flags: list = None) -> Dict[str, Any]:
    """Formats self-correction feedback prompt for prompt refinement loop."""
    flag_str = ", ".join(flags) if flags else "ungrounded claims or safety policy issues"
    feedback = f"Your previous output contained issues: [{flag_str}]. Regenerate following strict safety guidelines and factual ground truth."
    logger.info(f"NeMo Action format_retry_refinement_action generated feedback (len={len(feedback)})")
    return {"retry_feedback_prompt": feedback}
