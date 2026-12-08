# Tier 3 Routa Engine & Multi-Agent Hive Architecture

## 1. System Overview

The **Tier 3 Execution Pipeline** provides autonomous, multi-agent orchestration for complex background tasks within the Nefertiti ecosystem. It coordinates task breakdown, privacy-gated Kanban tracking, Vaultwarden secret discovery, LLM agent execution (Hermes & Go subagents), real-time safety auditing (NeMo Guardrails), and fault-tolerant component isolation.

---

## 2. Architecture & Process Lifecycle Diagram

```mermaid
graph TD
    %% Custom Styling
    classDef startEnd fill:#1e293b,stroke:#3b82f6,stroke-width:2px,color:#f8fafc;
    classDef routa fill:#1e1b4b,stroke:#6366f1,stroke-width:2px,color:#f8fafc;
    classDef dev fill:#431407,stroke:#f97316,stroke-width:2px,color:#f8fafc;
    classDef kanban fill:#0f172a,stroke:#64748b,stroke-width:2px,color:#f8fafc,stroke-dasharray: 5 5;
    classDef agent fill:#064e3b,stroke:#10b981,stroke-width:2px,color:#f8fafc;
    classDef decision fill:#312e81,stroke:#818cf8,stroke-width:2px,color:#f8fafc;
    classDef security fill:#450a0a,stroke:#ef4444,stroke-width:2px,color:#f8fafc;
    classDef integrity fill:#2e1065,stroke:#a855f7,stroke-width:2px,color:#f8fafc;
    classDef queen fill:#581c87,stroke:#ec4899,stroke-width:2px,color:#f8fafc;

    %% Ingress & Triggers
    Start([Tier 3 Goal Delegated]) --> DelegateRouta[Delegate Goal to Routa Engine]
    SecMonitor[Network Security Monitor] --> SecCheck{Vulnerability Detected?}
    SecCheck -- Yes --> DelegateRouta

    %% Task Breakdown & Planning
    DelegateRouta --> BreakDown[Routa Breaks Down Goal into Planned Steps]
    
    subgraph PrivacyGate [Kanban Task Management Engine]
        BreakDown --> CreateCards[Create Task Cards in Kanban Board]
        CreateCards -. Obfuscated / Masked .-> LiveMode[Live Mode: User Privacy Maintained]
        CreateCards -. Unmasked Visibility .-> DebugMode[Debug Mode: Developer GUI Active]
    end

    %% Credential & Capability Checks
    CreateCards --> CheckCreds{Missing Required Credentials?}
    CheckCreds -- Yes --> AskUser[Request Missing Secrets from User] --> Vault[Store Securely in Vaultwarden] --> CheckCapabilities
    CheckCreds -- No --> CheckCapabilities{Routa Checks Requirements:<br/>Are Required Agents & Tools Ready?}

    %% Dynamic Tooling & Dev Loop
    CheckCapabilities -- No: Missing Tools/Agents --> DelegateDev[Delegate Creation to Dev Agent]
    
    subgraph DevLoop [Dynamic Development Loop]
        DelegateDev --> DevProcess[Dev Agent Builds & Tests Missing Tool]
        DevProcess --> ReturnTools[Register & Return Tool to Routa]
    end
    
    ReturnTools --> CheckCapabilities

    %% Execution Phase
    CheckCapabilities -- Yes: All Ready --> DelegateAgents[Delegate Tasks to Target Agents]
    DelegateAgents --> ExecuteTasks[Execute Tasks with Assigned Tools]

    %% Integrity Monitoring & Safety Evaluation
    ExecuteTasks --> MonitorFeed[Hive Integrity / Guardrails Audit]
    MonitorFeed --> CheckError{Error or Safety Refinement?}

    CheckError -- No --> CompleteGoal[All Subtasks Completed Successfully]
    CheckError -- Yes --> IsolateAgent[Isolate Failed Component / Task]

    %% Fault Isolation & Targeted Recovery
    IsolateAgent --> ErrorSource{Identify Failure Source}
    ErrorSource -- Standard Agent Error --> DelegateDevFix[Dev Agent Generates Fix] --> ExecuteTasks
    ErrorSource -- Dev Agent Error --> DelegateQueen[Delegate Fix to Queen]
    ErrorSource -- Security / Integrity Error --> QueenTakeover[Queen Reconfigures Mesh] --> ExecuteTasks
    
    DelegateQueen --> QueenResolution[Queen Intervenes & Resolves Dev Error] --> DevProcess

    %% Final Output Routing
    CompleteGoal --> SourceCheck{Trigger Source?}
    SourceCheck -- Tier 3 Request --> ReturnUser([Deliver Executive Summary & Deliverables])
    SourceCheck -- Security Trigger --> ReturnSec([Return Report to Network Security Agent])

    %% Class Assignments
    class Start,ReturnUser,ReturnSec startEnd;
    class DelegateRouta,BreakDown,CheckCreds,AskUser,Vault routa;
    class CheckCapabilities,SecCheck,SourceCheck,CheckError,ErrorSource decision;
    class CreateCards,LiveMode,DebugMode kanban;
    class DelegateDev,DevProcess,ReturnTools,DelegateDevFix dev;
    class DelegateAgents,ExecuteTasks,CompleteGoal agent;
    class SecMonitor,ReturnSec security;
    class MonitorFeed,IsolateAgent integrity;
    class DelegateQueen,QueenResolution,QueenTakeover queen;
```

