# NefertitiAI Desktop — Unified Hive GUI & Network Security Monitor

**Nefertiti Hive GUI** is a privacy-first, **offline-by-default** native desktop application (Rust + Tauri v2 + React) that brings together the entire local Nefertiti experience into a single downloadable package:

- **Overview & Quick Start Guide** — Local security posture score, OS firewall status, always-on passive intrusion alerts, Laya Decision Model background downloader, bundled NeMo Guardrails integrity verification (required for Paid Plan compatibility), Local Routa status, and Local Vault status
- **Auditable Network Monitor & Passive Intrusion Detection** — Native Linux `AF_PACKET` raw packet capture across all interfaces into a volatile 50,000-packet ring buffer (zero automatic disk logging) with live passive port-scan, sensitive-port probe, and offline-mode leak alerting directly into **Security Alerts**, plus **`Ctrl+F` audit search**, Pause/Freeze, CSV/JSON export, and Active Sockets view
- **Chat & Queen Goal Confirmation** — Offline-by-default local LLM chat (`127.0.0.1`) with clarifying questions, automatic multi-step goal decomposition, background task approval, and synthesized chat completion notifications
- **Routa Kanban Board** — Bundled native **`routa`** sidecar binary (`127.0.0.1`) with Backlog → To Do → In Progress → Review → Done columns plus an embedded Full Routa UI toggle
- **Local Encrypted Credential Vault** — PBKDF2-HMAC-SHA256 (200,000 iterations) + AES-256-GCM local vault (`0600` file on your PC, zero cloud credential storage) with a **pre-built `Nefertiti Paid Subscription Key` container**
- **Post-Quantum Encrypted Paid Plan Bridge** — Opt-in **NIST FIPS 203 ML-KEM-768 + AES-256-GCM** encrypted tunnel connecting your PC to Nefertiti's hosted No-Logs LLM API pass-through, Hosted Hive Mind MCP capability discovery, and ephemeral FIFO Backlog Queue (all user data processed in RAM and purged post-processing)
- **95% Local CPU / RAM Load Monitor** — Automatically detects sustained ≥ 95% local CPU or RAM load in Offline Mode and directs users to activate a **7-day free trial (card on file via Polar)** or Beta monthly subscription at `https://www.nefertitiai.com/billing`

---

## 1. End-User Installation (Ubuntu / Debian `.deb` Package)

> **Future goal:** A single click-through cross-platform install wizard. For now, follow these step-by-step instructions for Linux (`.deb`).

### Step 1 — Install the `.deb` package
Download `Nefertiti Hive GUI_0.1.0_amd64.deb` and run:
```bash
sudo apt install "./Nefertiti Hive GUI_0.1.0_amd64.deb"
```
This single package automatically installs:
1. `/usr/bin/nefertiti-hive-manager` — the unified desktop application
2. `/usr/bin/routa` — the bundled local Routa Kanban server (no separate install needed)
3. `/usr/lib/Nefertiti Hive GUI/routa-frontend/` — bundled Routa UI assets
4. Non-root raw packet capture capability (`setcap cap_net_raw,cap_net_admin=eip /usr/bin/nefertiti-hive-manager`) via the package `postinst` script

### Step 2 — Launch Nefertiti Hive GUI
Launch **Nefertiti Hive GUI** from your desktop application menu, or from a terminal:
```bash
nefertiti-hive-manager
```
*(If running over remote desktop / XRDP where GPU DRI3 compositing is unavailable, launch with:)*
```bash
WEBKIT_DISABLE_DMABUF_RENDERER=1 nefertiti-hive-manager
```

### Step 3 — Verify Offline-by-Default Privacy
1. Open the **Network Monitor** tab.
2. Confirm the header badge reads **`● RAW PACKETS`** (if you ran an unpacked binary without `.deb` install, run `sudo setcap cap_net_raw,cap_net_admin=eip /path/to/nefertiti-hive-manager`).
3. Press **`Ctrl+F`** to audit any IP, port, DNS query, TLS SNI hostname, or process. Click **Pause / Freeze** to stop new packets while auditing, or **Export CSV / JSON** to save a snapshot.

### Step 4 — Initialize Your Local Encrypted Vault
1. Open the **Local Vault** tab and create a master password (minimum 6 characters).
2. Your vault is encrypted locally at `~/.local/share/nefertiti-hive-gui/vault.enc` (`0600` permissions) and automatically creates the pre-built **`Nefertiti Paid Subscription Key`** container.
3. Click **Lock Vault** anytime to wipe all plaintext secrets from RAM immediately.

### Step 5 — Optional: Local Offline LLM Setup (Free / Offline Chat)
In Offline Mode, the **Chat** tab connects strictly to `http://127.0.0.1:11434` (zero internet calls). To chat completely offline:
```bash
# Install Ollama (https://ollama.com) and pull a local model:
ollama pull llama3.2
ollama serve
```
You can change the local LLM URL or model name anytime in the **Settings** tab.

