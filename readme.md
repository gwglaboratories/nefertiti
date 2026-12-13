# NefertitiAI Hive Ecosystem

**NefertitiAI** is a non-technical, privacy-first, multi-agent AI platform. It combines real-time chat and voice interaction, intelligent request routing, deep research, coordinated multi-agent execution, built-in safety verification, post-quantum data protection, and continuous self-healing oversight into a single unified assistant.

Licensed under AGPLv3, you can download and utilize every part of the system for free. Should you want to speed up processing, you can upgrade to our paid plan (when available) to run high-computational tasks ephemerally on our servers. Look at the graph below to see how the paid plan divides up the work while keeping all your personal data stored locally.

> **Beta Notice:** Please keep in mind we are in beta and there will still be errors. The full system is not complete, and while you can experience practical utilization of our system via the web portal, the more advanced agentic privacy systems are not yet implemented. See [PRIVACY.md](PRIVACY.md) for our Privacy Policy.

---

## 🗺️ How Nefertiti Works / Will Work

```mermaid
flowchart TD
    %% Custom Styling
    classDef startEnd fill:#1e293b,stroke:#3b82f6,stroke-width:2px,color:#f8fafc;
    classDef routa fill:#1e1b4b,stroke:#6366f1,stroke-width:2px,color:#f8fafc;
    classDef dev fill:#431407,stroke:#f97316,stroke-width:2px,color:#f8fafc;
    classDef kanban fill:#0f172a,stroke:#64748b,stroke-width:2px,color:#f8fafc;
    classDef agent fill:#064e3b,stroke:#10b981,stroke-width:2px,color:#f8fafc;
    classDef decision fill:#312e81,stroke:#818cf8,stroke-width:2px,color:#f8fafc;
    classDef security fill:#450a0a,stroke:#ef4444,stroke-width:2px,color:#f8fafc;
    classDef integrity fill:#2e1065,stroke:#a855f7,stroke-width:2px,color:#f8fafc;
    classDef queen fill:#581c87,stroke:#ec4899,stroke-width:2px,color:#f8fafc;

    subgraph FrontendSection ["NefertitiAI Frontend GUI : optional cloud hosting on paid plans"]
        User(["User (Web Chat or Real-Time Voice)"])
        Gateway["Nefertiti Gateway<br/>(Encrypted Session & Context Management)"]

        User <-->|"Real-Time Chat, Voice & Encrypted Sync"| Gateway

        %% Smart Routing
        Gateway --> Router{"Smart Request Router<br/>(Intent & Complexity Assessment)"}

        Router -->|"Unclear Request"| Clarify["Ask Clarifying Question<br/>(Refines Intent Before Acting)"]
        Clarify --> User

        Router -->|"Everyday Question"| Quick["Direct AI Response"]
        Router -->|"Deep Research"| Research["Research Enrichment<br/>(Academic Papers & Reference Sources)"]
        Research --> Quick

        Router -->|"Complex Multi-Step Goal"| Confirm["Hive delegation"]

        %% Verification & Delivery
        Quick --> Safety["Safety, Fact-Check & Intent Guardrails<br/>(Auto-Refines if Needed)"]
        Confirm --> Safety
        Safety --> Gateway
        Gateway -->|"Concise Response in Chat"| User
        Gateway -->|"Detailed Deliverable Report (Complex Tasks)"| Email(["Deliverable files via email"])
    end

    %% Direct link from Hive delegation to Goal Confirmation
    Confirm --> GoalConfirm

    subgraph TopSection ["Hive GUI : on paid plans local processing w/ No logs LLM API"]
        %% Entry Points
        GoalConfirm["Queen Confirms Goal with User<br/>Collects Passwords/Credentials"]

        %% Security Monitoring & Integration Flow
        SecMonitor["Network Security GUI Layer<br/>Monitors System for Vulnerabilities"] --> SecCheck{"Vulnerability Found?"}
        SecCheck -- Yes --> SecDelegate["Delegate Vulnerability Remediation"]
        SecDelegate --> Vault

        GoalConfirm --> Vault["Store Credentials Securely in Vault"]
        Vault --> DelegateRouta["Delegate Goal to Routa"]

        DelegateRouta --> BreakDown["Routa Determines Steps Needed<br/>to Accomplish Goal"]

        subgraph KanbanEngine ["Kanban Task Management Engine"]
            BreakDown --> CreateCards["Create Task Cards in Kanban Board"]
        end
    end

    subgraph BottomSection ["The Hive Mind : on a paid plan this runs via ephemeral compute server side"]
        CreateCards --> CheckCapabilities{"Routa Checks Task Requirements:<br/>Are Required Agents & Tools Available?"}

        %% Standard Delegation Route
        CheckCapabilities -- "Yes: All Agents & Tools Exist" --> DelegateAgents["Delegate Tasks to Target Agents"]

        %% Dynamic Dev Agent Route
        CheckCapabilities -- "No: Missing Agents/Tools" --> DelegateDev

        subgraph DevLoop ["Development Process"]
            DelegateDev["Delegate<br/>Creation to<br/>Development<br/>Agent"]
            DevProcess["Dev Agent<br/>Executes Dev<br/>Process<br/>Builds & Tests<br/>Missing Agents<br/>/ Tools"]
            ReturnTools["Return New<br/>Agents & Tools<br/>to Routa"]

            DelegateDev --> DevProcess
            DevProcess --> ReturnTools
        end

        ReturnTools --> DelegateAgents

        %% Execution & Integrity Monitoring Cycle
        DelegateAgents --> ExecuteTasks["Agents Execute Tasks with Assigned Tools"]

        %% Integrity Monitor Sub-System
        ExecuteTasks --> MonitorFeed["Hive Integrity Monitor<br/>Continuous Real-Time System Audit including queen integrity"]
        DevProcess --> MonitorFeed

        MonitorFeed --> CheckError{"Error or Malfunction Detected?"}
        CheckError -- No --> CompleteGoal["All Tasks Completed Successfully"]
        CheckError -- Yes --> PauseHive["Pause Hive Activity Immediately"]

        PauseHive --> ErrorSource{"Identify Failed Agent"}
        ErrorSource -- Standard Agent Error --> DelegateDevFix["Delegate Fix to Development Agent"]
        ErrorSource -- Development Agent Error --> DelegateQueen["Delegate Fix to Queen"]

        DelegateDevFix --> DevProcess
        DelegateQueen --> QueenResolution["Queen Intervenes & Resolves Dev Error"]
        QueenResolution --> DevProcess

        %% Hive Queen Oversight & Intervention Sub-System
        SecMonitor --> QueenSecCheck{"Queen Oversight:<br/>Missed Vulnerability OR<br/>Vulnerability in Security Agent?"}
        QueenSecCheck -- Yes --> QueenSecTakeover["Queen Takes Over System Security<br/>& Starts Hive Integrity Loop"]
        QueenSecTakeover --> PauseHive

        MonitorFeed --> QueenIntegrityCheck{"Queen Oversight:<br/>Problem with Hive Integrity Agent?"}
        QueenIntegrityCheck -- Yes --> QueenIntegrityTakeover["Queen Takes Over Management<br/>& Executes Hive Integrity Loop"]
        QueenIntegrityTakeover --> PauseHive

        %% Final Output Routing
        CompleteGoal --> SourceCheck{"Trigger Source?"}
        SourceCheck -- User Request --> ReturnUser(["Return Final Result to User"])
        SourceCheck -- Security Trigger --> ReturnSec(["Return Result to Network Security Agent"])
    end

    %% Subgraph Visual Styling (Transparent Background with Clean Borders)
    style FrontendSection fill:none,stroke:#64748b,stroke-width:2px,stroke-dasharray: 5 5;
    style TopSection fill:none,stroke:#64748b,stroke-width:2px,stroke-dasharray: 5 5;
    style BottomSection fill:none,stroke:#64748b,stroke-width:2px,stroke-dasharray: 5 5;

    %% Class Assignments
    class User,Email,ReturnUser,ReturnSec startEnd;
    class Gateway,Clarify,Quick,Research,GoalConfirm,Vault,DelegateRouta,BreakDown routa;
    class Router,CheckCapabilities,SecCheck,SourceCheck,CheckError,ErrorSource,QueenSecCheck,QueenIntegrityCheck decision;
    class CreateCards,LiveMode,DebugMode kanban;
    class DelegateDev,DevProcess,ReturnTools,DelegateDevFix dev;
    class Confirm,DelegateAgents,ExecuteTasks,CompleteGoal agent;
    class Safety,SecMonitor,SecDelegate security;
    class MonitorFeed,PauseHive integrity;
    class DelegateQueen,QueenResolution,QueenSecTakeover,QueenIntegrityTakeover queen;
```

