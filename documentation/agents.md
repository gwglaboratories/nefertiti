# Nefertiti Agents

## Interfaces (GUI)
- **Cleo**: External Frontend for customers.
- **Unknown**: Internal Frontend for testing.

## Subagents (A2A)

The Nefertiti ecosystem uses a multi-agent architecture based on the A2A protocol.

### Current Implementation Status
The active and robust implementation uses **Go** (`agents/subagents/`). These agents are production-ready with the following features:
- **A2A v2.0 Compliance**: Uses the official `a2a-go` library.
- **mTLS Security**: Requires client certificate verification for all communication.
- **mDNS Discovery**: Zero-configuration service discovery.
- **Streaming**: Supports real-time AI results via SSE.
- **Orchestration**: Centrally coordinated via the **Coordinator** service.

### Legacy/Research Implementation (Todo)
The `agents/todo/` folder contains Python-based prototypes (`mustafa.py`, `jacque.py`, `nefertiti.py`).
- **Status**: Deprecated/Reference only.
- **Limitations**: No TLS, uses `subprocess` for `curl` and `ollama`, and relies on hardcoded IP addresses.
- **Unique Feature**: Includes ad-hoc regex-based messaging relay (e.g., "tell X to Y"), which is now handled by the **Coordinator** in the Go implementation.

## Agent Roster
| Agent | Role | Implementation |
| :--- | :--- | :--- |
| **Mustafa** | Head of R&D (Research/Innovation) | Go (`research`) |
| **Jacques** | Head of Security (Threat Detection/Audit) | Go (`security`) |
| **Nefertiti** | Queen Coordinator (Apex Orchestration & Root of Trust) | Go (`coordinator`) |
| **Coder Crew**| Development & ZIP Post-processing | Go (`coder-crew`) |
| **Hive Monitor**| Hive Integrity & Process Audit | Go (`hivemonitor`) |

## Redundancy & Self-Healing Supervision Mesh (`core.png` Conformant)
The system implements the oversight, pause, and remediation flows defined in `documentation/core.png` (`agents/redundancy/` + wired live daemons):
1. **Hive Integrity Monitor (`hivemonitor`, `:8187`)**: Runs a continuous real-time system audit loop over registered agent/Routa tasks (`/processes/register`, `/processes/heartbeat`, `/processes/complete`, `/processes/error`, `/audit`). On error or stall, immediately triggers Hive Pause and notifies Queen (`/redundancy/incident`).
2. **Queen Oversight (`Nefertiti / coordinator`, `:8181`)**: Directly supervises **Hive Integrity Monitor (`:8187`)**, **Security Agent (`:8185` — both health & missed vulnerabilities)**, and **Development Agent (`Coder Crew`, `:8186`)**:
   - *Problem with Hive Integrity Agent?* → Queen takes over management & Hive Integrity Loop → **Pause Hive Activity Immediately** → Identify Failed Agent → Delegate Fix → Re-Audit → Resume.
   - *Missed Vulnerability OR Vulnerability in Security Agent?* → Queen takes over System Security & starts Hive Integrity Loop → **Pause Hive Activity Immediately** → Identify Failed Agent → Delegate Fix → Re-Audit → Resume.
   - *Dual Failure (Hive + Security)* → Queen Emergency Apex Takeover running both loops → **Pause Hive Activity Immediately** → Heal both → Re-Audit → Resume.
3. **Identify Failed Agent & Remediation Branch**:
   - *Standard Agent Error* (Research, Infrastructure, Security, Hive Monitor, etc.) → **Delegate Fix to Development Agent** (`Coder Crew` `/dev/fix`) → Dev Process executes & loops back into Hive Integrity Monitor (`/audit`).
   - *Development Agent Error* (`Coder Crew`) → **Delegate Fix to Queen** → **Queen Intervenes & Resolves Dev Error** (`/recover`) → Dev Process verification → Hive Integrity Monitor (`/audit`) → Resume.
4. **Global Pause Gate**: Both `Coordinator` (A2A `Execute`) and `Routa T3 Gateway` (`:3211`) check `/redundancy/status` (`hive_paused`) and refuse new task execution while Hive Activity is paused.