### Step 6 — Optional: Activate a Paid Plan (Post-Quantum Encrypted Bridge)
When you subscribe to Beta (or start a **7-day free trial** with card on file via Polar at `https://www.nefertitiai.com/billing`):
1. Sign in at `https://www.nefertitiai.com/billing`, start your 7-day free trial or Paid Beta subscription, and copy your personal Product Key (`NFRT-KEY-...`, also saved in your web Vault).
2. Unlock **Local Vault** in `hive-gui` (or open **Cloud Plan** directly) and paste your Product Key into the pre-built **`Nefertiti Paid Subscription Key`** container.
3. Open **Cloud Plan**, confirm your Hosted Nefertiti Server URL, and click **Connect Cloud Plan** (requires unmodified bundled **NeMo Guardrails** — removing or modifying Guardrails violates Terms of Service and disables Paid Plan compatibility).
4. The app performs a live **ML-KEM-768 (FIPS 203)** key exchange (`/api/mlkem/public-key` → `/api/mlkem/exchange`) and encrypts Paid Plan LLM pass-through calls, Hosted Hive Mind MCP syncs, and Kanban FIFO Backlog dispatches with **AES-256-GCM** + `X-Ephemeral-Purge: true`.
5. Click **Disconnect (Go Offline)** anytime to return to 100% Offline Mode.

---

## 2. Building From Source (Developers)

### Prerequisites (Ubuntu / Debian)
- **Rust** (`rustup`, stable toolchain `>= 1.85`)
- **Node.js** (`>= 20`) & `npm`
- **System GTK / WebKit2GTK libraries:**
  ```bash
  sudo apt update && sudo apt install -y \
    libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
    librsvg2-dev patchelf build-essential
  ```

### Step 1 — Prepare Bundled Routa Sidecar & Assets
```bash
cd hive-gui
./scripts/prepare-sidecars.sh
```
This places the native `routa` binary into `manager/binaries/routa-<host-triple>` and copies Routa's static frontend & flow templates into `manager/resources/`.

### Step 2 — Install Frontend Dependencies
```bash
cd web
npm install
```

### Step 3 — Run Rust Unit Tests
```bash
cd ../manager
cargo test
```
*(To verify the live ML-KEM-768 post-quantum handshake against a local backend at `http://127.0.0.1:42617`:)*
```bash
cargo test test_live_mlkem768_handshake_with_backend -- --ignored --nocapture
```

### Step 4 — Compile the Release Binary & `.deb` Installer
Run from `hive-gui/manager/`:
```bash
../web/node_modules/.bin/tauri build --bundles deb
```
**Build outputs:**
- Standalone binary: `hive-gui/manager/target/release/nefertiti-hive-manager`
- Self-contained `.deb` installer: `hive-gui/manager/target/release/bundle/deb/Nefertiti Hive GUI_0.1.0_amd64.deb`

### Live Development Mode (Hot Reload)
```bash
cd hive-gui/manager
../web/node_modules/.bin/tauri dev
```

---

## 3. Repository Layout

```text
hive-gui/
├── README.md                  # Setup, installation & build instructions
├── scripts/
│   └── prepare-sidecars.sh    # Bundles native routa binary + static assets
├── manager/                   # Rust Tauri v2 desktop backend
│   ├── Cargo.toml
│   ├── tauri.conf.json        # Tauri bundle, externalBin, resources & deb postinst
│   ├── deb/postinst.sh        # Auto setcap cap_net_raw,cap_net_admin=eip on install
│   └── src/
│       ├── packet_monitor.rs  # Linux AF_PACKET raw capture + 50k ring buffer + DNS/TLS SNI
│       ├── net_monitor.rs     # OS socket & process table transparency monitor
│       ├── posture_scan.rs    # Local key/cert/firewall/port vulnerability scanner
│       ├── local_vault.rs     # PBKDF2-HMAC-SHA256 + AES-256-GCM vault + Subscription Key container
│       ├── routa_manager.rs   # Bundled local Routa sidecar & Kanban FIFO backlog manager
│       ├── chat_router.rs     # Offline local LLM router, Queen Goal Confirmation & PQ Paid pass-through
│       ├── pq_bridge.rs       # NIST FIPS 203 ML-KEM-768 + AES-256-GCM post-quantum bridge
│       ├── hive_bridge.rs     # Paid Plan MCP capability discovery & ephemeral FIFO queue dispatcher
│       ├── resource_monitor.rs# 95% CPU / RAM monitor prompting 7-day Polar trial via website
│       └── commands.rs        # Tauri IPC handlers
└── web/                       # Embedded React 19 + TypeScript + Vite UI
```