---

## 📋 Implementation Punch List

The following punch list shows which parts of the above graph have been completed and what has yet to be completed.

### Core System

- [x] User Interface (User)
- [x] Nefertiti Gateway (Gateway)
- [x] Bi-Directional Chat, Voice & Encrypted Sync (User <--> Gateway)
- [x] Smart Request Router (Router)
- [x] Unclear Request Clarifying Question Flow (Clarify)
- [x] Direct AI Response Path (Quick)
- [x] Research Enrichment with Academic & Reference Sources (Research)
- [x] Hive Delegation Trigger (Confirm)
- [x] Safety, Fact-Check & Intent Guardrails (Safety)
- [x] Gateway Return Path (Safety --> Gateway)
- [x] Concise Chat Response Delivery (Gateway --> User)
- [ ] Detailed Deliverable Report Email Delivery (Email)
- [x] Tier 3 Entry Routing (Start)
- [x] Goal & Credential Confirmation (GoalConfirm)
- [x] Secure Vault Storage (Vault)
- [ ] Security GUI Layer (SecMonitor)
- [x] Vulnerability Detection Logic (SecCheck)
- [ ] Remediation Delegation (SecDelegate)
- [x] Routa Goal Delegation (DelegateRouta)
- [x] Step Decomposition (BreakDown)
- [x] Kanban Card Creation (CreateCards)
- [x] Live GUI Monitoring (GuiVisible)
- [x] Capability & Tool Checker (CheckCapabilities)
- [x] Standard Agent Delegation (DelegateAgents)
- [x] Creation Delegation (DelegateDev)
- [ ] Agent/Tool Build & Test Pipeline (DevProcess)
- [x] New Agent/Tool Handoff (ReturnTools)
- [x] Task Execution Runtime (ExecuteTasks)
- [x] Integrity Audit Monitor (MonitorFeed)
- [x] Error Detection Gate (CheckError)
- [x] Completion Path (CompleteGoal)
- [ ] Emergency Hive Pause (PauseHive)
- [x] Failed Agent Classifier (ErrorSource)
- [ ] Standard Agent Fix Route (DelegateDevFix)
- [x] Dev Agent Fix Route & Resolution (DelegateQueen, QueenResolution)
- [x] Security Oversight Check (QueenSecCheck)
- [x] Security Takeover Loop (QueenSecTakeover)
- [x] Integrity Oversight Check (QueenIntegrityCheck)
- [x] Integrity Takeover Loop (QueenIntegrityTakeover)
- [x] Trigger Source Router (SourceCheck)
- [x] Tier 3 User Return (ReturnUser)
- [x] Security Agent Return (ReturnSec)

