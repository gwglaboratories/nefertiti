# Post-Quantum ML-KEM-768 Architecture & Security Specification

This document specifies the end-to-end security architecture, key encapsulation pipeline, transport options, browser storage protection, and AES-256-GCM payload encryption implemented for the ML-KEM post-quantum security test stack.

---

## 1. Overview & Standard Compliance

- **Algorithm**: **ML-KEM-768** (FIPS 203 Module-Lattice-Based Key-Encapsulation Mechanism, formerly known as Kyber-768).
- **Security Category**: NIST Security Category 3 (equivalent security strength to AES-192 against quantum & classical attacks).
- **Artifact Sizes**:
  - Public Encapsulation Key: **1,184 bytes**
  - Ciphertext: **1,088 bytes**
  - Symmetric Shared Secret: **32 bytes (256 bits)**

---

## 2. End-to-End System Architecture

```
                                 POST-QUANTUM END-TO-END SECURITY PIPELINE
                                 
 ┌─────────────────────────────────────────────────────────┐               ┌────────────────────────────────────────────────────────┐
 │                   REACT FRONTEND APP                    │               │                  RUST BACKEND SERVER                   │
 │                (http://localhost:5174)                  │               │                 (http://0.0.0.0:42619)                │
 ├─────────────────────────────────────────────────────────┤               ├────────────────────────────────────────────────────────┤
 │                                                         │               │                                                        │
 │ 1. Session Persistence (localStorage)                   │               │ 1. Persistent Keystore (mlkem_server_key.enc)          │
 │    - Encrypted via Client Device AES Key                │               │    - Encrypted via Passphrase SHA-256 AES Key           │
 │    - Key imported with `extractable: false`             │               │    - Restores DecapsulationKey<MlKem768>               │
 │                                                         │               │                                                        │
 │ 2. Key Exchange Pipeline                                │               │ 2. Server Endpoints & Handlers                         │
 │    - Fetches Public Encapsulation Key (1184 bytes)      │ ──[GET /ws]──►│    - GET  /api/mlkem/public-key                      │
 │    - Encapsulates secret to generate Ciphertext         │ ◄──[Pub Key]──│    - POST /api/mlkem/exchange                       │
 │    - Sends Ciphertext for Server Decapsulation          │               │    - POST /api/mlkem/encapsulate-server              │
 │                                                         │               │    - GET  /ws/mlkem                                    │
 │ 3. Authenticated AES-256-GCM API Requests               │               │                                                        │
 │    - Encrypts JSON requests using ML-KEM Shared Key     │ ──[Secure]───►│ 3. Server Decryption & Response                        │
 │    - Decrypts JSON responses from Server                │ ◄──[Response]─│    - POST /api/mlkem/secure-request                   │
 │                                                         │               │    - Decrypts via aes_gcm::Aes256Gcm                    │
 └─────────────────────────────────────────────────────────┘               └────────────────────────────────────────────────────────┘
```

---

## 3. Key Encapsulation Pipeline (KEM Handshake)

### Step 1: Public Key Retrieval
The client connects to the backend over **WebSocket** (`ws://localhost:42619/ws/mlkem`) or **HTTP REST Webhook** (`GET /api/mlkem/public-key`) and requests the server's public key:
- Server returns `{ "algorithm": "ML-KEM-768 (FIPS 203)", "encapsulation_key_hex": "<1184_bytes_hex>" }`.

### Step 2: Encapsulation & Ciphertext Generation
The sender encapsulates a secret using the public `EncapsulationKey`:
- Produces a **1,088-byte Ciphertext** and a **256-bit Shared Secret** (`3ed39512...`).

### Step 3: Decapsulation & Shared Secret Establishment
The client transmits the hex ciphertext to the server (`/api/mlkem/exchange` or `/ws/mlkem` `exchange_ciphertext` event):
- The server uses its private `DecapsulationKey::<MlKem768>` to decapsulate the ciphertext.
- Both client and server now possess the **identical 256-bit shared secret key**.

---

## 4. Dual-Layer Storage Security Architecture

### Frontend Security Model (`mlkem_frontend_test`)
- **Device Storage Key**: The frontend derives a device-bound key using SHA-256 over client entropy (`userAgent` + static salt).
- **`localStorage` Encryption**: Raw shared keys are **never** stored in plaintext. The shared key is encrypted with AES-256-GCM (`mlkem_encrypted_secret` + `mlkem_storage_iv`). Browser DevTools inspection displays only encrypted ciphertext (`fda4af...`).
- **Non-Extractable In-Memory Key**: Decrypted shared keys are imported into Web Crypto API with **`extractable: false`**. Malicious scripts or browser extensions cannot call `exportKey` to read the key out of memory.
- **Self-Healing Key Rotation**: If an HTTP `400` or `401` key mismatch error occurs (e.g. after a master key change), the client automatically purges `localStorage`, re-runs the ML-KEM handshake, and retries the API call seamlessly.

### Backend Security Model (`backend`)
- **Master Passphrase Protection**: The server hashes a master passphrase (`NEFERTITI_MLKEM_SERVER_MASTER_KEY_PASSPHRASE_V1`) via SHA-256 to derive an AES-256 key.
- **Disk Persistence (Strategy 2)**: On first boot, the server generates a random 64-byte seed, encrypts it with AES-256-GCM, and saves the file to `backend/mlkem_server_key.enc`.
- **Reboot Recovery**: On subsequent restarts, the server loads `mlkem_server_key.enc`, decrypts the seed via AES-256-GCM, and restores the static ML-KEM-768 key pair across reboots.

---

## 5. End-to-End AES-256-GCM API Payload Encryption

Once the ML-KEM shared secret is established, all application API traffic (Login, Register, Dashboard) is encrypted:

### Request Encryption Flow
1. Client JSON Payload: `{"action":"user_login","username":"user@example.com","password":"password123"}`
2. Client encrypts payload using Web Crypto API `AES-GCM` with the 256-bit ML-KEM shared secret.
3. Transmits `{ "ciphertext_hex": "...", "iv_hex": "..." }` to `POST /api/mlkem/secure-request`.

### Server Processing & Response Encryption Flow
1. Server receives `{ ciphertext_hex, iv_hex }` and decrypts using `aes_gcm::Aes256Gcm` with its active ML-KEM shared secret.
2. Server processes request and logs plaintext: `[REST SECURE API] Decrypted Request Body`.
3. Server formulates response JSON and encrypts it using AES-256-GCM.
4. Returns `{ "response_ciphertext_hex": "...", "response_iv_hex": "..." }`.
5. Client decrypts response using Web Crypto API and renders the output.

---

## 6. Execution & Verification Instructions

### 1. Start Backend Server
```bash
cd backend
cargo run --bin ml_kem_test
```
*Server listens on **`http://0.0.0.0:42619`**.*

### 2. Start Frontend Dev App
```bash
cd mlkem_frontend_test
npm run dev -- --port 5174
```
*Frontend runs on **`http://localhost:5174/`**.*

---

## 7. File Reference Summary

- **`backend/src/bin/ml_kem_test.rs`**: Axum server, ML-KEM-768 handlers, persistent encrypted keystore (`mlkem_server_key.enc`), and AES-256-GCM request/response encryption.
- **`mlkem_frontend_test/src/services/mlkemService.ts`**: Web Crypto non-extractable key management, AES-256 encrypted `localStorage` persistence, and automatic self-healing key rotation.
- **`mlkem_frontend_test/src/App.tsx`**: Multi-page navigation (Login, Register, Dashboard) and real-time telemetry console.