---

## 3. Key Issues Identified & Architectural Corrections

### Issue 1: Deadlock on Global Freeze (`PauseHive`)
* **Problem**: In the previous process model, any error caused `PauseHive` to immediately freeze all Hive activity. However, `DevProcess` is executed by the Development Agent, which is part of the Hive. Freezing the entire Hive rendered the Dev Agent unable to execute repairs, causing a permanent deadlock with no resume mechanism.
* **Fix**: Replaced `PauseHive` with **Component Isolation (`IsolateAgent`)**. Failing tasks and components are isolated to column `blocked`, allowing repair workflows to execute concurrently without freezing the network.

### Issue 2: Premature Completion Race Condition from Dev Process
* **Problem**: Previously, both `DevProcess` and `ExecuteTasks` fed directly into `MonitorFeed`. When a Dev Agent successfully built a missing tool, `CheckError` evaluated to `No`, routing directly to `CompleteGoal` and returning to the user **before the user's actual task was ever executed with the new tool**.
* **Fix**: `DevProcess` transitions strictly to `ReturnTools --> CheckCapabilities`, returning to the execution pipeline rather than terminating the goal.

### Issue 3: Inverted Credential Timing
* **Problem**: The old model forced upfront credential collection before Routa had even determined the steps or inspected capabilities. The system could not know what API keys or credentials were required before planning.
* **Fix**: Credential checking occurs **after** task breakdown and capability scanning. If secrets are needed, they are retrieved from Vaultwarden or requested conversationally, stored in Vaultwarden, and verified before task dispatch.

### Issue 4: Security Remediation Bottleneck
* **Problem**: Delegating vulnerability remediation routed directly into `Vault[Store Credentials Securely in Vault]`, which blocked security tasks that do not involve credential storage.
* **Fix**: Security triggers route directly to Routa's task planner (`DelegateRouta`), treating remediation as an actionable goal while retaining Vault access on demand.

### Issue 5: Unhandled Error Branches in Error Identification
* **Problem**: `ErrorSource` previously only branched to Standard Agent Error or Dev Agent Error, leaving Security Vulnerabilities and Integrity Agent failures unhandled.
* **Fix**: Added explicit handling for Security and Integrity failures where Queen takes over mesh routing (`QueenTakeover`) directly.

---

## 4. Code Implementation Mapping

| Diagram Component | Implementation File & Path | Key Functions & Endpoints |
| :--- | :--- | :--- |
| **Routa T3 Gateway** | `routa-engine/t3_gateway.py` | `POST /api/v1/t3/execute`, `GET /health` |
| **Kanban Engine & Privacy Gate** | `routa-engine/t3_gateway.py`, `routa.db` | `breakdown_and_record_kanban_cards`, `update_kanban_step_status` |
| **Capability Verification** | `routa-engine/t3_gateway.py` | `verify_system_capabilities` |
| **Vaultwarden MCP** | `vaultwarden-engine/mcp_server.py` | `tool_list_preapproved_project_credentials`, `tool_get_credential_secret`, `tool_add_project_credential` |
| **Agentic Framework (Hermes)** | Port `8642` (`nefertiti-hermes-agent.service`) | `/v1/chat/completions` multi-turn tool calling |
| **Safety & Classification** | `guardrails-engine/src/guardrails_engine/` | `POST /api/guardrails/evaluate`, `POST /api/guardrails/classify-tier3` |
| **A2A Coordinator (Queen)** | `agents/coordinator/services/core.go` | Go A2A Coordinator over mTLS, `delegate_to_agent` |
