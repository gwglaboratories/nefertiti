# Vaultwarden Engine & Credential Vault Integration

Provides isolated, per-user secret storage and secure credential access for Nefertiti's multi-agent workflows.

## What It Does
- **Per-User Secret Isolation**: Stores API keys, tokens, and project credentials with strict ownership scoping so each user's secrets remain private.
- **On-Demand Agent Access (MCP)**: Lets authorized Tier 3 tasks check pre-approved project credentials and securely store new credentials provided conversationally by the user.
- **Persistent Vault Storage**: Runs a local Vaultwarden instance backed by persistent local storage (`./vw-data`).

## Components
- `run.sh` — Launches or restarts the Vaultwarden container.
- `install_docker.sh` — Helper script for installing Docker on Ubuntu.
- `mcp_server.py` — MCP server bridging agent tasks with project credentials.
- `requirements.txt` — Python dependencies for the MCP server.

## Usage

### Launch / Restart Vault Container
```bash
sudo bash vaultwarden-engine/run.sh
```

### Run Credential MCP Server
```bash
pip install -r vaultwarden-engine/requirements.txt
python3 vaultwarden-engine/mcp_server.py
```
