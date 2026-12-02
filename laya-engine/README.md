# Laya Tier Classifier (`laya-engine`)

Nefertiti's fast, local request router and tier classifier. Powered by a lightweight local ModernBERT decision model (`convaiinnovations/laya`), it evaluates every incoming user prompt in milliseconds at zero LLM API cost so each request goes to the right pipeline.

---

## What It Does

1. **Classifies Requests by Complexity (`T0`–`T3`)**:
   - **T0**: Simple greetings and pleasantries.
   - **T1**: Casual conversation and general knowledge.
   - **T2**: Concise factual answers and quick background summaries.
   - **T2.5**: Deep research, academic paper synthesis, and reference lookup.
   - **T3**: Complex multi-agent goals (software engineering, infrastructure, security audits, multi-step projects).
2. **Confidence-Guided Routing**: Outputs confidence scores so Nefertiti knows when to ask clarifying questions instead of guessing, or when to step down overly aggressive classifications.
3. **Pre-Flight Safety & Intent Screening**: Flags unsafe prompts and identifies technical intent in a single forward pass.
4. **Feedback Collection**: Records user routing corrections to support ongoing evaluation and accuracy improvements.

---

## Setup & Running (`uv`)

```bash
cd laya-engine
uv sync

# Run the classifier service
uv run python service.py
```
