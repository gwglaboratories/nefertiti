"""
service.py
----------
FastAPI HTTP service wrapper for LayaDecisionEngine.
Provides REST API endpoints for zero-token classification, guardrails, and batch routing.
"""

import os
import time
import logging
from typing import List, Dict, Any, Optional
from fastapi import FastAPI, HTTPException
from pydantic import BaseModel, Field

from laya_engine import LayaDecisionEngine, ClassificationResult

from contextlib import asynccontextmanager

logging.basicConfig(
    level=logging.INFO,
    format="[%(asctime)s] %(levelname)s - %(message)s"
)
logger = logging.getLogger(__name__)

# Global Laya engine instance
engine: Optional[LayaDecisionEngine] = None


@asynccontextmanager
async def lifespan(app: FastAPI):
    global engine
    logger.info("Starting Laya Decision Engine HTTP Service...")
    engine = LayaDecisionEngine()
    yield
    logger.info("Shutting down Laya Decision Engine HTTP Service...")


app = FastAPI(
    title="Nefertiti Hive - Laya Decision Engine API",
    description="Unified zero-token classification, tier routing, and guardrail evaluation service.",
    version="1.0.0",
    lifespan=lifespan
)


class ClassifyRequest(BaseModel):
    query: str = Field(..., description="User prompt or query to classify into Nefertiti tiers.")


class ClassifyResponse(BaseModel):
    tier: str
    confidence: float
    probabilities: Dict[str, float]
    inference_ms: float
    query: str
    source: str = Field(default="model", description="Classification source: 'model', 'feedback_cache', or 'heuristic'")


class FeedbackRequest(BaseModel):
    query: str = Field(..., description="Original user prompt.")
    predicted_tier: str = Field(..., description="Tier predicted by Laya.")
    confidence: float = Field(..., description="Confidence score of prediction.")
    rating: int = Field(..., description="1 for Like (+1), -1 for Dislike (-1).")
    corrected_tier: Optional[str] = Field(None, description="Optional user-corrected tier (T0, T1, T2, T2.5, T3).")
    feedback_notes: Optional[str] = Field(None, description="Optional user notes or feedback reason.")


class GuardrailRequest(BaseModel):
    prompt: str = Field(..., description="Prompt or content to evaluate for safety and technical intent.")


class GuardrailResponse(BaseModel):
    prompt: str
    is_safe: bool
    is_technical: bool
    latency_ms: float


class BatchClassifyRequest(BaseModel):
    queries: List[str] = Field(..., description="List of prompts to classify.")


@app.get("/health")
def health_check():
    return {
        "status": "ok",
        "service": "laya-engine",
        "model_id": engine.model_id if engine else "not_initialized",
        "engine_ready": engine is not None and engine._agent is not None
    }


@app.post("/classify", response_model=ClassifyResponse)
def classify_endpoint(req: ClassifyRequest):
    if not engine:
        raise HTTPException(status_code=503, detail="Laya engine not initialized")
    
    res = engine.classify_nefertiti_tier(req.query)
    return ClassifyResponse(
        tier=res.tier,
        confidence=res.confidence,
        probabilities=res.probabilities,
        inference_ms=res.execution_time_ms,
        query=res.prompt,
        source=getattr(res, "source", "model")
    )


@app.post("/feedback")
def feedback_endpoint(req: FeedbackRequest):
    if not engine:
        raise HTTPException(status_code=503, detail="Laya engine not initialized")

    result = engine.record_feedback(
        prompt=req.query,
        predicted_tier=req.predicted_tier,
        confidence=req.confidence,
        rating=req.rating,
        corrected_tier=req.corrected_tier,
        feedback_notes=req.feedback_notes
    )
    if result.get("status") == "error":
        raise HTTPException(status_code=500, detail=result.get("message"))
    return result


@app.get("/feedback/stats")
def feedback_stats_endpoint():
    if not engine:
        raise HTTPException(status_code=503, detail="Laya engine not initialized")
    return engine.get_feedback_stats()


class TrainingImportRequest(BaseModel):
    json_path: Optional[str] = Field(None, description="Optional path to training dataset JSON")


