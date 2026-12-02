# Nefertiti Agents

This directory contains Nefertiti's Go-based multi-agent mesh and self-healing oversight system. All production agent-to-agent communication is mutually authenticated and encrypted using TLS certificates.

## Agent Roster & Modules

- **`coordinator/` (Queen Coordinator — Nefertiti)**: Parent orchestrator that delegates tasks across specialized subagents, supervises system integrity and security, maintains shadow task state, and manages the Hive Pause gate during recovery.
- **`authenticator/`**: Identity and token verification service for the agent mesh.
- **`redundancy/`**: Shared Queen oversight, security watchdog, and Hive Integrity audit logic.
- **`subagents/`**: Specialized autonomous agents:
  - **`research/` (Mustafa)**: Technical and academic research.
  - **`infrastructure/` (Andor)**: Infrastructure, VM, and container operations.
  - **`security/` (Jacque)**: Security monitoring, auditing, and watchdog checks.
  - **`coder-crew/` (Coder Crew)**: Multi-file code generation, tool execution, packaging, and automated agent recovery.
  - **`hivemonitor/` (Hive Integrity Monitor)**: Continuous real-time task auditing, stall detection, and immediate Hive Pause escalation.

## Building Agents

From the repository root:
```bash
make agents
```
Compiled binaries are staged in `deployments/bin/`.

## Optional: Docker Deployment

1. Copy `.env.example` to `.env` and configure your required secrets and keys.
2. Build and start the containerized mesh from the repository root:
   ```bash
   docker compose build
   docker compose up -d
   ```
