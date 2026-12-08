#!/usr/bin/env python3
"""
generate_vector_store.py
------------------------
Pre-computes 1024-dimensional normalized vector embeddings for all training examples
using Laya's internal ModernBERT encoder.
Saves vectors.npy and metadata.json for ultra-fast in-memory semantic retrieval.
"""

import os
os.environ["CUDA_VISIBLE_DEVICES"] = ""

import sys
import time
import json
import sqlite3
import numpy as np
import logging

logging.basicConfig(level=logging.INFO, format="%(asctime)s [%(levelname)s] %(message)s")
logger = logging.getLogger("generate_vector_store")

def main():
    script_dir = os.path.dirname(os.path.abspath(__file__))
    output_dir = os.path.join(script_dir, "vector_store")
    os.makedirs(output_dir, exist_ok=True)

    db_path = os.getenv("LAYA_FEEDBACK_DB", os.path.join(script_dir, "laya_feedback.db"))
    logger.info("Reading examples from database: %s", db_path)

    conn = sqlite3.connect(db_path)
    cur = conn.cursor()
    cur.execute("""
        SELECT id, prompt, prompt_normalized, COALESCE(NULLIF(corrected_tier, ''), predicted_tier) as effective_tier
        FROM laya_feedback
        WHERE rating > 0 OR (corrected_tier IS NOT NULL AND corrected_tier != '')
        ORDER BY id ASC
    """)
    rows = cur.fetchall()
    conn.close()

    total_rows = len(rows)
    logger.info("Found %d valid training examples to embed.", total_rows)
    if total_rows == 0:
        logger.error("No examples found to embed!")
        sys.exit(1)

    import laya
    logger.info("Initializing Laya Agent for embedding...")
    agent = laya.Agent("convaiinnovations/laya")
    embed_fn = laya.embed_fn_from_agent(agent)

    batch_size = 64
    all_vectors = []
    metadata = []

    start_time = time.time()
    for i in range(0, total_rows, batch_size):
        batch = rows[i:i + batch_size]
        prompts = [r[1] for r in batch]
        
        t0 = time.time()
        vecs = embed_fn(prompts) # shape: (len(batch), 1024)
        
        # Normalize vectors for fast dot-product cosine similarity
        norms = np.linalg.norm(vecs, axis=1, keepdims=True)
        norms[norms == 0] = 1.0
        normalized_vecs = vecs / norms
        all_vectors.append(normalized_vecs.astype(np.float32))

        for r in batch:
            metadata.append({
                "id": r[0],
                "prompt": r[1],
                "prompt_normalized": r[2],
                "tier": r[3]
            })

        processed = min(i + batch_size, total_rows)
        batch_ms = (time.time() - t0) * 1000
        if processed % 256 == 0 or processed == total_rows:
            logger.info("Progress: %d / %d (%.1f%%) [Batch took %.1fms]", 
                        processed, total_rows, (processed / total_rows) * 100, batch_ms)

    final_matrix = np.vstack(all_vectors) # shape: (total_rows, 1024)
    total_time = time.time() - start_time
    logger.info("Vector generation completed in %.2f seconds! Matrix shape: %s", total_time, final_matrix.shape)

    vectors_path = os.path.join(output_dir, "vectors.npy")
    metadata_path = os.path.join(output_dir, "metadata.json")

    np.save(vectors_path, final_matrix)
    with open(metadata_path, "w", encoding="utf-8") as f:
        json.dump(metadata, f, indent=2)

    logger.info("Saved vectors to: %s (%.2f MB)", vectors_path, os.path.getsize(vectors_path) / (1024 * 1024))
    logger.info("Saved metadata to: %s", metadata_path)

if __name__ == "__main__":
    main()