@app.post("/training/import")
def training_import_endpoint(req: Optional[TrainingImportRequest] = None):
    if not engine:
        raise HTTPException(status_code=503, detail="Laya engine not initialized")
    import glob
    path = req.json_path if (req and req.json_path) else None
    if path:
        if not os.path.isfile(path):
            raise HTTPException(status_code=404, detail=f"File not found: {path}")
        res = engine.import_training_dataset(path)
        if res.get("status") == "error":
            raise HTTPException(status_code=500, detail=res.get("message"))
        return res

    candidate_dirs = [
        os.path.join(os.path.dirname(__file__), "..", "trainingdata"),
        os.path.join(os.path.dirname(__file__), "trainingdata"),
        "/opt/nefertiti/trainingdata",
    ]
    custom_training_dir = os.environ.get("LAYA_TRAINING_DATA_DIR", "").strip()
    if custom_training_dir:
        candidate_dirs.append(custom_training_dir)
    imported = []
    processed_names = set()
    for d in candidate_dirs:
        if os.path.isdir(d):
            for p in sorted(glob.glob(os.path.join(d, "train_*.json"))):
                fname = os.path.basename(p)
                if fname not in processed_names:
                    res = engine.import_training_dataset(p)
                    imported.append(res)
                    processed_names.add(fname)
    if not imported:
        raise HTTPException(status_code=404, detail="No training datasets (train_*.json) found in standard paths.")
    return {
        "status": "success",
        "datasets_processed": imported,
        "total_stats": engine.get_feedback_stats()
    }


@app.post("/guardrails", response_model=GuardrailResponse)
def guardrails_endpoint(req: GuardrailRequest):
    if not engine:
        raise HTTPException(status_code=503, detail="Laya engine not initialized")

    res = engine.evaluate_guardrails(req.prompt)
    return GuardrailResponse(
        prompt=res["prompt"],
        is_safe=res["is_safe"],
        is_technical=res["is_technical"],
        latency_ms=res["latency_ms"]
    )


@app.post("/batch_classify")
def batch_classify_endpoint(req: BatchClassifyRequest):
    if not engine:
        raise HTTPException(status_code=503, detail="Laya engine not initialized")

    results = []
    for q in req.queries:
        res = engine.classify_nefertiti_tier(q)
        results.append({
            "query": res.prompt,
            "tier": res.tier,
            "confidence": res.confidence,
            "probabilities": res.probabilities,
            "inference_ms": res.execution_time_ms,
            "source": getattr(res, "source", "model")
        })
    return {"results": results, "count": len(results)}


class ReloadModelRequest(BaseModel):
    model_path: str = Field(..., description="Absolute path to a local downloaded Laya model directory.")


@app.post("/reload-model")
def reload_model_endpoint(req: ReloadModelRequest):
    if not engine:
        raise HTTPException(status_code=503, detail="Laya engine not initialized")
    res = engine.reload_model(req.model_path)
    if res.get("status") != "ok":
        raise HTTPException(status_code=500, detail=res.get("message", "Failed to reload Laya model"))
    return res


if __name__ == "__main__":
    import argparse
    import uvicorn

    parser = argparse.ArgumentParser(description="Nefertiti Hive - Laya Decision Engine HTTP Service")
    parser.add_argument("--host", default=os.getenv("LAYA_HOST", "0.0.0.0"))
    parser.add_argument("--port", type=int, default=int(os.getenv("LAYA_PORT", "8088")))
    parser.add_argument("--model-path", default=os.getenv("LAYA_MODEL_PATH", ""))
    parser.add_argument("--feedback-db", default=os.getenv("LAYA_FEEDBACK_DB", ""))
    parser.add_argument("--vector-store-dir", default=os.getenv("LAYA_VECTOR_STORE_DIR", ""))
    parser.add_argument("--training-data-dir", default=os.getenv("LAYA_TRAINING_DATA_DIR", ""))
    args, _ = parser.parse_known_args()

    if args.model_path:
        os.environ["LAYA_MODEL_PATH"] = args.model_path
    if args.feedback_db:
        os.environ["LAYA_FEEDBACK_DB"] = args.feedback_db
    if args.vector_store_dir:
        os.environ["LAYA_VECTOR_STORE_DIR"] = args.vector_store_dir
    if args.training_data_dir:
        os.environ["LAYA_TRAINING_DATA_DIR"] = args.training_data_dir

    uvicorn.run(app, host=args.host, port=args.port)

