# Nefertiti Hive: Unified Architecture Guide

This guide explains how to deploy, run, and interact with the modern Nefertiti Hive, which leverages a **Rust Backend (ZeroClaw)** and a **React Frontend (Cleo Dashboard)**.

## 1. Architecture Overview

The system has transitioned from standalone Go agents to a unified "Agent Hive":

- **ZeroClaw Backend (Rust)**: The central orchestrator handling Auth, Chat Tiers, RAG, and A2A proxying.
- **Cleo Frontend (React)**: A premium dashboard for real-time interaction, voice, and billing.
- **Sub-Agents (Go/Rust)**: Specialized agents (Mustafa, Jacque, Andor) reachable via the A2A protocol.
- **Local Voice Engines**: High-performance STT and TTS services running locally.

## 2. Prerequisites

Ensure you have the following installed and running:

- **Ollama**: Local LLM inference (Gemma 3 or similar models).
- **Node.js**: For the React frontend.
- **Rust**: For the backend and research services.
- **SQLite**: Local persistence for conversations and billing.

## 3. Local Development Flow

### Step 1: Start System Services

The Hive depends on several core services. Ensure these are reachable:

- **Ollama**: `ollama serve` (typically port 11434).
- **STT (Parakeet)**: Port 8006.
- **TTS (Kitten)**: Port 3002.

### Step 2: Start the Backend (ZeroClaw)

The backend acts as the gateway for all frontend requests and A2A delegation.

```powershell
cd backend
cargo run
```

_Listens on http://localhost:3333_

### Step 3: Start the Frontend (Cleo)

The dashboard provides the primary user interface.

```powershell
cd frontend
npm install
npm run dev
```

_Accessible at http://localhost:5173_

### Step 4: Start the Agent Hive (Sub-Agents)

The Agent Hive provides advanced reasoning and delegated tasks (Tier 3). These services must be running for multi-agent coordination.

Ports are parsed from `agents/config.yaml` as the single source of truth. Ensure all agents are running on the addresses defined in this file.

### 2. Build agents (Go)

To build all Go-based Hive agents (including the command client), use:

```bash
make agents
```

This builds into `deployments/bin/`:

- `coordinator.exe`
- `authenticator.exe`
- `security.exe`
- `infrastructure.exe`
- `research.exe` (Go research agent)
- `coder.exe` (Coder Crew sub-agent)
- `client.exe` (command-line test client)

../deployments/bin/coordinator.exe
../deployments/bin/authenticator.exe
../deployments/bin/security.exe
../deployments/bin/infrastructure.exe
../deployments/bin/research.exe
../deployments/bin/coder.exe

### 3. Build research-api (Rust)

The Rust backup research service is built separately to avoid confusion with the Go agent:

```bash
make build-research-api
```

This produces `deployments/bin/research-api.exe`.

## 4. Interaction Tiers

The Hive uses a **Tiered Execution Model** to balance speed and intelligence:

- **Tier 1 (Instant)**: Fast, direct responses from the primary model.
- **Tier 2 (Research)**: Triggers a local background research task (Mustafa) for factual enrichment.
- **Tier 3 (Delegated)**: Full A2A delegation to the Hive Coordinator for complex, multi-agent tasks.

You can verify the tiering by watching the **Tier Indicators** and **Status Updates** in the Cleo chat interface.

## 5. Security & Identity

- **Unified Auth**: Register and Login via the Dashboard.
- **JWT Security**: All requests are secured with signed JSON Web Tokens.
- **Identity Awareness**: The system injects your profile information directly into LLM prompts for personalized assistance.

## 6. Verification & Logs

- **Backend Logs**: Check the `cargo run` terminal for `PERF` logs and tier classification signals.
- **Frontend Console**: Interaction events and WebSocket stream logs are visible in the browser developer tools.
- **Integration Tests**:
  ```powershell
  cd backend
  cargo run --bin tier_client
  ```

## 7. Remote Access (Tailscale)

If you are running the Hive services (Ollama, Backend, or Go Agents) on a remote machine, it is recommended to use **Tailscale** for secure, peer-to-peer connectivity:

- **Install Tailscale** on both your local machine and the remote service host.
- **Universal IP Sync**: Connect using the Tailscale IP (e.g., `100.117.87.65`) in your `.env` and `config.yaml` files instead of `localhost`.
- This ensures that the Frontend, Backend, and Voice Engines can communicate securely across different networks without complex firewall configuration.

---

**Note**: For production deployments, refer to the `Makefile` in the root directory to build optimized binaries and `.deb` packages for Linux environments.
