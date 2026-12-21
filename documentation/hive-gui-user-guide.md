# Nefertiti AI Desktop (Hive GUI) — Setup & User Guide

**Version:** 0.1.0 (Beta)  
**Publisher:** GWG Laboratories LLC  
**Website & Account Portal:** [https://www.nefertitiai.com](https://www.nefertitiai.com)

---

## 1. Introduction & Privacy Architecture

**Nefertiti AI Desktop (Hive GUI)** is a privacy-first, **offline-by-default** desktop AI assistant and network security monitor. It brings together local AI chat, autonomous background task execution, encrypted credential storage, and real-time network intrusion monitoring in one installable application.

### Core Privacy Guarantees
- **Offline by Default:** Nothing leaves your computer unless you explicitly opt in (such as downloading the Laya model, toggling Web Research, or connecting a Cloud Plan).
- **Local-Only Data Storage:** Your settings, task board, and encrypted Password Vault (`vault.enc`) live strictly on the computer where you install Nefertiti AI.
- **Optional Post-Quantum Cloud Offloading:** If you subscribe to a Cloud Plan, requests are transmitted over a **NIST FIPS 203 ML-KEM-768 + AES-256-GCM** post-quantum encrypted connection, processed strictly in volatile server **RAM with zero logs**, returned encrypted to your device, and immediately wiped from server memory.

---

## 2. Installation

Download the installer for your operating system from the official Nefertiti Hive GUI GitHub Release page (and optionally verify its checksum against `SHA256SUMS.txt`):

| Platform | Installer File | How to Install |
| :--- | :--- | :--- |
| **Linux (Ubuntu / Debian x64)** | `Nefertiti Hive GUI_0.1.0_amd64.deb` | Run `sudo apt install "./Nefertiti Hive GUI_0.1.0_amd64.deb"` in a terminal. The package automatically installs the app, bundled sidecars, and non-root raw packet capture permissions (`setcap`). |
| **Windows (x64)** | `Nefertiti Hive GUI_0.1.0_x64-setup.exe` | Double-click the setup wizard and follow the on-screen prompts. |
| **macOS (Intel & Apple Silicon)** | `Nefertiti Hive GUI_0.1.0_x64.dmg` | Open the `.dmg` file and drag **Nefertiti Hive GUI** into your **Applications** folder *(runs natively on Intel Macs and via Rosetta 2 on Apple Silicon M1–M4)*. |

### Launching the Application
- Open **Nefertiti Hive GUI** from your system application menu (or run `nefertiti-hive-manager` from a terminal on Linux).
- *Linux Remote Desktop (XRDP) Tip:* If your remote display lacks GPU DRI3 compositing, launch with:
  ```bash
  WEBKIT_DISABLE_DMABUF_RENDERER=1 nefertiti-hive-manager
  ```

---

## 3. First-Run Quick Start Guide

When you open Nefertiti AI Desktop for the first time, the built-in **Nefertiti AI Quick Start Guide** modal appears automatically (you can reopen it anytime by clicking **Quick Start** in the top-right corner of the **Overview** tab).

Follow the four setup steps in order:
1. **Run a Security Check** — Inspect your computer for open ports, firewall state, and vulnerabilities.
2. **Download the Laya Decision Model (Recommended)** — Enables smarter routing, clarifying questions, and more natural offline conversations.
3. **Set Up Your Password Vault** — Create a local Master Password to store task credentials and your optional Cloud Plan Product Key securely on your PC.
4. **Choose Your AI Mode** — Run completely offline with a local **Ollama** model, or connect a **Cloud Plan** (7-day free trial or Paid Beta) to offload heavy compute to Nefertiti's private servers.

---

## 4. Getting Started: The Overview Tab

The **Overview** tab is your command center, displaying both your computer's security posture and the live health of all Nefertiti AI subsystems.

### Status Cards at a Glance
- **Offline / Cloud Mode Banner:** Confirms whether Nefertiti is running 100% offline or connected over the post-quantum Cloud Plan tunnel, and flags any unexpected external connections immediately.
- **Security Score:** 0–100 local security posture score along with your OS firewall status (`ufw` / `firewall-cmd` / `nft`).
- **Captured Network Activity:** Count of packets buffered in RAM by the passive network monitor.
- **Task Board:** Status of your local private Routa Kanban engine.
- **Password Vault:** Shows `NOT SET UP`, `LOCKED`, or `UNLOCKED` with entry count.
- **Security Alerts:** Combined count of active Security Check findings and live passive intrusion alerts.
- **NeMo Guardrails:** Shows `READY · VERIFIED` (or `TAMPERED` if integrity verification fails).
- **Laya Decision Engine & Research API:** Shows local readiness of Laya (`NEURAL READY` once the model is installed, or `CACHE MODE` heuristics before download) and opt-in Research API status.

### Downloading the Laya Decision Model (Highly Recommended)
On the **Overview** tab, an opt-in banner offers to download the **Laya Local Neural Model (~804 MB)**:
- Click **Download in Background** to fetch and SHA-256 verify the model directly into your local app data folder.
- Downloads are **resumable** and can be paused/cancelled at any time (click **Stay Offline** to dismiss the banner).
- Once installed, Laya upgrades from basic heuristics to full neural intent routing, enabling significantly more natural conversations and accurate clarifying questions.

### Running Security Checks & Passive Monitoring
- **On-Demand Security Check:** Click **Run Security Check** in the top-right corner of **Overview** to scan for:
  - Exposed wildcard listening ports (`0.0.0.0` / `::`) and high-risk open services
  - Disabled host firewall
  - Overly permissive private keys or secret files (`~/.ssh/*`, `.env`, `*.key`, `*.pem`)
  - Expiring or expired TLS certificates (`*.crt`)
- **Always-On Passive Security Scanning:** Passive monitoring runs continuously in RAM (zero disk logging), focusing on **network intrusion and unauthorized access**. Anomalies—such as inbound port-scan bursts, repeated probes against sensitive ports (SSH, RDP, databases), or unexpected outbound traffic while in Offline Mode—are flagged automatically in the **Security Alerts** tab.

### Built-In NeMo Guardrails & Integrity Policy
Nefertiti AI Desktop ships with **NeMo Guardrails** bundled locally to inhibit the generation of illegal or explicit content.
- On startup and before connecting to the Cloud Plan, the app cryptographically verifies the SHA-256 integrity of its bundled Guardrails files.
- **Terms of Service Notice:** Removing or modifying the bundled Guardrails violates GWG Laboratories LLC's Terms of Service, raises a `CRITICAL` Security Alert, and **makes your installation incompatible with the Paid / Cloud Plan**. Reinstall the official package to restore compatibility.

---

## 5. Using the Chat Tab

Switch to the **Chat** tab to start natural, real-time conversations with Nefertiti.

### Hardware Benchmark & Offline LLM Setup
Nefertiti AI Desktop is designed with **standard gaming PC hardware** as the benchmark so you can run small LLMs completely offline on `127.0.0.1:11434` with zero internet usage:
1. Install [Ollama](https://ollama.com) on your computer.
2. Pull a local model (for example: `ollama pull llama3.2`) and ensure Ollama is running (`ollama serve`).
3. You can customize the local LLM URL and model name anytime in the **Settings** tab.

### Handling Hardware Bottlenecks
If your computer's hardware is not powerful enough for heavy local models, you may experience slow responses or system sluggishness.
- When sustained **≥ 95% CPU or RAM load** is detected in Offline Mode, Nefertiti offers to offload demanding compute to our private hosted servers via a **Cloud Plan**—keeping your data stored locally while speeding up execution.

### Natural Interaction, Routing & Web Research
Chat with Nefertiti just as you would with a human assistant:
- **Clarifying Questions:** When a request is ambiguous, Laya routes it for clarification (`T1.5`) so the assistant asks focused follow-up questions before acting.
- **Complex Prompt Breakdown:** Multi-step requests are decomposed into structured component tasks.
- **Web Research (`T2 / T2.5`) Toggle:** Located in the Chat header and **OFF by default** for strict offline privacy. Turn it **ON** when you want factual or deep-research queries to perform live web/academic retrieval.
- **Show Diagnostics Toggle:** Optionally displays Laya tier confidence scores, Research API sources, and NeMo Guardrails evaluation metrics beneath each reply.

### Autonomous Background Tasks & Approval
For complex multi-step goals, Nefertiti presents a **Confirm Your Task Plan** card directly in Chat showing the proposed steps (and noting any credentials required):
1. Review the steps and click to approve/commit the plan to your **Task Board**.
2. Approved tasks execute **autonomously in the background**, letting you continue chatting or using your computer normally.
3. When all steps finish, Nefertiti synthesizes the results and posts a **Final Result** notification right back in **Chat** (and shows an unread badge on the **Chat** tab if you are viewing another tab).
4. *Performance Note:* Running autonomous background tasks locally may cause a **second noticeable slowdown** even on high-end hardware. Connecting a **Cloud Plan** offloads these background jobs to our private servers instead.

---

## 6. Task Board Tab

The **Task Board** tab runs a private, bundled **Routa Kanban** workspace (`Backlog` → `To Do` → `In Progress` → `Review` → `Done`) directly on your machine:
- View every multi-step task card created from your approved Chat plans.
- Manually create, move, or delete cards, or track automatic Cloud Plan progress as cards transition from **In Progress** to **Done**.

---

## 7. Credential & Data Management (Password Vault Tab)

When an autonomous task requires external credentials (such as an API key, GitHub token, or service login), manage them securely inside the **Password Vault** tab:

1. **First-Time Initialization:** Choose a strong **Master Password** (minimum 6 characters). Your vault is encrypted locally using **PBKDF2-HMAC-SHA256 (200,000 iterations) + AES-256-GCM** and saved with restricted permissions (`0600`) solely on your computer (`vault.enc`).
2. **Pre-Built Subscription Container:** The vault automatically includes a reserved **`Nefertiti Paid Subscription Key`** container for your Cloud Plan Product Key.
3. **Add & Manage Secrets:** Store, reveal, copy, or remove credentials needed by your workflows.
4. **Lock Anytime:** Click **Lock Vault** whenever you finish to immediately wipe all decrypted secrets from RAM.

---

## 8. Network Monitor & Security Alerts Tabs

### Network Monitor
Provides independent, real-time proof of what leaves your machine:
- Buffers up to **50,000 recent packets in volatile RAM** (zero automatic disk logging), showing protocol, source/destination IP & port, DNS queries, TLS SNI hostnames, process name, and privacy classification (`LOCALHOST`, `TRUSTED_HIVE`, `EXTERNAL`).
- Press **`Ctrl+F`** to filter or audit any IP, domain, port, or process.
- Use **Pause / Freeze** to inspect traffic at your own pace, or **Export CSV / JSON** to save an audit snapshot.

### Security Alerts
Centralizes all open security issues from two sources:
1. **On-Demand Security Checks** (exposed wildcard ports, firewall status, weak secret file permissions, expiring TLS certs, Guardrails integrity).
2. **Always-On Passive Intrusion Alerts** (inbound port scans, repeated sensitive-port access probes, unexpected external Nefertiti traffic while in Offline Mode).

---

## 9. Cloud Plan Tab (7-Day Free Trial & Paid Beta)

Connecting a **Cloud Plan** offloads heavy AI chat and autonomous background tasks to Nefertiti's private servers while preserving local data custody.

### How Your Data Is Handled on the Cloud Plan
- All payloads are encrypted in transit with **post-quantum cryptography (ML-KEM-768 + AES-256-GCM)**.
- Data is processed strictly in server **RAM with zero logs**, returned encrypted to your computer, and **immediately wiped from server memory**.
- Your data exists on our servers **only during active processing**. The only permanent storage location for your data is the computer where you installed Nefertiti AI.

### Activating Your 7-Day Free Trial or Paid Beta Subscription
1. Visit **[https://www.nefertitiai.com/billing](https://www.nefertitiai.com/billing)** (or click **Get 7-Day Trial / Subscribe on Website** inside the **Cloud Plan** tab) and sign in to your Nefertiti account.
2. Choose one of two options powered by **Polar.sh**:
   - **7-Day Free Trial (Card on File):** \$0 due today; automatically converts to **\$19/month Beta** after 7 days unless cancelled.
   - **Beta Monthly (\$19/month — Skip Trial / Early Upgrade):** Immediately activates paid status and unlocks **commercial use**. You can also end an active 7-day trial early anytime from `/billing`.
3. Copy your personal **Product Key** (`NFRT-KEY-...`) displayed on `/billing` (it is also automatically saved in your web account's Vault).
4. In **Nefertiti AI Desktop**, open the **Cloud Plan** tab, paste your Product Key into the **Product Key** field, and click **Connect Cloud Plan**.
   - *One-Time Setup:* Your personal Product Key stays the same across your 7-day trial, early upgrades, and monthly renewals—you only need to paste it once.
5. Click **Disconnect (Go Offline)** anytime to wipe ephemeral post-quantum session keys and return immediately to 100% Offline Mode.

> **Commercial Usage Policy:** The 7-day free trial is strictly for non-commercial personal evaluation. **Commercial use of Nefertiti hosted servers is permitted only on an active Paid Beta account.** You may upgrade early at any time from `https://www.nefertitiai.com/billing` to unlock commercial use immediately.

---

## 10. Settings & Troubleshooting

### Settings Tab
- **Local AI Model:** Configure your local Ollama server URL (default `http://127.0.0.1:11434`) and model name.
- **Laya Model Management:** Download, pause/cancel, or import a local `.tar.gz` Laya model archive offline.
- **Trusted Hosts & Extra Scan Paths:** Customize Network Monitor trusted hosts and additional folders for Security Checks.
- **Task Completion Email (Optional):** Configure an email address if you want completed Cloud Plan background task deliverables emailed upon completion.

### Quick Troubleshooting

| Issue | Solution |
| :--- | :--- |
| **"No local AI model is running"** in Offline Chat | Install [Ollama](https://ollama.com), run `ollama pull llama3.2` and `ollama serve`, or connect a **Cloud Plan** Product Key. |
| **"NeMo Guardrails Integrity Failed — Paid Plan Incompatible"** | Bundled Guardrails config files were modified or removed. Reinstall the official Nefertiti Hive GUI installer to restore Paid Plan compatibility. |
| **"Product key wasn't recognized or has expired"** | Verify your subscription is active at `https://www.nefertitiai.com/billing`, or rotate/copy your fresh `NFRT-KEY-...` key and paste it into **Cloud Plan**. |
| **Linux Network Monitor shows "Basic Connection View"** instead of Full Traffic Capture | If running an unpacked binary instead of the `.deb` package, grant raw capture capability with: `sudo setcap cap_net_raw,cap_net_admin=eip /path/to/nefertiti-hive-manager`. |
| **Blank window over Linux Remote Desktop (XRDP)** | Launch with `WEBKIT_DISABLE_DMABUF_RENDERER=1 nefertiti-hive-manager`. |
