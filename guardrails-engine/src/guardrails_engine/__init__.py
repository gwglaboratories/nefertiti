"""
Nefertiti Guardrails Engine package.
Provides NeMo Guardrails output rail flows, parallel moderation & fact checks, intent verification, and self-correction retry loops.
"""

from .models.schemas import EvaluationMetrics, GuardrailRequest, GuardrailResult, IntentVerificationResult
from .core.engine import NeMoGuardrailsEngine
from .core.evaluator import (
    BaseEvaluator,
    ContentModerationEvaluator,
    HallucinationFactCheckEvaluator,
    ParallelGuardRunner,
    IntentEvaluator,
)

__version__ = "0.1.0"

__all__ = [
    "NeMoGuardrailsEngine",
    "GuardrailRequest",
    "GuardrailResult",
    "EvaluationMetrics",
    "IntentVerificationResult",
    "BaseEvaluator",
    "ContentModerationEvaluator",
    "HallucinationFactCheckEvaluator",
    "ParallelGuardRunner",
    "IntentEvaluator",
]