### Abstract Stretch Goals

We believe transparency is extremely important for a project like this. Above are the well-defined core goals that make up the central system—that is what is actively being developed right now. Below are the long-term abstract goals that, as of yet, are not actively being worked on.

- Set up a privacy automation system that takes the technical barriers out of online privacy and anonymity. Right now, if you want true online privacy you have to be highly technical and give up a lot of convenience for that privacy. We believe this is automatable and that with the right agentic setup we can provide true privacy to regular people with minimal inconvenience.
- Set up an interchangeable harness to allow the hive to utilize additional agentic systems. This is originally developed with Hermes Agent as the core, but we would like to branch out to allow utilization of other systems—OpenClaw, for example. This should facilitate seamless adoption of new agentic systems without a difficult migration process.
- Establish regular public audits of our enterprise servers. We recognize the need for better transparency when making the kind of privacy claims we do. The current standards have been proven to be biased, as many so-called "no logs" VPN providers have turned out to have logs when push comes to shove, despite passing audits. Therefore, we have come up with an idea for a new standard: technically savvy individuals with a social media presence would be given read-only access to our servers and the ability to record or stream an audit of our system without us having any input on what gets publicly published. We will deploy this when we are ready to move to a stable release. While in beta, we are looking for feedback, ideas, and interested auditors.
- Build out a phone app that can sync with a hive hosted on a separate computer, either our paid servers or your home PC. The phone app should have NPU support and be capable of facilitating the same kind of network security and privacy protections for the phone.
- Add in an automatic data removal feature that scrapes the web for your personal data and then submits removal requests to the corresponding websites. This is a lot harder than it sounds—as anyone who has ever utilized one of these tools can attest, these data broker sites seem to get your data back the next day after taking it down. Theoretically, with NefertitiAI locking down your privacy online, we should be able to cut off the data at the source and, with time, remove your personal information from these sites and keep it off.
- Build out 3D printer integration and robotic control systems to allow real-world automation.
- Build out a community marketplace where individuals who have locked down their personal data can, optionally, anonymize and monetize their data.

