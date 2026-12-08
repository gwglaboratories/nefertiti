# NefertitiAI — Local Network Security GUI Layer (`security-gui/`)

Downloadable, local-first desktop application built with **Tauri v2 (Rust)** + **React/TypeScript**.

## Folder Layout

- [`web/`](web/) — React + TypeScript + Vite frontend. Building `web/` produces `web/dist/`, which the Rust manager embeds directly into the standalone desktop binary.
- [`manager/`](manager/) — Native Rust Tauri v2 desktop application:
  - `src/net_monitor.rs` — Real-time OS socket & process inspector (**Network Transparency Monitor**), classifying outbound traffic as `LOCALHOST`, `TRUSTED_HIVE`, or `EXTERNAL` entirely in RAM.
  - `src/posture_scan.rs` — Local vulnerability posture scanner (private key & `.env` permissions, exposed `0.0.0.0` wildcard ports, TLS certificate expiration, OS firewall status).
  - `src/hive_bridge.rs` — Optional opt-in bridge to a local or cloud Nefertiti Hive for Vault-gated remediation delegation (`SecDelegate`) and Queen Oversight visibility. Defaults strictly to **Local-Only Mode** (zero outbound network traffic).

## Build & Run

### 1. Build the embeddable web bundle (`web/dist/`)
```bash
cd security-gui/web
npm install
npm run build
```

### 2. Run Rust unit tests
```bash
cd security-gui/manager
cargo test
```

### 3. Build the standalone Rust desktop binary / installers
```bash
# Release binary (embeds ../web/dist)
cd security-gui/manager
cargo build --release

# Or full OS installer bundles (.deb / .AppImage on Linux, .msi on Windows, .dmg on macOS)
cd security-gui/web
npx tauri build --config ../manager/tauri.conf.json
```
