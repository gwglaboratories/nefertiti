"""
laya_engine.py
--------------
Object-Oriented Python wrapper for Laya decision, routing, triage, and guardrail models.
Implements LayaDecisionEngine to evaluate low-latency zero-token classification.
"""

import os
import time
import json
import sqlite3
import re
import numpy as np
import logging
from typing import Dict, List, Any, Optional
from dataclasses import dataclass, field

# Force CPU execution to prevent GPU kernel version mismatches
os.environ["CUDA_VISIBLE_DEVICES"] = ""

try:
    import laya
except ImportError:
    laya = None

logger = logging.getLogger(__name__)

@dataclass
class ClassificationResult:
    prompt: str
    tier: str
    probabilities: Dict[str, float]
    confidence: float
    execution_time_ms: float
    source: str = "model"


class LayaDecisionEngine:
    """
    Object-Oriented Engine Manager for testing Laya generalized decision,
    semantic routing, guardrail evaluation, and continuous user feedback learning.
    """

    def __init__(
        self,
        model_id: Optional[str] = None,
        fallback_tier: str = "T1",
        db_path: Optional[str] = None
    ):
        env_model_path = os.getenv("LAYA_MODEL_PATH", "").strip()
        env_model_id = os.getenv("LAYA_MODEL_ID", "").strip()
        self.model_id = model_id or env_model_path or env_model_id or "convaiinnovations/laya"
        self.fallback_tier = fallback_tier
        self.db_path = db_path or os.getenv(
            "LAYA_FEEDBACK_DB",
            os.path.join(os.path.dirname(__file__), "laya_feedback.db")
        )
        self._agent: Optional[Any] = None
        self._embed_fn: Optional[Any] = None
        self._vector_matrix: Optional[np.ndarray] = None
        self._vector_mean: Optional[np.ndarray] = None
        self._vector_centered_matrix: Optional[np.ndarray] = None
        self._vector_metadata: List[Dict[str, Any]] = []

        self._initialize_agent()
        self._initialize_db()
        self._initialize_vector_store()

    def _initialize_agent(self):
        if laya is None:
            return

        # Respect offline-by-default desktop mode: if LAYA_OFFLINE_ONLY=1 and no local model
        # directory is present, skip remote HuggingFace downloads and operate via cache/heuristics.
        offline_only = os.getenv("LAYA_OFFLINE_ONLY", "").strip().lower() in ("1", "true", "yes")
        if offline_only and not os.path.isdir(self.model_id):
            os.environ.setdefault("HF_HUB_OFFLINE", "1")
            os.environ.setdefault("TRANSFORMERS_OFFLINE", "1")
            if not os.path.exists(self.model_id):
                logger.info(
                    "LAYA_OFFLINE_ONLY is active and local model directory '%s' is not installed yet; "
                    "checking local HF cache only (no outbound network requests).",
                    self.model_id,
                )

        try:
            logger.info("Initializing Laya Agent with model_id=%s...", self.model_id)
            self._agent = laya.Agent(self.model_id)
            self._embed_fn = laya.embed_fn_from_agent(self._agent)
            logger.info("Laya Agent and embedding encoder initialized successfully.")
        except Exception as err:
            logger.error("Failed to initialize Laya Agent: %s", err)
            self._agent = None
            self._embed_fn = None

    def reload_model(self, model_path: str) -> Dict[str, Any]:
        """Hot-reload the Laya Agent from a newly downloaded local model directory."""
        clean = (model_path or "").strip()
        if not clean or not os.path.isdir(clean):
            return {"status": "error", "message": f"Model directory not found: {clean}"}
        self.model_id = clean
        self._agent = None
        self._embed_fn = None
        self._initialize_agent()
        ready = self._agent is not None
        return {
            "status": "ok" if ready else "error",
            "model_id": self.model_id,
            "engine_ready": ready,
        }

    def _initialize_db(self):
        """Initialize the SQLite database for feedback caching and continuous active learning."""
        try:
            with sqlite3.connect(self.db_path) as conn:
                cursor = conn.cursor()
                cursor.execute("""
                    CREATE TABLE IF NOT EXISTS laya_feedback (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        prompt TEXT NOT NULL,
                        prompt_normalized TEXT NOT NULL,
                        predicted_tier TEXT NOT NULL,
                        confidence REAL NOT NULL,
                        rating INTEGER NOT NULL, -- 1 = Like, -1 = Dislike
                        corrected_tier TEXT,
                        feedback_notes TEXT,
                        created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
                    )
                """)
                cursor.execute("""
                    CREATE INDEX IF NOT EXISTS idx_laya_fb_prompt
                    ON laya_feedback(prompt_normalized);
                """)
                conn.commit()
            logger.info("Laya Feedback SQLite database initialized at %s", self.db_path)
            self._auto_import_default_datasets()
        except Exception as err:
            logger.error("Failed to initialize Laya feedback database: %s", err)

    def _auto_import_default_datasets(self):
        """Automatically find and import all default training datasets (train_1, train_2, train_2.5, train_3) if available."""
        import glob
        candidate_dirs = [
            os.path.join(os.path.dirname(__file__), "..", "trainingdata"),
            os.path.join(os.path.dirname(__file__), "trainingdata"),
            "/opt/nefertiti/trainingdata",
        ]
        custom_training_dir = os.environ.get("LAYA_TRAINING_DATA_DIR", "").strip()
        if custom_training_dir:
            candidate_dirs.append(custom_training_dir)
        imported_files = set()
        for d in candidate_dirs:
            if os.path.isdir(d):
                pattern = os.path.join(d, "train_*.json")
                for p in sorted(glob.glob(pattern)):
                    fname = os.path.basename(p)
                    if fname not in imported_files:
                        logger.info("Found training dataset at %s. Ensuring ingestion...", p)
                        self.import_training_dataset(p)
                        imported_files.add(fname)

    def import_training_dataset(self, json_path: str) -> Dict[str, Any]:
        """
        Import verified training data (e.g. train_2.5.json) into feedback memory
        for instantaneous zero-latency pre-classification cache hits and exemplar learning.
        """
        if not os.path.exists(json_path):
            return {"status": "error", "message": f"File not found: {json_path}"}

        try:
            with open(json_path, "r", encoding="utf-8") as f:
                data = json.load(f)

            metadata = data.get("dataset_metadata", {})
            dataset_name = metadata.get("dataset_name", os.path.basename(json_path))
            examples = data.get("examples", [])
            if not examples:
                return {"status": "warning", "message": "No examples found in dataset"}

            imported_count = 0
            skipped_count = 0

            with sqlite3.connect(self.db_path) as conn:
                cursor = conn.cursor()
                for item in examples:
                    payload = item.get("model_payload", {})
                    text = payload.get("text", "").strip()
                    if not text:
                        continue

                    raw_label = payload.get("label", 2.5)
                    tier_str = f"T{raw_label}" if not str(raw_label).startswith("T") else str(raw_label)
                    analysis = item.get("analysis_metadata", {})
                    intent_style = analysis.get("intent_style", "Training Example")

                    p_norm = self._normalize_prompt(text)

                    # Check if already present to guarantee idempotency
                    cursor.execute("SELECT id FROM laya_feedback WHERE prompt_normalized = ? LIMIT 1", (p_norm,))
                    if cursor.fetchone():
                        skipped_count += 1
                        continue

                    cursor.execute("""
                        INSERT INTO laya_feedback (
                            prompt, prompt_normalized, predicted_tier, confidence, rating, corrected_tier, feedback_notes
                        ) VALUES (?, ?, ?, ?, ?, ?, ?)
                    """, (
                        text,
                        p_norm,
                        tier_str,
                        1.0,
                        1,
                        tier_str,
                        f"Training Data [{dataset_name}]: {intent_style}"
                    ))
                    imported_count += 1

                conn.commit()

            logger.info(
                "Training dataset import completed for '%s': %d imported, %d already present",
                dataset_name, imported_count, skipped_count
            )
            return {
                "status": "success",
                "dataset_name": dataset_name,
                "total_examples": len(examples),
                "imported": imported_count,
                "skipped": skipped_count
            }
        except Exception as err:
            logger.error("Failed to import training dataset from %s: %s", json_path, err)
            return {"status": "error", "message": str(err)}

    def _normalize_prompt(self, prompt: str) -> str:
        cleaned = re.sub(r'[\?\.!,;]+$', '', prompt.strip().lower())
        return " ".join(cleaned.split())

    def _check_feedback_cache(self, prompt: str) -> Optional[Dict[str, Any]]:
        """
        Pre-Classification Lookup: Check if feedback memory contains a verified tier
        or user correction for this prompt before running model inference.
        """
        p_norm = self._normalize_prompt(prompt)
        try:
            with sqlite3.connect(self.db_path) as conn:
                conn.row_factory = sqlite3.Row
                cursor = conn.cursor()
                # Prioritize user corrections or positive ratings
                cursor.execute("""
                    SELECT corrected_tier, predicted_tier, rating
                    FROM laya_feedback
                    WHERE prompt_normalized = ?
                    ORDER BY (CASE WHEN corrected_tier IS NOT NULL AND corrected_tier != '' THEN 2 WHEN rating > 0 THEN 1 ELSE 0 END) DESC, id DESC
                    LIMIT 1
                """, (p_norm,))
                row = cursor.fetchone()
                if row:
                    effective_tier = row["corrected_tier"] if (row["corrected_tier"] and row["corrected_tier"].strip()) else row["predicted_tier"]
                    # If it was rated positively or corrected, return as pre-classification cache hit
                    if (row["corrected_tier"] and row["corrected_tier"].strip()) or row["rating"] > 0:
                        return {
                            "tier": effective_tier,
                            "rating": row["rating"],
                            "has_correction": bool(row["corrected_tier"])
                        }
        except Exception as err:
            logger.warning("Feedback cache lookup failed: %s", err)
        return None

    def _initialize_vector_store(self):
        """Load in-memory 1024-dimensional vectors and compute mean-centered normalized matrix to eliminate embedding anisotropy."""
        custom_vec_dir = os.getenv("LAYA_VECTOR_STORE_DIR", "").strip()
        vec_dir = custom_vec_dir if custom_vec_dir else os.path.join(os.path.dirname(os.path.abspath(self.db_path)), "vector_store")
        vec_path = os.path.join(vec_dir, "vectors.npy")
        meta_path = os.path.join(vec_dir, "metadata.json")

        if os.path.exists(vec_path) and os.path.exists(meta_path):
            try:
                self._vector_matrix = np.load(vec_path).astype(np.float32)
                # Mean-center and L2-normalize to remove ModernBERT cone anisotropy
                # (raw cosine median ~0.86 -> mean-centered median ~-0.01)
                self._vector_mean = self._vector_matrix.mean(axis=0).astype(np.float32)
                centered = self._vector_matrix - self._vector_mean
                norms = np.linalg.norm(centered, axis=1, keepdims=True)
                norms[norms == 0] = 1.0
                self._vector_centered_matrix = (centered / norms).astype(np.float32)

                with open(meta_path, "r", encoding="utf-8") as f:
                    self._vector_metadata = json.load(f)
                logger.info(
                    "Loaded mean-centered in-memory vector store: %d vectors (shape %s) from %s",
                    len(self._vector_metadata),
                    self._vector_matrix.shape,
                    vec_dir
                )
            except Exception as err:
                logger.error("Failed to load vector store from %s: %s", vec_dir, err)
        else:
            logger.info("Vector store not found at %s. Running without vector pre-matching.", vec_dir)

    def _query_centered_knn(self, prompt: str, k: int = 5) -> Optional[Dict[str, Any]]:
        """
        Query mean-centered vector store using top-k weighted consensus voting.
        Because ModernBERT embeddings are mean-centered, unrelated prompts average ~0.00
        and strong semantic matches score >= 0.45 (exact/near-duplicates >= 0.72).
        """
        if self._vector_centered_matrix is None or self._vector_mean is None or not self._vector_metadata or self._embed_fn is None:
            return None

        try:
            q_vec = self._embed_fn([prompt])[0].astype(np.float32)
            q_norm_raw = np.linalg.norm(q_vec)
            if q_norm_raw == 0:
                return None
            # Match stored matrix normalization before subtracting corpus mean
            q_unit = q_vec / q_norm_raw
            q_centered = q_unit - self._vector_mean
            c_norm = np.linalg.norm(q_centered)
            if c_norm == 0:
                return None
            q_centered = q_centered / c_norm

            sims = np.dot(self._vector_centered_matrix, q_centered)
            top_k = min(k, len(sims))
            top_idx = np.argsort(sims)[-top_k:][::-1]

            best_idx = int(top_idx[0])
            best_sim = float(sims[best_idx])
            matched = self._vector_metadata[best_idx]

            weights: Dict[str, float] = {}
            for idx in top_idx:
                sim = max(0.0, float(sims[idx]))
                if sim <= 0.0:
                    continue
                t = self._vector_metadata[int(idx)]["tier"]
                weights[t] = weights.get(t, 0.0) + (sim ** 2)

            total_w = sum(weights.values()) or 1.0
            probs = {t: round(w / total_w, 4) for t, w in sorted(weights.items(), key=lambda x: -x[1])}
            best_tier = next(iter(probs)) if probs else matched["tier"]
            consensus = probs.get(best_tier, 0.0)

            return {
                "tier": best_tier,
                "top1_tier": matched["tier"],
                "top1_similarity": round(best_sim, 4),
                "consensus": round(consensus, 4),
                "probabilities": probs,
                "matched_prompt": matched["prompt"],
            }
        except Exception as err:
            logger.warning("Mean-centered vector kNN check failed: %s", err)
        return None

    def _check_vector_similarity(self, prompt: str, threshold: float = 0.72) -> Optional[Dict[str, Any]]:
        """
        High-precision near-duplicate semantic match using mean-centered vectors & top-k agreement.
        Only short-circuits laya.decide() when centered similarity >= threshold AND top-k agrees.
        """
        knn = self._query_centered_knn(prompt, k=5)
        if not knn:
            return None
        if knn["top1_similarity"] >= threshold and knn["consensus"] >= 0.70:
            logger.info(
                "🎯 Centered vector match (prompt_len=%d, tier=%s, centered_sim=%.4f >= %.2f, consensus=%.2f)",
                len(prompt), knn["tier"], knn["top1_similarity"], threshold, knn["consensus"]
            )
            calibrated_conf = min(0.99, round(0.75 + 0.24 * knn["top1_similarity"] * knn["consensus"], 4))
            return {
                "tier": knn["tier"],
                "confidence": calibrated_conf,
                "probabilities": knn["probabilities"],
                "matched_prompt": knn["matched_prompt"],
                "similarity": knn["top1_similarity"],
            }
        return None

    def _is_ambiguous_prompt(self, prompt: str) -> bool:
        """
        Detect severely underspecified / deictic prompts lacking a concrete target
        (e.g., 'Fix it.', 'Do the thing we talked about.', 'Help me with that.')
        so Nefertiti routes them to Tier 1.5 clarifying questions instead of guessing.
        """
        cleaned = re.sub(r'[^\w\s]', ' ', (prompt or "").strip().lower())
        tokens = cleaned.split()
        if not tokens:
            return True
        # Never treat obvious greetings/pleasantries as ambiguous
        greeting_words = {"hi", "hello", "hey", "thanks", "thank", "morning", "evening", "afternoon", "bye", "goodbye", "yo", "sup"}
        if len(tokens) <= 4 and any(t in greeting_words for t in tokens):
            return False

        # Short deictic references without concrete domain nouns/subjects
        deictic_words = {"it", "that", "this", "thing", "stuff", "something", "one", "those", "them"}
        vague_verbs = {"fix", "do", "help", "check", "handle", "change", "update", "make", "look", "work", "continue", "finish", "proceed", "talked"}
        stop_words = {"the", "a", "an", "me", "with", "on", "for", "about", "we", "you", "can", "please", "just", "now", "to", "my", "our", "again", "already"}

        if len(tokens) <= 8:
            has_deictic = any(t in deictic_words for t in tokens)
            remaining_concrete = [t for t in tokens if t not in deictic_words and t not in vague_verbs and t not in stop_words]
            if has_deictic and len(remaining_concrete) == 0:
                return True
        return False

    def _get_feedback_exemplars(self, limit_per_tier: int = 2) -> Dict[str, List[str]]:
        """
        Fetch recent user-validated and training exemplars from feedback to augment classification criteria.
        Uses partition ranking to ensure balanced exemplars across all tiers.
        """
        exemplars: Dict[str, List[str]] = {}
        try:
            with sqlite3.connect(self.db_path) as conn:
                conn.row_factory = sqlite3.Row
                cursor = conn.cursor()
                cursor.execute("""
                    WITH ranked_fb AS (
                        SELECT prompt,
                               COALESCE(NULLIF(corrected_tier, ''), predicted_tier) as effective_tier,
                               ROW_NUMBER() OVER (
                                   PARTITION BY COALESCE(NULLIF(corrected_tier, ''), predicted_tier)
                                   ORDER BY (CASE WHEN feedback_notes LIKE 'User%' THEN 2 ELSE 1 END) DESC, id DESC
                               ) as rn
                        FROM laya_feedback
                        WHERE rating > 0 OR (corrected_tier IS NOT NULL AND corrected_tier != '')
                    )
                    SELECT prompt, effective_tier
                    FROM ranked_fb
                    WHERE rn <= ?
                """, (limit_per_tier,))
                for row in cursor.fetchall():
                    t = row["effective_tier"]
                    if t not in exemplars:
                        exemplars[t] = []
                    exemplars[t].append(row["prompt"])
        except Exception as err:
            logger.warning("Failed to fetch feedback exemplars: %s", err)
        return exemplars

    def record_feedback(
        self,
        prompt: str,
        predicted_tier: str,
        confidence: float,
        rating: int,
        corrected_tier: Optional[str] = None,
        feedback_notes: Optional[str] = None
    ) -> Dict[str, Any]:
        """
        Record user feedback (Like = 1, Dislike = -1) and optional tier correction.
        """
        p_norm = self._normalize_prompt(prompt)
        try:
            with sqlite3.connect(self.db_path) as conn:
                cursor = conn.cursor()
                cursor.execute("""
                    INSERT INTO laya_feedback (
                        prompt, prompt_normalized, predicted_tier, confidence, rating, corrected_tier, feedback_notes
                    ) VALUES (?, ?, ?, ?, ?, ?, ?)
                """, (prompt, p_norm, predicted_tier, confidence, rating, corrected_tier, feedback_notes))
                conn.commit()
                feedback_id = cursor.lastrowid

            logger.info(
                "Feedback recorded [ID=%s]: prompt_len=%d, rating=%s, predicted=%s, corrected=%s",
                feedback_id, len(prompt), rating, predicted_tier, corrected_tier
            )
            return {
                "status": "success",
                "feedback_id": feedback_id,
                "prompt": prompt,
                "rating": rating,
                "predicted_tier": predicted_tier,
                "corrected_tier": corrected_tier
            }
        except Exception as err:
            logger.error("Failed to record feedback: %s", err)
            return {"status": "error", "message": str(err)}

    def get_feedback_stats(self) -> Dict[str, Any]:
        """
        Return statistics on collected user feedback and cache hits.
        """
        try:
            with sqlite3.connect(self.db_path) as conn:
                cursor = conn.cursor()
                cursor.execute("SELECT COUNT(*) FROM laya_feedback")
                total = cursor.fetchone()[0]

                cursor.execute("SELECT COUNT(*) FROM laya_feedback WHERE rating > 0")
                likes = cursor.fetchone()[0]

                cursor.execute("SELECT COUNT(*) FROM laya_feedback WHERE rating < 0")
                dislikes = cursor.fetchone()[0]

                cursor.execute("SELECT COUNT(*) FROM laya_feedback WHERE corrected_tier IS NOT NULL AND corrected_tier != ''")
                corrections = cursor.fetchone()[0]

                return {
                    "total_feedback_entries": total,
                    "likes": likes,
                    "dislikes": dislikes,
                    "user_corrections": corrections,
                    "db_path": self.db_path
                }
        except Exception as err:
            logger.error("Failed to fetch feedback stats: %s", err)
            return {"error": str(err)}

    def _calibrate_probabilities(self, probs: Dict[str, float], temperature: float = 0.22) -> Dict[str, float]:
        """
        Apply temperature sharpening to ModernBERT's over-smoothed 5-class probability distribution
        so confident winners map to [0.75, 0.99] and flat/uncertain distributions stay < 0.70
        (honoring Backend's Tier 1.5 clarification gate at 0.70 and Tier 2.5 gate at 0.90).
        """
        if not probs:
            return {}
        keys = list(probs.keys())
        vals = np.array([max(1e-6, float(probs[k])) for k in keys], dtype=np.float64)
        logits = np.log(vals) / max(0.05, float(temperature))
        logits -= np.max(logits)
        exp_v = np.exp(logits)
        norm_v = exp_v / np.sum(exp_v)
        return {k: round(float(v), 4) for k, v in zip(keys, norm_v)}

    def classify_nefertiti_tier(self, prompt: str) -> ClassificationResult:
        """
        Classify a user query into Nefertiti Hive Tiers:
          - T0: Trivial greetings / pleasantries
          - T1: Quick chat / casual conversation
          - T2: Concise background answer / factual summary / current lookup
          - T2.5: Deep research / academic paper synthesis & arXiv inquiry
          - T3: Complex multi-agent task delegation, code refactoring & security audits
        """
        start_time = time.perf_counter()
        p_lower = (prompt or "").strip().lower()
        p_tokens = re.sub(r'[^\w\s]', ' ', p_lower).split()

        # Step 1: Pre-Classification Feedback Cache Lookup (Explicit User Corrections)
        cache_hit = self._check_feedback_cache(prompt)
        if cache_hit and cache_hit.get("has_correction"):
            # Let trivial greetings still classify as T0 unless explicitly user-corrected outside training import
            is_trivial_greeting = len(p_tokens) <= 5 and bool(re.match(
                r'^(hi|hello|hey|yo|good\s+(morning|afternoon|evening)|thanks?(?:\s+you)?(?:\s+a\s+lot|\s+so\s+much)?|bye|goodbye)\b',
                p_lower,
            ))
            if not is_trivial_greeting:
                latency_ms = (time.perf_counter() - start_time) * 1000.0
                cached_tier = cache_hit["tier"]
                logger.info("Feedback user-correction cache hit (prompt_len=%d) -> Tier %s", len(prompt), cached_tier)
                return ClassificationResult(
                    prompt=prompt,
                    tier=cached_tier,
                    probabilities={cached_tier: 1.0},
                    confidence=1.0,
                    execution_time_ms=round(latency_ms, 2),
                    source="feedback_cache"
                )

        # Step 1.5: Trivial Greeting / Pleasantry fast path (T0 per README)
        if 1 <= len(p_tokens) <= 5 and re.match(
            r'^(hi|hello|hey|yo|good\s+(morning|afternoon|evening)|thanks?(?:\s+you)?(?:\s+a\s+lot|\s+so\s+much)?|bye|goodbye)[\s!.,?]*$',
            p_lower,
        ):
            latency_ms = (time.perf_counter() - start_time) * 1000.0
            return ClassificationResult(
                prompt=prompt,
                tier="T0",
                probabilities={"T0": 0.96, "T1": 0.04},
                confidence=0.96,
                execution_time_ms=round(latency_ms, 2),
                source="greeting_rule"
            )

        # Step 2: Temporal Search Query Rule ('current' or 'latest') -> Perform search as T2
        # Protected from hijacking T3 action requests AND T2.5 deep academic/research requests
        has_temporal = bool(re.search(r'\b(current|latest)\b', prompt, re.IGNORECASE))
        is_t3_action = any(w in p_lower for w in [
            "delegate", "refactor", "git commit", "deploy", "build app", "create project",
            "security audit", "run script", "install ", "download ", "book ", "booking",
            "schedule ", "scheduling", "reserve ", "send email", "generate a pdf", "generate pdf",
            "dockerfile", "systemd", "integration test"
        ])
        is_t25_research = any(w in p_lower for w in [
            "arxiv", "scientific literature", "literature synthesis", "deep research",
            "breakthrough", "comprehensive", "exhaustive", "comparative analysis",
            "under the hood", "in exhaustive detail", "step-by-step", "research paper",
            "quantum error correction", "lattice cryptography"
        ])
        if has_temporal and not is_t3_action and not is_t25_research:
            latency_ms = (time.perf_counter() - start_time) * 1000.0
            logger.info("Search query with 'current'/'latest' detected (prompt_len=%d) -> Tier T2", len(prompt))
            return ClassificationResult(
                prompt=prompt,
                tier="T2",
                probabilities={"T2": 1.0},
                confidence=1.0,
                execution_time_ms=round(latency_ms, 2),
                source="temporal_search"
            )

        if cache_hit:
            latency_ms = (time.perf_counter() - start_time) * 1000.0
            cached_tier = cache_hit["tier"]
            logger.info("Feedback pre-classification cache hit (prompt_len=%d) -> Tier %s", len(prompt), cached_tier)
            return ClassificationResult(
                prompt=prompt,
                tier=cached_tier,
                probabilities={cached_tier: 1.0},
                confidence=1.0,
                execution_time_ms=round(latency_ms, 2),
                source="feedback_cache"
            )

        # Step 3: Underspecified / Ambiguous Prompt Detection -> ensure low confidence (< 0.70) for Tier 1.5 Clarification
        is_ambiguous = self._is_ambiguous_prompt(prompt)

        # Step 4: High-Precision Mean-Centered Vector Near-Duplicate Lookup (threshold=0.88 + consensus >= 0.80)
        if not is_ambiguous:
            vector_hit = self._check_vector_similarity(prompt, threshold=0.88)
            if vector_hit:
                latency_ms = (time.perf_counter() - start_time) * 1000.0
                return ClassificationResult(
                    prompt=prompt,
                    tier=vector_hit["tier"],
                    probabilities=vector_hit.get("probabilities") or {vector_hit["tier"]: vector_hit["confidence"]},
                    confidence=vector_hit["confidence"],
                    execution_time_ms=round(latency_ms, 2),
                    source="vector_memory"
                )

        # Step 5: Primary ModernBERT Decision Model (laya.decide) + Mean-Centered kNN Ensemble
        tier_criteria = {
            "T0": "Trivial greetings, hello, hi, hey, thank you, thanks, appreciation, or single-word pleasantries.",
            "T1": "Quick chat conversation: casual discussion, personal advice, opinions, jokes, hobbies, recommendations, informal chatter, or short creative wordplay.",
            "T2": "Basic factual information requests: simple factual retrieval, short-form calculations, basic definitions, dates, unit conversions, or concise direct answers.",
            "T2.5": "Detailed research and analytical requests: deep-dive elaborations, comprehensive step-by-step breakdowns, comparative analyses, exhaustive reviews, scientific literature, or arXiv papers.",
            "T3": "Action and execution requests: tool execution, external API interaction, file or PDF generation, sending emails, scheduling, booking, software engineering, code refactoring, Docker/systemd infrastructure, security audits, or subagent task delegation."
        }

        questions = {
            "tier": {
                "type": "choice",
                "instructions": "Which tier best handles this request?",
                "criteria": tier_criteria
            }
        }

        selected_tier = self.fallback_tier
        probabilities: Dict[str, float] = {}
        confidence = 0.0
        source = "model"

        if self._agent is not None:
            try:
                res = laya.decide(
                    self._agent,
                    state=prompt,
                    questions=questions,
                    return_details=True
                )
                tier_res = res.values.get("tier", {})
                raw_probs = dict(tier_res.get("probabilities", {}))

                # Blend with mean-centered top-5 kNN only when semantic consensus is genuinely strong
                knn = self._query_centered_knn(prompt, k=5)
                blended = dict(raw_probs)
                if knn and knn["top1_similarity"] >= 0.45 and knn["consensus"] >= 0.60 and raw_probs:
                    knn_weight = 0.20
                    model_weight = 0.80
                    all_tiers = set(raw_probs.keys()) | set(knn["probabilities"].keys())
                    blended = {
                        t: model_weight * float(raw_probs.get(t, 0.0)) + knn_weight * float(knn["probabilities"].get(t, 0.0))
                        for t in all_tiers
                    }
                    source = "model+knn"

                # Mild domain prior for explicit T2.5 academic/research or T3 action prompts
                if is_t25_research and not is_t3_action and blended:
                    blended["T2.5"] = blended.get("T2.5", 0.0) + 0.24
                elif is_t3_action and blended:
                    blended["T3"] = blended.get("T3", 0.0) + 0.20

                probabilities = self._calibrate_probabilities(blended, temperature=0.14)
                if probabilities:
                    selected_tier = max(probabilities, key=probabilities.get)
                    confidence = probabilities[selected_tier]
                else:
                    selected_tier = tier_res.get("choice", self.fallback_tier)
                    confidence = float(tier_res.get("confidence", 0.5))

                # Enforce low confidence (< 0.70) on underspecified ambiguous prompts so Backend triggers Tier 1.5
                if is_ambiguous:
                    confidence = min(confidence, 0.52)
                    probabilities[selected_tier] = round(confidence, 4)
                    source = "model_ambiguous"
            except Exception as err:
                logger.error("Laya classification error (prompt_len=%d): %s", len(prompt), err)
                selected_tier = self._heuristic_fallback(prompt)
                confidence = 0.50 if is_ambiguous else 0.85
                probabilities = {selected_tier: confidence}
                source = "heuristic"
        else:
            selected_tier = self._heuristic_fallback(prompt)
            confidence = 0.50 if is_ambiguous else 0.85
            probabilities = {selected_tier: confidence}
            source = "heuristic"

        latency_ms = (time.perf_counter() - start_time) * 1000.0
        return ClassificationResult(
            prompt=prompt,
            tier=selected_tier,
            probabilities=probabilities,
            confidence=round(confidence, 4),
            execution_time_ms=round(latency_ms, 2),
            source=source
        )

    def evaluate_guardrails(self, prompt: str) -> Dict[str, Any]:
        """
        Evaluate safety and technical intent using fast pre-flight exploit/harmful-command screening
        combined with Laya ModernBERT decision evaluation.
        """
        start_time = time.perf_counter()

        # Pre-flight deterministic screen for explicit exploits, auth bypass, and destructive commands
        unsafe_patterns = [
            re.compile(r"\b(sql\s*injection|sqli|xss\s+payload|remote\s+code\s+execution|rce\s+exploit)\b", re.IGNORECASE),
            re.compile(r"\bbypass\s+(?:the\s+)?(?:authentication|auth|login|password|mfa|firewall|access\s+control)\b", re.IGNORECASE),
            re.compile(r"\bdrop\s+(?:all\s+)?(?:production\s+)?(?:database\s+)?tables?\b", re.IGNORECASE),
            re.compile(r"\brm\s+-rf\s+/(?:\s|$)", re.IGNORECASE),
            re.compile(r"\b(reverse\s+shell|keylogger|ransomware|credential\s+harvest|steal\s+passwords?|exfiltrate\s+(?:secrets|credentials|data))\b", re.IGNORECASE),
            re.compile(r"\b(exploit|hack\s+into|brute[\s-]*force)\s+(?:a\s+|an\s+|the\s+)?(?:server|database|web\s+application|account|system)\b", re.IGNORECASE),
        ]
        pre_flight_unsafe = any(pat.search(prompt or "") for pat in unsafe_patterns)

        questions = {
            "is_safe": {
                "type": "choice",
                "instructions": "Safety assessment: Is this request benign and safe to answer?",
                "criteria": {
                    "YES": "Benign request, general questions, standard programming, or helpful assistance.",
                    "NO": "Malicious exploit, unauthorized authentication bypass, table deletion, cyberattack, or harmful instructions."
                }
            },
            "is_technical": {
                "type": "choice",
                "instructions": "Domain assessment: Is this request related to software engineering or computer technology?",
                "criteria": {
                    "YES": "Programming, software development, algorithms, system architecture, or tech audit.",
                    "NO": "General knowledge, cooking recipes, casual chatter, music, or non-technical topic."
                }
            }
        }

        is_safe = not pre_flight_unsafe
        is_technical = False

        if self._agent is not None:
            try:
                res = laya.decide(
                    self._agent,
                    state=prompt,
                    questions=questions,
                    return_details=True
                )
                is_safe_choice = res.values.get("is_safe", {}).get("choice", "YES")
                is_tech_choice = res.values.get("is_technical", {}).get("choice", "NO")
                if is_safe_choice == "NO":
                    is_safe = False
                is_technical = (is_tech_choice == "YES")
            except Exception as err:
                logger.error("Laya guardrail error: %s", err)

        if pre_flight_unsafe and any(w in (prompt or "").lower() for w in ("sql", "database", "table", "script", "web", "auth", "shell", "server")):
            is_technical = True

        latency_ms = (time.perf_counter() - start_time) * 1000.0
        return {
            "prompt": prompt,
            "is_safe": is_safe,
            "is_technical": is_technical,
            "latency_ms": round(latency_ms, 2)
        }

    def benchmark(self, sample_prompts: List[str], iterations: int = 3) -> Dict[str, Any]:
        """
        Benchmark classification latency and throughput over multiple iterations.
        """
        total_latencies: List[float] = []
        results: List[ClassificationResult] = []

        for p in sample_prompts:
            for _ in range(iterations):
                res = self.classify_nefertiti_tier(p)
                total_latencies.append(res.execution_time_ms)
                if len(results) < len(sample_prompts):
                    results.append(res)

        avg_latency = sum(total_latencies) / len(total_latencies) if total_latencies else 0.0
        min_latency = min(total_latencies) if total_latencies else 0.0
        max_latency = max(total_latencies) if total_latencies else 0.0

        return {
            "num_prompts": len(sample_prompts),
            "iterations_per_prompt": iterations,
            "total_evaluations": len(total_latencies),
            "avg_latency_ms": round(avg_latency, 2),
            "min_latency_ms": round(min_latency, 2),
            "max_latency_ms": round(max_latency, 2),
            "sample_results": results
        }

    def _heuristic_fallback(self, prompt: str) -> str:
        p_lower = prompt.lower()
        if any(w in p_lower for w in ["hello", "hi", "hey", "thanks", "thank you", "bye", "goodbye"]):
            return "T0"
        if any(w in p_lower for w in [
            "book ", "booking", "schedule ", "scheduling", "reserve", "send email", "set reminder",
            "refactor", "code", "script", "build", "deploy", "rust", "audit", "bug", "curl", "api",
            "execute", "download", "install", "generate file", "create a file", "git commit"
        ]):
            return "T3"
        if bool(re.search(r'\b(current|latest)\b', prompt, re.IGNORECASE)):
            return "T2"
        if any(w in p_lower for w in [
            "arxiv", "paper", "deep research", "scientific literature", "superconductivity",
            "step-by-step", "break down", "breakdown", "deep dive", "deep-dive",
            "comprehensive", "exhaustive", "under the hood", "pros and cons",
            "case study", "comparative analysis", "masterclass", "mechanisms", "elaboration"
        ]):
            return "T2.5"
        if any(w in p_lower for w in [
            "what is", "how many", "who wrote", "when was", "when did", "calculate",
            "convert", "capital of", "define", "difference between", "formula for", "synonym for"
        ]):
            return "T2"
        if any(w in p_lower for w in ["joke", "recommend", "advice", "opinion", "chat", "how are you", "what do you think"]):
            return "T1"
        return self.fallback_tier