---

## ✨ What Nefertiti Does

### 🧠 Smart Request Understanding & Routing
- **Matches Effort to the Request**: Instantly handles greetings and quick questions, enriches analytical queries with factual and academic research, and escalates complex multi-step requests to its coordinated agent team.
- **Clarifies Before Guessing**: When a request is ambiguous, Nefertiti asks brief clarifying questions rather than guessing or hallucinating.
- **Confirms Complex Work Upfront**: Before launching multi-step background work or deep research, Nefertiti confirms the goal with the user.

### 🤝 Coordinated Multi-Agent Execution
- **Specialized Agents**: Delegates work across focused agents for **Research**, **Software Engineering**, **Infrastructure**, and **Security**.
- **Step-by-Step Task Planning**: Automatically breaks large goals into structured execution steps while keeping live task details obfuscated for user privacy.
- **Clean Summaries + Full Deliverables**: Keeps the chat clean with a concise executive summary when background tasks finish, while sending detailed execution summaries and generated deliverables by email.

### 🛡️ Built-In Safety & Accuracy Verification
- **Safety & Moderation**: Screens generated outputs for unsafe content, dangerous commands, and sensitive data exposure.
- **Fact-Checking & Intent Alignment**: Cross-checks research-backed responses against retrieved sources and verifies that outputs directly answer what the user asked—automatically refining responses when checks fail.

### 🔁 Continuous Oversight & Self-Healing
- **Real-Time Integrity Monitoring**: Continuously audits active tasks and agent health to catch stalls or failures early.
- **Queen Oversight**: Supervises the integrity monitor, security agent, and engineering agent—capable of taking over oversight directly if a monitoring component fails.
- **Fail-Closed Protection**: Automatically pauses new complex activity during active incidents, isolates and recovers the affected component, and re-audits system health before resuming.

### 🎙️ Real-Time Voice & Visual Presence
- **Hands-Free Voice Mode**: Supports natural real-time voice conversations with offline speech recognition and speech synthesis, echo/noise cancellation, and live streaming text transcripts as the assistant speaks.
- **Optional Live Visual Stream**: Supports projecting live agent visual/video streams directly into active sessions when needed.

### 👑 Account Management & Governance
- **Public Onboarding & Interactive Demo**: Includes an interactive guest demo, waitlist sign-up flows, account onboarding, and Google Sign-In.
- **Administration & Data Hygiene**: Includes role-based administrative tools and an automated long-term inactivity lifecycle that sends progressive reminder notices before cleaning up dormant accounts and associated data.

---

## 🤝 Contributing, Privacy & Licensing

- **Privacy Policy:** See [PRIVACY.md](PRIVACY.md) (mirrored in [`frontend/src/components/PrivacyPolicy.tsx`](frontend/src/components/PrivacyPolicy.tsx)).
- **Contributing:** See [CONTRIBUTING.md](CONTRIBUTING.md) for the pull request workflow, DCO commit sign-off (`git commit -s`), and security reporting guidelines.
- **License:** Licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)** — see [LICENSE](LICENSE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
