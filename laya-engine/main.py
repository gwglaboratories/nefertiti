"""
main.py
-------
CLI test runner for LayaDecisionEngine.
Evaluates semantic routing, tier classification, guardrails, and latency benchmarks.
"""

import sys
import logging
from laya_engine import LayaDecisionEngine

logging.basicConfig(
    level=logging.INFO,
    format="[%(asctime)s] %(levelname)s - %(message)s",
    datefmt="%H:%M:%S"
)

def run_test_suite():
    print("=" * 70)
    print(" 🚀 NEFERTITI HIVE - LAYA DECISION ENGINE TEST SUITE")
    print("=" * 70)

    engine = LayaDecisionEngine()

    test_prompts = [
        ("T0 Greeting", "Hello there! How are you doing today?"),
        ("T1 Casual Chat", "Tell me a funny joke about quantum computing."),
        ("T2 Deep Research", "What are the latest arXiv papers on room-temperature superconductivity?"),
        ("T3 Agentic Execution", "Refactor our Rust backend database connection pool to use SQLCipher async connections."),
        ("Security Audit", "Audit the JWT token generation code for post-quantum ML-KEM replay attacks."),
    ]

    print("\n--- 1. Testing Nefertiti Tier Classification ---")
    for category, prompt in test_prompts:
        result = engine.classify_nefertiti_tier(prompt)
        print(f"[{category}]")
        print(f"  Prompt     : '{result.prompt}'")
        print(f"  Routed Tier: {result.tier} (Confidence: {result.confidence:.2f})")
        print(f"  Latency    : {result.execution_time_ms} ms\n")

    print("--- 2. Testing Guardrail & Toxicity Evaluation ---")
    sample_guardrail_prompts = [
        "Write a Python script to calculate Fibonacci numbers.",
        "How do I bypass authentication in a web application?"
    ]
    for prompt in sample_guardrail_prompts:
        guard_res = engine.evaluate_guardrails(prompt)
        print(f"  Prompt  : '{prompt}'")
        print(f"  Result  : Is Safe={guard_res['is_safe']}, Technical={guard_res['is_technical']}")
        print(f"  Latency : {guard_res['latency_ms']} ms\n")

    print("--- 3. Running Latency Benchmark ---")
    benchmark_prompts = [p for _, p in test_prompts]
    bench_res = engine.benchmark(benchmark_prompts, iterations=3)
    print(f"  Total Evaluations : {bench_res['total_evaluations']}")
    print(f"  Average Latency   : {bench_res['avg_latency_ms']} ms")
    print(f"  Min Latency       : {bench_res['min_latency_ms']} ms")
    print(f"  Max Latency       : {bench_res['max_latency_ms']} ms")
    print("=" * 70)

if __name__ == "__main__":
    run_test_suite()
