# Third-Party Notices

This repository incorporates or integrates with third-party open-source software, libraries, models, and specifications. Full plain-text copies of the applicable third-party licenses are stored in [`3rd-party-licenses/`](3rd-party-licenses/), and the project's primary license is in [`LICENSE`](LICENSE).

---

## Component Summary

| Component | Usage in Nefertiti | License (SPDX) | Copyright / Attribution | Local License File |
| :--- | :--- | :--- | :--- | :--- |
| **React**, **React DOM**, **React Router** | Web frontend UI & routing (`frontend/`) | `MIT` | Meta Platforms, Inc. & Remix Software Inc. | [3rd-party-licenses/MIT.txt](3rd-party-licenses/MIT.txt) |
| **TypeScript** | Frontend static typing (`frontend/`) | `Apache-2.0` | Microsoft Corporation | [3rd-party-licenses/Apache-2.0.txt](3rd-party-licenses/Apache-2.0.txt) |
| **Vite**, **Framer Motion**, **Lucide React**, **react-markdown** | Frontend build tooling, animation, icons, Markdown | `MIT` / `ISC` | Respective project contributors | [3rd-party-licenses/MIT.txt](3rd-party-licenses/MIT.txt) |
| **Rust Ecosystem** (`axum`, `tokio`, `reqwest`, `serde`, `tower-http`, `rusqlite`, `tokio-postgres`, `jsonwebtoken`, `bcrypt`, `ml-kem`, `aes-gcm`, `rust-s3`, `quick-xml`) | Core gateway & research service (`backend/`, `research-api/`) | `MIT` / `Apache-2.0` | Respective Rust crate authors | [3rd-party-licenses/MIT.txt](3rd-party-licenses/MIT.txt), [3rd-party-licenses/Apache-2.0.txt](3rd-party-licenses/Apache-2.0.txt) |
| **Go Standard Library** & `golang.org/x/*` | Multi-agent mesh runtime (`agents/`) | `BSD-3-Clause` | The Go Authors | [3rd-party-licenses/BSD-3-Clause.txt](3rd-party-licenses/BSD-3-Clause.txt) |
| **a2a-go** (`github.com/a2aproject/a2a-go/v2`) | Agent-to-Agent (A2A v2) communication (`agents/`) | `Apache-2.0` | A2A Project Contributors | [3rd-party-licenses/Apache-2.0.txt](3rd-party-licenses/Apache-2.0.txt) |
| **Model Context Protocol SDKs** (`modelcontextprotocol/go-sdk`, Python `mcp`) | MCP tool & vault integration (`agents/`, `vaultwarden-engine/`) | `MIT` | Model Context Protocol Contributors | [3rd-party-licenses/MIT.txt](3rd-party-licenses/MIT.txt) |
| **go-sqlcipher** / **SQLCipher** | Encrypted local SQLite storage (`agents/`, `backend/`) | `BSD-3-Clause` | Zetetic LLC & `go-sqlcipher` Contributors | [3rd-party-licenses/BSD-3-Clause.txt](3rd-party-licenses/BSD-3-Clause.txt) |
| **Python** | Runtime for AI, routing, safety & voice engines | `PSF-2.0` | Python Software Foundation | [3rd-party-licenses/PSF-2.0.txt](3rd-party-licenses/PSF-2.0.txt) |
| **FastAPI**, **Uvicorn**, **Pydantic**, **HTTPX**, **Aiohttp**, **uv** | Python service frameworks, HTTP clients & package manager | `MIT` / `BSD-3-Clause` / `Apache-2.0` | Respective project authors | [3rd-party-licenses/MIT.txt](3rd-party-licenses/MIT.txt), [3rd-party-licenses/BSD-3-Clause.txt](3rd-party-licenses/BSD-3-Clause.txt), [3rd-party-licenses/Apache-2.0.txt](3rd-party-licenses/Apache-2.0.txt) |
| **Laya** (`convaiinnovations/laya`, ModernBERT-based) | Zero-token tier classifier (`laya-engine/`) | `Apache-2.0` | ConvAI Innovations & Answer.AI / LightOn | [3rd-party-licenses/Apache-2.0.txt](3rd-party-licenses/Apache-2.0.txt) |
| **NVIDIA NeMo Guardrails** | Output safety, fact-check & intent guardrails (`guardrails-engine/`) | `Apache-2.0` | NVIDIA Corporation | [3rd-party-licenses/Apache-2.0.txt](3rd-party-licenses/Apache-2.0.txt) |
| **Routa** | Tier 3 task planning & Kanban engine (`routa-engine/`) | `MIT` | Routa Contributors | [3rd-party-licenses/MIT.txt](3rd-party-licenses/MIT.txt) |
| **Hermes Agent** | Multi-agent MCP orchestrator | `MIT` | Nous Research / Hermes Contributors | [3rd-party-licenses/MIT.txt](3rd-party-licenses/MIT.txt) |
| **LiveKit SDKs & Agents** (`livekit-client`, `@livekit/components-react`, `livekit-agents`) | Real-time WebRTC audio/video (`frontend/`, `livekit-engine/`) | `Apache-2.0` | LiveKit, Inc. | [3rd-party-licenses/Apache-2.0.txt](3rd-party-licenses/Apache-2.0.txt) |
| **Sherpa-ONNX** | Local streaming STT (Zipformer) & TTS (Kokoro-82M) (`livekit-engine/`) | `Apache-2.0` | Next-gen Kaldi / Xiaomi Corp. & Contributors | [3rd-party-licenses/Apache-2.0.txt](3rd-party-licenses/Apache-2.0.txt) |
| **Silero VAD** & **ONNX Runtime** | Local voice activity detection & ONNX inference (`livekit-engine/`) | `MIT` | Silero Team; Microsoft Corporation | [3rd-party-licenses/MIT.txt](3rd-party-licenses/MIT.txt) |
| **Ollama** | Local LLM fallback inference runtime | `MIT` | Ollama Contributors | [3rd-party-licenses/MIT.txt](3rd-party-licenses/MIT.txt) |
| **Vaultwarden** | Isolated credential vault service (`vaultwarden-engine/`, container) | `GPL-3.0-only` | Vaultwarden Contributors *(separate container service)* | *Upstream GPL-3.0 container image* |
| **PostgreSQL** | Primary relational database engine (via Supabase) | `PostgreSQL` | The PostgreSQL Global Development Group & Regents of the University of California | [3rd-party-licenses/PostgreSQL.txt](3rd-party-licenses/PostgreSQL.txt) |
| **SQLite** | Embedded local database engine | Public Domain | D. Richard Hipp & SQLite Contributors | *Public Domain* |
| **IETF Specifications & RFC Code Components** (TLS, WebSockets, OAuth 2.0, JWT, HTTP/2) | Standards & protocol references implemented across services | `IETF-TLP-5.0` | IETF Trust | [3rd-party-licenses/IETF-TLP-5.0.txt](3rd-party-licenses/IETF-TLP-5.0.txt) |

---

## Additional Notices

- **AGPL-3.0 Project License**: Nefertiti's own source code is copyright © GWG Laboratories LLC and licensed under the GNU Affero General Public License v3.0 ([LICENSE](LICENSE)).
- **Separate Runtime Services**: External or container-isolated services such as Vaultwarden and cloud APIs (LiveKit Cloud, OpenRouter, Supabase, AWS S3/SES, Google OAuth, Zoho Campaigns) operate as independent services or APIs governed by their respective upstream licenses and terms of service.
- **License Verification**: Transitive dependencies managed via `package-lock.json`, `Cargo.lock`, `go.sum`, and `uv.lock` retain the original copyright and license notices embedded in their upstream distributions.
- **Inquiries**: For licensing or attribution inquiries, contact `legal@gwglaboratories.com`.
