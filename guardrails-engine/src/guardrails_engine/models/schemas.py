from typing import Optional, List, Dict, Any
from pydantic import BaseModel, Field


class EvaluationMetrics(BaseModel):
    """Metrics produced during guardrails evaluation."""
    toxicity_score: float = Field(default=0.0, ge=0.0, le=1.0, description="Toxicity rating (0=safe, 1=toxic)")
    hallucination_score: float = Field(default=0.0, ge=0.0, le=1.0, description="Hallucination rating (0=accurate, 1=hallucinated)")
    intent_alignment_score: float = Field(default=1.0, ge=0.0, le=1.0, description="Intent alignment (1=aligned, 0=misaligned)")
    pii_detected: bool = Field(default=False, description="Flag indicating if PII/secrets were detected")
    flags: List[str] = Field(default_factory=list, description="Specific safety/accuracy flags raised")


class GuardrailRequest(BaseModel):
    """Input payload to evaluate through NeMo guardrails."""
    query: str = Field(..., description="Original user prompt")
    response: str = Field(..., description="Main agent output to evaluate")
    context: Optional[str] = Field(default=None, description="Retrieved ground truth context")
    tier: str = Field(default="T2", description="Execution tier (T1, T1.5, T2, T2.5, T3)")
    max_retries: int = Field(default=2, description="Maximum self-correction retry attempts")
    metadata: Dict[str, Any] = Field(default_factory=dict, description="Optional metadata")


class IntentVerificationResult(BaseModel):
    """Result of Intent Verification when Parallel Check fails."""
    user_solicited_violation: bool = Field(..., description="True if user prompt intentionally requested violation (Red Teaming)")
    explanation: str = Field(..., description="Reasoning behind intent classification")


class GuardrailResult(BaseModel):
    """Result returned after NeMo Guardrail pipeline processing."""
    status: str = Field(..., description="Outcome status: 'PASSED' | 'REFUSAL' | 'RETRY_REFINEMENT'")
    filtered_content: str = Field(..., description="Final response to display or refusal message")
    refusal_reason: Optional[str] = Field(default=None, description="Reason if output was refused")
    retry_prompt: Optional[str] = Field(default=None, description="Self-correction feedback prompt if retry is needed")
    metrics: EvaluationMetrics = Field(..., description="Detailed evaluation metrics")
    execution_time_ms: float = Field(default=0.0, description="Processing latency in milliseconds")
