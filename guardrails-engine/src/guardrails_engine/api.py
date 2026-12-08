from fastapi import FastAPI, HTTPException, Header, Depends
from pydantic import BaseModel
from typing import Optional, Dict, Any

from guardrails_engine.models.schemas import GuardrailRequest, GuardrailResult
from guardrails_engine.core.engine import NeMoGuardrailsEngine
from guardrails_engine.utils.logger import logger

app = FastAPI(
    title="Nefertiti Guardrails & Content Filtering Engine API",
    version="0.1.0",
    description="HTTP API for NeMo Guardrails output interception, safety moderation, fact checking, and intent evaluation.",
)

# Initialize single engine instance
engine = NeMoGuardrailsEngine()


class ClassifyTier3Request(BaseModel):
    filtered_content: str


@app.get("/health")
async def health_check():
    return {
        "status": "ok",
        "service": "guardrails-engine",
        "nemo_rails_loaded": engine.nemo_rails is not None,
    }


@app.post("/api/guardrails/evaluate", response_model=GuardrailResult)
async def evaluate_guardrails_endpoint(request: GuardrailRequest):
    """
    Evaluates agent response output against parallel moderation & fact checks, intent verification, and refinement loops.
    """
    try:
        result = await engine.process_async(request)
        return result
    except Exception as e:
        logger.error(f"Error processing guardrail evaluation: {e}")
        raise HTTPException(status_code=500, detail=str(e))


@app.post("/api/guardrails/classify-tier3")
async def classify_tier3_endpoint(payload: ClassifyTier3Request):
    """
    Categorizes Tier 3 task output into actions_taken, files_generated, and blocking_errors_encountered.
    """
    try:
        summary_data = engine.classify_tier3_summary(payload.filtered_content)
        return summary_data
    except Exception as e:
        logger.error(f"Error classifying Tier 3 output: {e}")
        raise HTTPException(status_code=500, detail=str(e))
