//! Bundled NeMo Guardrails & Laya Decision Engine Sidecar Manager + Opt-In Laya Model Downloader.
//!
//! Strictly offline by default:
//! - Spawns bundled `guardrails-engine` and `laya-engine` sidecars ONLY on `127.0.0.1`.
//! - Passes `LAYA_OFFLINE_ONLY=1` and `HF_HUB_OFFLINE=1` to `laya-engine` so it NEVER initiates
//!   unrequested outbound traffic to HuggingFace.
//! - The Laya neural model (~804 MB) is downloaded ONLY when the user explicitly clicks
//!   "Download Laya AI Model" (or imports a local `.tar.gz` offline archive), targeting a
//!   GitHub Release asset with resumable HTTP Range streaming and SHA-256 verification.

use crate::models::{
    default_laya_model_release_url, ChatMessage, EngineSidecarStatus, GuardrailDiagnostic,
    GuardrailsIntegrityStatus, LayaDiagnostic, LayaFeedbackInput, LayaFeedbackResult,
    LayaModelStatus, LocalEnginesSnapshot, ResearchDiagnostic, ResearchSource, SttTranscriptResult,
    TtsAudioResult, VoicePipelineStatus,
};
use crate::routa_manager::LocalRoutaManager;
use flate2::read::GzDecoder;
use futures_util::StreamExt;
use ring::digest::{Context, SHA256};
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock as StdRwLock};
use std::time::{Duration, Instant};

const OFFICIAL_GUARDRAILS_CONFIG_YML: &[u8] =
    include_bytes!("../resources/guardrails-config/config.yml");
const OFFICIAL_GUARDRAILS_RAILS_CO: &[u8] =
    include_bytes!("../resources/guardrails-config/rails.co");

fn compute_guardrails_manifest_hash(config_yml: &[u8], rails_co: &[u8]) -> String {
    let mut ctx = Context::new(&SHA256);
    ctx.update(b"nfrt-guardrails-manifest-v1\n");
    ctx.update(b"config.yml:");
    ctx.update(&(config_yml.len() as u64).to_be_bytes());
    ctx.update(config_yml);
    ctx.update(b"\nrails.co:");
    ctx.update(&(rails_co.len() as u64).to_be_bytes());
    ctx.update(rails_co);
    hex::encode(ctx.finish().as_ref())
}

/// Verifies that the bundled NeMo Guardrails configuration files (`config.yml` and `rails.co`)
/// have not been removed or modified. Removing or altering Guardrails violates Nefertiti's
/// Terms of Service and disables Paid Plan compatibility.
pub fn verify_guardrails_config_dir(dir: Option<&Path>) -> GuardrailsIntegrityStatus {
    let expected_sha256 =
        compute_guardrails_manifest_hash(OFFICIAL_GUARDRAILS_CONFIG_YML, OFFICIAL_GUARDRAILS_RAILS_CO);

    let Some(cfg_dir) = dir else {
        return GuardrailsIntegrityStatus {
            verified: false,
            paid_plan_compatible: false,
            manifest_sha256: String::new(),
            expected_sha256,
            config_dir: None,
            reason: Some(
                "Bundled NeMo Guardrails configuration directory is missing or was removed."
                    .to_string(),
            ),
        };
    };

    let cfg_path = cfg_dir.join("config.yml");
    let rails_path = cfg_dir.join("rails.co");

    let cfg_bytes = match fs::read(&cfg_path) {
        Ok(b) => b,
        Err(_) => {
            return GuardrailsIntegrityStatus {
                verified: false,
                paid_plan_compatible: false,
                manifest_sha256: String::new(),
                expected_sha256,
                config_dir: Some(cfg_dir.display().to_string()),
                reason: Some("NeMo Guardrails config.yml is missing or unreadable.".to_string()),
            };
        }
    };
    let rails_bytes = match fs::read(&rails_path) {
        Ok(b) => b,
        Err(_) => {
            return GuardrailsIntegrityStatus {
                verified: false,
                paid_plan_compatible: false,
                manifest_sha256: String::new(),
                expected_sha256,
                config_dir: Some(cfg_dir.display().to_string()),
                reason: Some("NeMo Guardrails rails.co is missing or unreadable.".to_string()),
            };
        }
    };

    let manifest_sha256 = compute_guardrails_manifest_hash(&cfg_bytes, &rails_bytes);
    if manifest_sha256 != expected_sha256 {
        return GuardrailsIntegrityStatus {
            verified: false,
            paid_plan_compatible: false,
            manifest_sha256,
            expected_sha256,
            config_dir: Some(cfg_dir.display().to_string()),
            reason: Some(
                "NeMo Guardrails files were modified (SHA-256 mismatch). Modifying Guardrails violates Terms of Service and disables Paid Plan compatibility."
                    .to_string(),
            ),
        };
    }

    GuardrailsIntegrityStatus {
        verified: true,
        paid_plan_compatible: true,
        manifest_sha256,
        expected_sha256,
        config_dir: Some(cfg_dir.display().to_string()),
        reason: None,
    }
}

pub struct LocalEnginesManager {
    guardrails_url: String,
    laya_url: String,
    research_url: String,
    research_token: String,
    data_dir: PathBuf,
    resource_dir: Option<PathBuf>,
    guardrails_child: Option<Child>,
    laya_child: Option<Child>,
    research_child: Option<Child>,
    guardrails_mode: String,
    laya_mode: String,
    research_mode: String,
    guardrails_ready: bool,
    laya_ready: bool,
    research_ready: bool,
    guardrails_detail: Option<String>,
    laya_detail: Option<String>,
    research_detail: Option<String>,
    guardrails_error: Option<String>,
    laya_error: Option<String>,
    research_error: Option<String>,
    pub model_downloader: Arc<LayaModelDownloader>,
}

impl Drop for LocalEnginesManager {
    fn drop(&mut self) {
        self.stop_all();
    }
}

impl LocalEnginesManager {
    pub fn new(
        guardrails_url: String,
        laya_url: String,
        research_url: String,
        release_url: String,
        data_dir: PathBuf,
    ) -> Self {
        let model_dir = data_dir.join("models").join("laya");
        let downloader = Arc::new(LayaModelDownloader::new(model_dir, release_url));
        let research_token = discover_internal_service_token();
        Self {
            guardrails_url: guardrails_url.trim_end_matches('/').to_string(),
            laya_url: laya_url.trim_end_matches('/').to_string(),
            research_url: research_url.trim_end_matches('/').to_string(),
            research_token,
            data_dir,
            resource_dir: None,
            guardrails_child: None,
            laya_child: None,
            research_child: None,
            guardrails_mode: "stopped".to_string(),
            laya_mode: "stopped".to_string(),
            research_mode: "stopped".to_string(),
            guardrails_ready: false,
            laya_ready: false,
            research_ready: false,
            guardrails_detail: None,
            laya_detail: None,
            research_detail: None,
            guardrails_error: None,
            laya_error: None,
            research_error: None,
            model_downloader: downloader,
        }
    }

    pub fn set_resource_dir(&mut self, dir: Option<PathBuf>) {
        self.resource_dir = dir;
    }

    pub fn update_config(
        &mut self,
        guardrails_url: String,
        laya_url: String,
        research_url: String,
        release_url: String,
    ) {
        let g = guardrails_url.trim().trim_end_matches('/').to_string();
        if !g.is_empty() {
            self.guardrails_url = g;
        }
        let l = laya_url.trim().trim_end_matches('/').to_string();
        if !l.is_empty() {
            self.laya_url = l;
        }
        let r = research_url.trim().trim_end_matches('/').to_string();
        if !r.is_empty() {
            self.research_url = r;
        }
        self.model_downloader.set_release_url(release_url);
    }

    pub fn guardrails_api_url(&self) -> String {
        self.guardrails_url.clone()
    }

    pub fn laya_api_url(&self) -> String {
        self.laya_url.clone()
    }

    pub fn research_api_url(&self) -> String {
        self.research_url.clone()
    }

    pub fn research_auth_token(&self) -> String {
        self.research_token.clone()
    }

    pub fn stop_all(&mut self) {
        if let Some(mut c) = self.guardrails_child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(mut c) = self.laya_child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(mut c) = self.research_child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if self.guardrails_mode == "bundled_sidecar" {
            self.guardrails_mode = "stopped".to_string();
            self.guardrails_ready = false;
        }
        if self.laya_mode == "bundled_sidecar" {
            self.laya_mode = "stopped".to_string();
            self.laya_ready = false;
        }
        if self.research_mode == "bundled_sidecar" {
            self.research_mode = "stopped".to_string();
            self.research_ready = false;
        }
    }

    pub fn verify_guardrails_integrity(&self) -> GuardrailsIntegrityStatus {
        let cfg_dir = discover_resource_subdir(self.resource_dir.as_ref(), "guardrails-config");
        verify_guardrails_config_dir(cfg_dir.as_deref())
    }

    pub fn snapshot(&self) -> LocalEnginesSnapshot {
        let (g_bin, g_bundled) = discover_sidecar_binary("guardrails-engine");
        let (l_bin, l_bundled) = discover_sidecar_binary("laya-engine");
        let (r_bin, r_bundled) = discover_sidecar_binary("research-api");
        let guardrails_integrity = self.verify_guardrails_integrity();

        let g_mode = if self.guardrails_mode == "stopped" && g_bin.is_none() {
            "not_bundled".to_string()
        } else {
            self.guardrails_mode.clone()
        };
        let l_mode = if self.laya_mode == "stopped" && l_bin.is_none() {
            "not_bundled".to_string()
        } else {
            self.laya_mode.clone()
        };
        let r_mode = if self.research_mode == "stopped" && r_bin.is_none() {
            "not_bundled".to_string()
        } else {
            self.research_mode.clone()
        };

        LocalEnginesSnapshot {
            guardrails: EngineSidecarStatus {
                name: "guardrails-engine".to_string(),
                running: g_mode == "bundled_sidecar" || g_mode == "existing_local",
                mode: g_mode,
                api_url: self.guardrails_url.clone(),
                binary_path: g_bin.map(|p| p.display().to_string()),
                bundled_sidecar: g_bundled,
                engine_ready: self.guardrails_ready,
                detail: self.guardrails_detail.clone(),
                error: self.guardrails_error.clone(),
            },
            guardrails_integrity,
            laya: EngineSidecarStatus {
                name: "laya-engine".to_string(),
                running: l_mode == "bundled_sidecar" || l_mode == "existing_local",
                mode: l_mode,
                api_url: self.laya_url.clone(),
                binary_path: l_bin.map(|p| p.display().to_string()),
                bundled_sidecar: l_bundled,
                engine_ready: self.laya_ready,
                detail: self.laya_detail.clone(),
                error: self.laya_error.clone(),
            },
            research: EngineSidecarStatus {
                name: "research-api".to_string(),
                running: r_mode == "bundled_sidecar" || r_mode == "existing_local",
                mode: r_mode,
                api_url: self.research_url.clone(),
                binary_path: r_bin.map(|p| p.display().to_string()),
                bundled_sidecar: r_bundled,
                engine_ready: self.research_ready,
                detail: self.research_detail.clone(),
                error: self.research_error.clone(),
            },
            laya_model: self.model_downloader.status(),
        }
    }

    /// Probes existing local instances or spawns bundled `guardrails-engine`, `laya-engine`,
    /// and `research-api` sidecars strictly on `127.0.0.1` (100% offline by default — `research-api`
    /// only emits outbound web requests when the user enables Web Research for T2/T2.5 queries).
    pub async fn ensure_ready(&mut self, client: &reqwest::Client) -> LocalEnginesSnapshot {
        self.ensure_guardrails_ready(client).await;
        self.ensure_laya_ready(client).await;
        self.ensure_research_ready(client).await;
        self.snapshot()
    }

    async fn ensure_guardrails_ready(&mut self, client: &reqwest::Client) {
        if let Some(health) = probe_engine_health(client, &self.guardrails_url).await {
            if self.guardrails_mode != "bundled_sidecar" {
                self.guardrails_mode = "existing_local".to_string();
            }
            self.guardrails_ready = true;
            let nemo_loaded = health
                .get("nemo_rails_loaded")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            self.guardrails_detail = Some(if nemo_loaded {
                "NeMo Guardrails + Output Evaluators active".to_string()
            } else {
                "Safety & Output Discipline Evaluators active".to_string()
            });
            self.guardrails_error = None;
            return;
        }

        if let (Some(bin), _) = discover_sidecar_binary("guardrails-engine") {
            let port = parse_url_port(&self.guardrails_url, 8000);
            let mut cmd = Command::new(&bin);
            apply_no_window(&mut cmd);
            cmd.args(["--host", "127.0.0.1", "--port", &port.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if let Some(cfg_dir) =
                discover_resource_subdir(self.resource_dir.as_ref(), "guardrails-config")
            {
                cmd.env("GUARDRAILS_CONFIG_DIR", cfg_dir);
            }
            match cmd.spawn() {
                Ok(child) => {
                    self.guardrails_child = Some(child);
                    self.guardrails_mode = "bundled_sidecar".to_string();
                    // PyInstaller onefile unpack + FastAPI boot takes ~2-6s
                    for _ in 0..24 {
                        tokio::time::sleep(Duration::from_millis(350)).await;
                        if let Some(health) = probe_engine_health(client, &self.guardrails_url).await
                        {
                            self.guardrails_ready = true;
                            let nemo_loaded = health
                                .get("nemo_rails_loaded")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            self.guardrails_detail = Some(if nemo_loaded {
                                "Bundled NeMo Guardrails active".to_string()
                            } else {
                                "Bundled Safety Evaluators active".to_string()
                            });
                            self.guardrails_error = None;
                            return;
                        }
                    }
                    self.guardrails_error =
                        Some("Bundled guardrails-engine is starting up...".to_string());
                }
                Err(e) => {
                    self.guardrails_error =
                        Some(format!("Failed to launch guardrails-engine: {}", e));
                }
            }
        }
    }

    async fn ensure_laya_ready(&mut self, client: &reqwest::Client) {
        if let Some(health) = probe_engine_health(client, &self.laya_url).await {
            if self.laya_mode != "bundled_sidecar" {
                self.laya_mode = "existing_local".to_string();
            }
            let ready = health
                .get("engine_ready")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            self.laya_ready = ready;
            self.laya_detail = Some(if ready {
                "Neural Laya model loaded (local CPU)".to_string()
            } else {
                "Running in offline cache & heuristic mode (model not downloaded yet)".to_string()
            });
            self.laya_error = None;
            return;
        }

        if let (Some(bin), _) = discover_sidecar_binary("laya-engine") {
            let _ = fs::create_dir_all(&self.data_dir);
            let port = parse_url_port(&self.laya_url, 8088);
            let feedback_db = self.data_dir.join("laya_feedback.db");
            let mut cmd = Command::new(&bin);
            apply_no_window(&mut cmd);
            cmd.args(["--host", "127.0.0.1", "--port", &port.to_string()])
                .env("LAYA_FEEDBACK_DB", &feedback_db)
                .env("LAYA_OFFLINE_ONLY", "1")
                .env("HF_HUB_OFFLINE", "1")
                .env("TRANSFORMERS_OFFLINE", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());

            if let Some(vec_dir) =
                discover_resource_subdir(self.resource_dir.as_ref(), "laya-vector-store")
            {
                cmd.env("LAYA_VECTOR_STORE_DIR", vec_dir);
            }
            if let Some(train_dir) =
                discover_resource_subdir(self.resource_dir.as_ref(), "laya-trainingdata")
            {
                cmd.env("LAYA_TRAINING_DATA_DIR", train_dir);
            }
            if let Some(installed_dir) = self.model_downloader.installed_model_path() {
                cmd.env("LAYA_MODEL_PATH", installed_dir);
            }

            match cmd.spawn() {
                Ok(child) => {
                    self.laya_child = Some(child);
                    self.laya_mode = "bundled_sidecar".to_string();
                    // PyInstaller + CPU PyTorch unpack can take ~6-15s on first launch
                    for _ in 0..45 {
                        tokio::time::sleep(Duration::from_millis(400)).await;
                        if let Some(health) = probe_engine_health(client, &self.laya_url).await {
                            let ready = health
                                .get("engine_ready")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            self.laya_ready = ready;
                            self.laya_detail = Some(if ready {
                                "Bundled Laya neural model active (local CPU)".to_string()
                            } else {
                                "Bundled Laya active (offline cache & heuristics — download model to enable neural routing)"
                                    .to_string()
                            });
                            self.laya_error = None;
                            return;
                        }
                    }
                    self.laya_error = Some("Bundled laya-engine is starting up...".to_string());
                }
                Err(e) => {
                    self.laya_error = Some(format!("Failed to launch laya-engine: {}", e));
                }
            }
        }
    }

    async fn ensure_research_ready(&mut self, client: &reqwest::Client) {
        if let Some(health) =
            probe_research_health(client, &self.research_url, &self.research_token).await
        {
            if self.research_mode != "bundled_sidecar" {
                self.research_mode = "existing_local".to_string();
            }
            self.research_ready = true;
            let backends = health
                .get("browsing_backends")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "direct-http".to_string());
            self.research_detail = Some(format!("Research API ready ({})", backends));
            self.research_error = None;
            return;
        }

        if let (Some(bin), _) = discover_sidecar_binary("research-api") {
            let mut port = parse_url_port(&self.research_url, 8180);
            // If configured port is already bound by an unrelated service (e.g., returning 401
            // with an unknown token), pick a free loopback port so our bundled sidecar boots cleanly.
            if std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
                if let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", 0)) {
                    if let Ok(addr) = listener.local_addr() {
                        port = addr.port();
                        self.research_url = format!("http://127.0.0.1:{}", port);
                    }
                }
            }
            let mut cmd = Command::new(&bin);
            apply_no_window(&mut cmd);
            cmd.env("RESEARCH_API_HOST", "127.0.0.1")
                .env("RESEARCH_API_PORT", port.to_string())
                .env("INTERNAL_SERVICE_TOKEN", &self.research_token)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());

            match cmd.spawn() {
                Ok(child) => {
                    self.research_child = Some(child);
                    self.research_mode = "bundled_sidecar".to_string();
                    for _ in 0..16 {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        if let Some(health) =
                            probe_research_health(client, &self.research_url, &self.research_token)
                                .await
                        {
                            self.research_ready = true;
                            let backends = health
                                .get("browsing_backends")
                                .and_then(|v| v.as_array())
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|x| x.as_str())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                })
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| "direct-http".to_string());
                            self.research_detail =
                                Some(format!("Bundled Research API ({})", backends));
                            self.research_error = None;
                            return;
                        }
                    }
                    self.research_error =
                        Some("Bundled research-api is starting up...".to_string());
                }
                Err(e) => {
                    self.research_error = Some(format!("Failed to launch research-api: {}", e));
                }
            }
        }
    }
}

/// Manages opt-in background download, SHA-256 verification, and safe `.tar.gz` extraction
/// of the Laya neural model from GitHub Releases (or local offline archive import).
pub struct LayaModelDownloader {
    model_dir: PathBuf,
    status: StdRwLock<LayaModelStatus>,
    cancel_flag: AtomicBool,
}

impl LayaModelDownloader {
    pub fn new(model_dir: PathBuf, release_url: String) -> Self {
        let effective_url = if release_url.trim().is_empty() {
            default_laya_model_release_url()
        } else {
            release_url.trim().to_string()
        };
        let installed = resolve_installed_model_dir(&model_dir).is_some();
        let part_bytes = fs::metadata(model_dir.join(".download.part"))
            .map(|m| m.len())
            .unwrap_or(0);
        Self {
            status: StdRwLock::new(LayaModelStatus {
                installed,
                downloading: false,
                state: if installed {
                    "installed".to_string()
                } else {
                    "not_installed".to_string()
                },
                model_dir: model_dir.display().to_string(),
                release_url: effective_url,
                downloaded_bytes: part_bytes,
                total_bytes: None,
                percent: if installed { 100.0 } else { 0.0 },
                speed_mbps: 0.0,
                error: None,
            }),
            model_dir,
            cancel_flag: AtomicBool::new(false),
        }
    }

    pub fn set_release_url(&self, release_url: String) {
        let trimmed = release_url.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.status.write() {
            guard.release_url = trimmed.to_string();
        }
    }

    pub fn installed_model_path(&self) -> Option<PathBuf> {
        resolve_installed_model_dir(&self.model_dir)
    }

    pub fn status(&self) -> LayaModelStatus {
        let installed = resolve_installed_model_dir(&self.model_dir).is_some();
        if let Ok(mut guard) = self.status.write() {
            guard.installed = installed;
            if installed && !guard.downloading && guard.state == "not_installed" {
                guard.state = "installed".to_string();
                guard.percent = 100.0;
            }
            return guard.clone();
        }
        LayaModelStatus {
            installed,
            downloading: false,
            state: if installed {
                "installed".to_string()
            } else {
                "not_installed".to_string()
            },
            model_dir: self.model_dir.display().to_string(),
            release_url: default_laya_model_release_url(),
            downloaded_bytes: 0,
            total_bytes: None,
            percent: if installed { 100.0 } else { 0.0 },
            speed_mbps: 0.0,
            error: None,
        }
    }

    pub fn request_cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }

    /// Streams the Laya model `.tar.gz` release archive to disk in the background with HTTP
    /// `Range` resume support, optional SHA-256 verification, safe tar extraction, and live
    /// progress callbacks.
    pub async fn download_and_install<F>(
        &self,
        client: &reqwest::Client,
        url_override: Option<String>,
        expected_sha256: Option<String>,
        laya_api_url: &str,
        mut on_progress: F,
    ) -> Result<LayaModelStatus, String>
    where
        F: FnMut(LayaModelStatus),
    {
        let download_url = {
            let mut guard = self.status.write().map_err(|_| "Lock error".to_string())?;
            if guard.downloading {
                return Err("Laya model download is already in progress.".to_string());
            }
            let u = url_override
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| guard.release_url.clone());
            if !u.starts_with("https://") && !u.starts_with("http://127.0.0.1") {
                return Err("Model download URL must use HTTPS (or 127.0.0.1 for local testing).".to_string());
            }
            self.cancel_flag.store(false, Ordering::SeqCst);
            guard.downloading = true;
            guard.release_url = u.clone();
            guard.state = "downloading".to_string();
            guard.error = None;
            on_progress(guard.clone());
            u
        };

        let result = self
            .run_download_flow(
                client,
                &download_url,
                expected_sha256.as_deref(),
                laya_api_url,
                &mut on_progress,
            )
            .await;

        match result {
            Ok(final_status) => Ok(final_status),
            Err(err) => {
                let was_cancelled = self.cancel_flag.load(Ordering::SeqCst);
                let snap = {
                    let mut guard = self.status.write().unwrap();
                    guard.downloading = false;
                    guard.speed_mbps = 0.0;
                    if was_cancelled {
                        guard.state = "cancelled".to_string();
                        guard.error = Some("Download paused/cancelled (partial file kept for resume).".to_string());
                    } else {
                        guard.state = "error".to_string();
                        guard.error = Some(err.clone());
                    }
                    guard.clone()
                };
                on_progress(snap);
                Err(err)
            }
        }
    }

    async fn run_download_flow<F>(
        &self,
        client: &reqwest::Client,
        download_url: &str,
        expected_sha256: Option<&str>,
        laya_api_url: &str,
        on_progress: &mut F,
    ) -> Result<LayaModelStatus, String>
    where
        F: FnMut(LayaModelStatus),
    {
        fs::create_dir_all(&self.model_dir)
            .map_err(|e| format!("Failed to create model directory: {}", e))?;

        let lower_url = download_url.to_ascii_lowercase();
        let is_archive_url = lower_url.ends_with(".tar.gz") || lower_url.ends_with(".tgz");

        if is_archive_url {
            match self
                .download_tar_gz_archive(client, download_url, expected_sha256, on_progress)
                .await
            {
                Ok((downloaded, total_bytes)) => {
                    return self
                        .finalize_installed_model(
                            client,
                            laya_api_url,
                            downloaded,
                            total_bytes,
                            on_progress,
                        )
                        .await;
                }
                Err(err)
                    if err.contains("HTTP 404")
                        && download_url.contains("gwglaboratories/nefertiti/releases/download/laya-models-v1") =>
                {
                    // Legacy unpublished GitHub release URL — seamlessly fall back to the public
                    // Hugging Face mirror (convaiinnovations/laya) so end users never hit a 404.
                    let fallback_url = default_laya_model_release_url();
                    if let Ok(mut guard) = self.status.write() {
                        guard.release_url = fallback_url.clone();
                    }
                    let (downloaded, total_bytes) = self
                        .download_model_directory_files(
                            client,
                            &fallback_url,
                            expected_sha256,
                            on_progress,
                        )
                        .await?;
                    return self
                        .finalize_installed_model(
                            client,
                            laya_api_url,
                            downloaded,
                            total_bytes,
                            on_progress,
                        )
                        .await;
                }
                Err(err) => return Err(err),
            }
        }

        let (downloaded, total_bytes) = self
            .download_model_directory_files(client, download_url, expected_sha256, on_progress)
            .await?;
        self.finalize_installed_model(client, laya_api_url, downloaded, total_bytes, on_progress)
            .await
    }

    async fn download_model_directory_files<F>(
        &self,
        client: &reqwest::Client,
        base_url: &str,
        expected_sha256: Option<&str>,
        on_progress: &mut F,
    ) -> Result<(u64, Option<u64>), String>
    where
        F: FnMut(LayaModelStatus),
    {
        let base = normalize_model_base_url(base_url);

        // 1. Download lightweight config & tokenizer files first (~3.5 MB total)
        let small_files = [
            "rl_agent_config.json",
            "encoder/config.json",
            "tokenizer/tokenizer_config.json",
            "tokenizer/tokenizer.json",
        ];
        for rel in small_files {
            if self.cancel_flag.load(Ordering::SeqCst) {
                return Err("Download cancelled by user.".to_string());
            }
            let target = self.model_dir.join(rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed creating model subdir: {}", e))?;
            }
            let file_url = format!("{}/{}", base, rel);
            let resp = client
                .get(&file_url)
                .header("User-Agent", "Nefertiti-Hive-GUI/0.1.0")
                .send()
                .await
                .map_err(|e| format!("Failed to fetch {}: {}", rel, e))?;
            if !resp.status().is_success() {
                return Err(format!(
                    "Model file {} returned HTTP {} ({})",
                    rel,
                    resp.status().as_u16(),
                    file_url
                ));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("Failed reading {}: {}", rel, e))?;
            fs::write(&target, &bytes)
                .map_err(|e| format!("Failed writing {}: {}", target.display(), e))?;
        }

        // 2. Stream model.safetensors (~804 MB) with HTTP Range resume & live progress
        let weights_url = format!("{}/model.safetensors", base);
        let part_path = self.model_dir.join(".download.part");
        let weights_path = self.model_dir.join("model.safetensors");
        let (downloaded, total_bytes) = self
            .stream_file_with_resume(client, &weights_url, &part_path, on_progress)
            .await?;

        self.verify_optional_sha256(&part_path, expected_sha256, on_progress)?;

        if weights_path.exists() {
            let _ = fs::remove_file(&weights_path);
        }
        fs::rename(&part_path, &weights_path)
            .map_err(|e| format!("Failed finalizing model.safetensors: {}", e))?;

        Ok((downloaded, total_bytes))
    }

    async fn download_tar_gz_archive<F>(
        &self,
        client: &reqwest::Client,
        download_url: &str,
        expected_sha256: Option<&str>,
        on_progress: &mut F,
    ) -> Result<(u64, Option<u64>), String>
    where
        F: FnMut(LayaModelStatus),
    {
        let part_path = self.model_dir.join(".download.part");
        let (downloaded, total_bytes) = self
            .stream_file_with_resume(client, download_url, &part_path, on_progress)
            .await?;

        self.verify_optional_sha256(&part_path, expected_sha256, on_progress)?;

        {
            let mut guard = self.status.write().unwrap();
            guard.state = "extracting".to_string();
            guard.speed_mbps = 0.0;
            on_progress(guard.clone());
        }
        extract_tar_gz_safely(&part_path, &self.model_dir)?;
        let _ = fs::remove_file(&part_path);
        Ok((downloaded, total_bytes))
    }

    async fn stream_file_with_resume<F>(
        &self,
        client: &reqwest::Client,
        download_url: &str,
        part_path: &Path,
        on_progress: &mut F,
    ) -> Result<(u64, Option<u64>), String>
    where
        F: FnMut(LayaModelStatus),
    {
        let existing_len = fs::metadata(part_path).map(|m| m.len()).unwrap_or(0);

        let mut req = client
            .get(download_url)
            .header("User-Agent", "Nefertiti-Hive-GUI/0.1.0");
        if existing_len > 0 {
            req = req.header("Range", format!("bytes={}-", existing_len));
        }

        let resp = req
            .send()
            .await
            .map_err(|e| format!("Failed to reach model URL: {}", e))?;

        let status_code = resp.status();
        // If server doesn't support Range or file size changed (416), restart cleanly from byte 0
        let (resp, mut downloaded) = if status_code == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            let _ = fs::remove_file(part_path);
            let retry = client
                .get(download_url)
                .header("User-Agent", "Nefertiti-Hive-GUI/0.1.0")
                .send()
                .await
                .map_err(|e| format!("Failed to retry model download: {}", e))?;
            if !retry.status().is_success() {
                return Err(format!(
                    "Model source returned HTTP {} ({})",
                    retry.status().as_u16(),
                    download_url
                ));
            }
            (retry, 0u64)
        } else if status_code == reqwest::StatusCode::PARTIAL_CONTENT {
            (resp, existing_len)
        } else if status_code.is_success() {
            (resp, 0u64)
        } else {
            return Err(format!(
                "Model source returned HTTP {} ({}). Verify the URL exists and is accessible.",
                status_code.as_u16(),
                download_url
            ));
        };

        let total_bytes = resp.content_length().map(|len| len + downloaded);
        let mut file = if downloaded > 0 {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(part_path)
                .map_err(|e| format!("Failed to open partial download file: {}", e))?
        } else {
            File::create(part_path)
                .map_err(|e| format!("Failed to create download file: {}", e))?
        };

        let mut stream = resp.bytes_stream();
        let started = Instant::now();
        let start_offset = downloaded;
        let mut last_emit = Instant::now();

        while let Some(chunk_res) = stream.next().await {
            if self.cancel_flag.load(Ordering::SeqCst) {
                let _ = file.flush();
                return Err("Download cancelled by user.".to_string());
            }
            let chunk = chunk_res.map_err(|e| format!("Download interrupted: {}", e))?;
            file.write_all(&chunk)
                .map_err(|e| format!("Failed writing model file: {}", e))?;
            downloaded += chunk.len() as u64;

            if last_emit.elapsed() >= Duration::from_millis(250) {
                let elapsed_secs = started.elapsed().as_secs_f32().max(0.1);
                let speed_mbps =
                    ((downloaded - start_offset) as f32 / (1024.0 * 1024.0)) / elapsed_secs;
                let pct = total_bytes
                    .filter(|&t| t > 0)
                    .map(|t| ((downloaded as f64 / t as f64) * 100.0).min(99.5) as f32)
                    .unwrap_or(0.0);
                let snap = {
                    let mut guard = self.status.write().unwrap();
                    guard.downloaded_bytes = downloaded;
                    guard.total_bytes = total_bytes;
                    guard.percent = pct;
                    guard.speed_mbps = (speed_mbps * 10.0).round() / 10.0;
                    guard.clone()
                };
                on_progress(snap);
                last_emit = Instant::now();
            }
        }
        file.flush()
            .map_err(|e| format!("Failed flushing downloaded file: {}", e))?;
        Ok((downloaded, total_bytes))
    }

    fn verify_optional_sha256<F>(
        &self,
        path: &Path,
        expected_sha256: Option<&str>,
        on_progress: &mut F,
    ) -> Result<(), String>
    where
        F: FnMut(LayaModelStatus),
    {
        let expected_clean = expected_sha256
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        if let Some(expected_hex) = expected_clean {
            let snap = {
                let mut guard = self.status.write().unwrap();
                guard.state = "verifying".to_string();
                guard.speed_mbps = 0.0;
                guard.clone()
            };
            on_progress(snap);
            let actual_hex = compute_file_sha256(path)?;
            if actual_hex != expected_hex {
                let _ = fs::remove_file(path);
                return Err(format!(
                    "SHA-256 mismatch for Laya model file (expected {}, got {}).",
                    expected_hex, actual_hex
                ));
            }
        }
        Ok(())
    }

    async fn finalize_installed_model<F>(
        &self,
        client: &reqwest::Client,
        laya_api_url: &str,
        downloaded: u64,
        total_bytes: Option<u64>,
        on_progress: &mut F,
    ) -> Result<LayaModelStatus, String>
    where
        F: FnMut(LayaModelStatus),
    {
        let installed_path = resolve_installed_model_dir(&self.model_dir).ok_or_else(|| {
            "Download completed, but no valid Laya model (rl_agent_config.json + weights) was found."
                .to_string()
        })?;

        // Notify running laya-engine sidecar to hot-reload the newly installed local model
        let _ = notify_laya_reload(client, laya_api_url, &installed_path).await;

        let final_snap = {
            let mut guard = self.status.write().unwrap();
            guard.installed = true;
            guard.downloading = false;
            guard.state = "installed".to_string();
            guard.downloaded_bytes = downloaded;
            guard.total_bytes = total_bytes.or(Some(downloaded));
            guard.percent = 100.0;
            guard.speed_mbps = 0.0;
            guard.error = None;
            guard.clone()
        };
        on_progress(final_snap.clone());
        Ok(final_snap)
    }

    /// Imports an offline `.tar.gz` Laya model pack directly from local disk (air-gapped installs).
    pub async fn import_local_archive(
        &self,
        client: &reqwest::Client,
        archive_path: &Path,
        expected_sha256: Option<&str>,
        laya_api_url: &str,
    ) -> Result<LayaModelStatus, String> {
        if !archive_path.is_file() {
            return Err(format!(
                "Archive file not found: {}",
                archive_path.display()
            ));
        }
        if let Some(expected_hex) = expected_sha256
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
        {
            let actual_hex = compute_file_sha256(archive_path)?;
            if actual_hex != expected_hex {
                return Err(format!(
                    "SHA-256 mismatch for offline archive (expected {}, got {}).",
                    expected_hex, actual_hex
                ));
            }
        }

        fs::create_dir_all(&self.model_dir)
            .map_err(|e| format!("Failed to create model directory: {}", e))?;
        extract_tar_gz_safely(archive_path, &self.model_dir)?;

        let installed_path = resolve_installed_model_dir(&self.model_dir).ok_or_else(|| {
            "Archive extracted, but no valid Laya model (rl_agent_config.json + weights) was found."
                .to_string()
        })?;
        let _ = notify_laya_reload(client, laya_api_url, &installed_path).await;

        let mut guard = self.status.write().unwrap();
        guard.installed = true;
        guard.downloading = false;
        guard.state = "installed".to_string();
        guard.percent = 100.0;
        guard.speed_mbps = 0.0;
        guard.error = None;
        Ok(guard.clone())
    }
}

/// Normalizes a browseable Hugging Face repo URL (e.g. `https://huggingface.co/org/repo`
/// or `https://huggingface.co/org/repo/tree/main`) into its direct file download prefix
/// (`https://huggingface.co/org/repo/resolve/main`). Non-HF URLs are returned trimmed as-is.
pub fn normalize_model_base_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    if let Some(rest) = trimmed.strip_prefix("https://huggingface.co/") {
        let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() == 2 {
            return format!("https://huggingface.co/{}/{}/resolve/main", parts[0], parts[1]);
        }
        if parts.len() >= 4 && parts[2] == "tree" {
            return format!(
                "https://huggingface.co/{}/{}/resolve/{}",
                parts[0],
                parts[1],
                parts[3..].join("/")
            );
        }
    }
    trimmed.to_string()
}

fn apply_no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

async fn notify_laya_reload(
    client: &reqwest::Client,
    laya_api_url: &str,
    model_path: &Path,
) -> Result<(), String> {
    let url = format!("{}/reload-model", laya_api_url.trim_end_matches('/'));
    let resp = client
        .post(&url)
        .json(&json!({ "model_path": model_path.display().to_string() }))
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| format!("Failed to notify laya-engine reload: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("laya-engine reload returned HTTP {}", resp.status()));
    }
    Ok(())
}

/// Calls the local loopback Laya Decision Engine (`POST /classify`) to obtain tier classification
/// diagnostics (tier, confidence, per-tier probability distribution, source, and latency).
pub async fn classify_with_laya(
    client: &reqwest::Client,
    laya_api_url: &str,
    query: &str,
    timeout_secs: u64,
) -> LayaDiagnostic {
    let clean_base = laya_api_url.trim().trim_end_matches('/');
    let url = format!("{}/classify", clean_base);

    let resp = match client
        .post(&url)
        .json(&json!({ "query": query }))
        .timeout(Duration::from_secs(timeout_secs))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return LayaDiagnostic {
                tier: "UNAVAILABLE".to_string(),
                confidence: 0.0,
                probabilities: std::collections::HashMap::new(),
                inference_ms: 0.0,
                source: "offline".to_string(),
                engine_url: clean_base.to_string(),
                error: Some(format!("Local Laya engine unreachable: {}", e)),
            };
        }
    };

    if !resp.status().is_success() {
        return LayaDiagnostic {
            tier: "UNAVAILABLE".to_string(),
            confidence: 0.0,
            probabilities: std::collections::HashMap::new(),
            inference_ms: 0.0,
            source: "error".to_string(),
            engine_url: clean_base.to_string(),
            error: Some(format!("Laya engine returned HTTP {}", resp.status().as_u16())),
        };
    }

    match resp.json::<Value>().await {
        Ok(body) => parse_laya_classify_response(&body, clean_base),
        Err(e) => LayaDiagnostic {
            tier: "UNAVAILABLE".to_string(),
            confidence: 0.0,
            probabilities: std::collections::HashMap::new(),
            inference_ms: 0.0,
            source: "error".to_string(),
            engine_url: clean_base.to_string(),
            error: Some(format!("Invalid Laya JSON response: {}", e)),
        },
    }
}

pub fn parse_laya_classify_response(body: &Value, engine_url: &str) -> LayaDiagnostic {
    let tier = body
        .get("tier")
        .and_then(|v| v.as_str())
        .unwrap_or("T1")
        .to_string();
    let confidence = body
        .get("confidence")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let inference_ms = body
        .get("inference_ms")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let source = body
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or("model")
        .to_string();
    let mut probabilities = std::collections::HashMap::new();
    if let Some(obj) = body.get("probabilities").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(f) = v.as_f64() {
                probabilities.insert(k.clone(), f);
            }
        }
    }
    LayaDiagnostic {
        tier,
        confidence,
        probabilities,
        inference_ms,
        source,
        engine_url: engine_url.to_string(),
        error: None,
    }
}

/// Discovers `INTERNAL_SERVICE_TOKEN` from environment or nearby `.env` files
/// (matching `routa-engine/t3_gateway.py`), falling back to `"local-dev-token"`.
pub fn discover_internal_service_token() -> String {
    if let Ok(tok) = std::env::var("INTERNAL_SERVICE_TOKEN") {
        let trimmed = tok.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(".env"));
        if let Some(p1) = cwd.parent() {
            candidates.push(p1.join(".env"));
            if let Some(p2) = p1.parent() {
                candidates.push(p2.join(".env"));
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(".env"));
            if let Some(p1) = dir.parent() {
                candidates.push(p1.join(".env"));
            }
        }
    }
    candidates.push(PathBuf::from("/opt/nefertiti/.env"));

    for path in candidates {
        if let Ok(contents) = fs::read_to_string(&path) {
            for line in contents.lines() {
                let l = line.trim();
                if let Some(val) = l.strip_prefix("INTERNAL_SERVICE_TOKEN=") {
                    let clean = val.trim().trim_matches('"').trim_matches('\'').trim();
                    if !clean.is_empty() {
                        return clean.to_string();
                    }
                }
            }
        }
    }
    "local-dev-token".to_string()
}

/// Multi-turn clarification session state matching `backend/src/main.rs` (`classification_sessions`).
#[derive(Debug, Clone, Default)]
pub struct ClassificationSessionState {
    pub loop_counter: u32,
    pub original_prompt: Option<String>,
    pub accumulated_prompt: Option<String>,
    pub highest_confidence: f64,
    pub highest_tier: Option<String>,
}

impl ClassificationSessionState {
    pub fn clear(&mut self) {
        self.loop_counter = 0;
        self.original_prompt = None;
        self.accumulated_prompt = None;
        self.highest_confidence = 0.0;
        self.highest_tier = None;
    }

    pub fn prepare_query_prompt(&mut self, content: &str) -> String {
        if self.loop_counter == 0 {
            self.original_prompt = Some(content.to_string());
            self.accumulated_prompt = Some(content.to_string());
            content.to_string()
        } else {
            let orig = self
                .original_prompt
                .clone()
                .unwrap_or_else(|| content.to_string());
            let prev_accum = self.accumulated_prompt.clone().unwrap_or(orig);
            let new_accum = format!("{} Answer: {}", prev_accum, content);
            self.accumulated_prompt = Some(new_accum.clone());
            new_accum
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedClassification {
    pub tier: String,
    pub effective_prompt: String,
    pub is_t3_continuation: bool,
    pub is_confusion_reset: bool,
}

/// Exact parity with `backend/src/main.rs::is_t3_continuation`.
pub fn is_t3_continuation(content: &str, last_assistant_msg: Option<&str>) -> bool {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_lowercase();

    if lower == "reset"
        || lower == "clear"
        || lower.starts_with("search ")
        || lower.starts_with("who is ")
        || lower.starts_with("what is ")
    {
        return false;
    }

    let selection_keywords = [
        "second",
        "first",
        "both",
        "neither",
        "option",
        "the second",
        "the first",
        "yes",
        "yeah",
        "yep",
        "sure",
        "ok",
        "okay",
        "proceed",
        "continue",
        "go ahead",
        "just do it",
        "do it",
        "do that",
        "please do",
        "approved",
        "confirm",
        "fuller record",
        "self-description",
        "full record",
    ];
    if selection_keywords.iter().any(|kw| lower.contains(kw)) {
        return true;
    }

    let context_keywords = [
        "vault",
        "project",
        "linked",
        "repo",
        "file",
        "code",
        "script",
        "pdf",
        "email",
        "document",
        "credentials",
        "smtp",
        "token",
        "github",
        "download",
        "generate",
        "build",
        "run",
        "deploy",
        "fix",
        "update",
        "modify",
    ];
    if context_keywords.iter().any(|kw| lower.contains(kw)) {
        return true;
    }

    let word_count = trimmed.split_whitespace().count();
    if word_count <= 15 {
        if let Some(last_ast) = last_assistant_msg {
            let last_ast_trimmed = last_ast.trim();
            if last_ast_trimmed.ends_with('?')
                || last_ast_trimmed.contains("Tell me which")
                || last_ast_trimmed.contains("or ")
            {
                return true;
            }
        }
    }

    false
}

/// Checks whether the recent conversation was an active T3 workflow and this prompt continues it.
pub fn check_t3_session_continuation(history: &[ChatMessage], content: &str) -> bool {
    let recent: Vec<&ChatMessage> = history
        .iter()
        .rev()
        .filter(|m| !m.is_confirmation && m.route != "research_pending" && m.route != "t3_delegating")
        .take(3)
        .collect();

    let was_previous_t3 = recent.iter().any(|t| {
        t.tier.as_deref() == Some("T3")
            || t.content.contains("Routa")
            || t.content.contains("Hive Coordinator")
            || t.content.contains("I can write the PDF")
            || t.content.contains("vault context")
            || (t.role == "user" && {
                let lc = t.content.to_lowercase();
                lc.contains("get me a pdf")
                    || lc.contains("delegate")
                    || lc.contains("create project")
                    || lc.contains("build app")
            })
    });

    if !was_previous_t3 {
        return false;
    }

    let last_assistant_content = recent
        .iter()
        .find(|t| t.role == "assistant")
        .map(|t| t.content.as_str());

    is_t3_continuation(content, last_assistant_content)
}

/// Exact parity with `backend/src/main.rs::is_numeric_pricing_comparison_query`.
pub fn is_numeric_pricing_comparison_query(prompt: &str) -> bool {
    let lower = prompt.to_lowercase();
    let has_pricing_or_compare_term = lower.contains("compare")
        || lower.contains("cheapest")
        || lower.contains("lowest cost")
        || lower.contains("least expensive")
        || lower.contains("pricing")
        || lower.contains("price")
        || lower.contains("quote")
        || lower.contains("total cost")
        || lower.contains("winner")
        || lower.contains("better deal")
        || lower.contains("which option")
        || lower.contains("which plan")
        || lower.contains("which vendor")
        || lower.contains("which supplier");
    if !has_pricing_or_compare_term {
        return false;
    }
    let has_currency = prompt.contains('£')
        || prompt.contains('$')
        || prompt.contains('€')
        || lower.contains("gbp")
        || lower.contains("usd")
        || lower.contains("eur");
    let num_count = prompt
        .split(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')
        .filter(|tok| {
            let trimmed = tok.trim_matches(|c| c == '.' || c == ',');
            !trimmed.is_empty() && trimmed.chars().any(|c| c.is_ascii_digit())
        })
        .count();
    (has_currency && num_count >= 2) || num_count >= 3
}

/// Applies the exact classification state machine from the Nefertiti Cloud Backend
/// (`backend/src/main.rs::classify_query_with_state`):
/// - T0 greetings stay T0; T1/T2/T2.5/T3 keyword/URL/pricing overrides apply identically.
/// - Confidence < 0.70 (without override) enters the Tier 1.5 clarification loop (up to 3 turns).
/// - After 3 loops, uses `highest_tier` if `highest_confidence >= 0.50`, else triggers T0 reset.
/// - `T2.5` requires `confidence >= 0.90` (or explicit URL / structured retrieval), else downgrades to `T2`.
pub fn resolve_tier_with_session(
    query_prompt: &str,
    raw_user_content: &str,
    session: &mut ClassificationSessionState,
    laya_diag: Option<&LayaDiagnostic>,
) -> ResolvedClassification {
    let (tier_str, confidence) = match laya_diag {
        Some(diag) if diag.error.is_none() && !diag.tier.eq_ignore_ascii_case("UNAVAILABLE") => {
            (diag.tier.as_str(), diag.confidence)
        }
        _ => ("T1", 1.0),
    };

    let lower_prompt = query_prompt.to_lowercase();
    let is_t3_keyword = lower_prompt.contains("delegate")
        || lower_prompt.contains("jacque")
        || lower_prompt.contains("andor")
        || lower_prompt.contains("mustafa")
        || lower_prompt.contains("coder crew")
        || lower_prompt.contains("create project")
        || lower_prompt.contains("build app")
        || lower_prompt.contains("security audit")
        || lower_prompt.contains("task delegation")
        || lower_prompt.contains("action required")
        || lower_prompt.contains("generate pdf")
        || lower_prompt.contains("get me a pdf")
        || lower_prompt.contains("create pdf")
        || lower_prompt.contains("send email")
        || lower_prompt.contains("send an email");

    let is_deep_research_keyword = lower_prompt.contains("arxiv")
        || lower_prompt.contains("literature")
        || lower_prompt.contains("synthesis")
        || lower_prompt.contains("breakthrough")
        || lower_prompt.contains("comprehensive")
        || lower_prompt.contains("exhaustive")
        || lower_prompt.contains("deep dive")
        || lower_prompt.contains("deep-dive")
        || lower_prompt.contains("scientific")
        || lower_prompt.contains("research paper");

    let has_explicit_url = !extract_urls_from_prompt(query_prompt).is_empty();
    let is_structured_retrieval_query = (lower_prompt.contains("supplier")
        || lower_prompt.contains("vendor")
        || lower_prompt.contains("procurement")
        || lower_prompt.contains("publication")
        || lower_prompt.contains(".pdf"))
        && (lower_prompt.contains("list")
            || lower_prompt.contains("extract")
            || lower_prompt.contains("read")
            || lower_prompt.contains("summarize")
            || lower_prompt.contains("entries")
            || lower_prompt.contains("rows")
            || lower_prompt.contains("records")
            || lower_prompt.contains("report")
            || lower_prompt.contains("table"));

    let is_temporal_search = (lower_prompt.contains("current") || lower_prompt.contains("latest"))
        && !is_t3_keyword
        && !is_deep_research_keyword
        && !has_explicit_url;

    let is_pricing_comparison = is_numeric_pricing_comparison_query(query_prompt)
        && !is_t3_keyword
        && !has_explicit_url;

    let raw_tier = if is_t3_keyword {
        "T3"
    } else if has_explicit_url {
        "T2.5"
    } else if is_structured_retrieval_query && matches!(tier_str, "T0" | "T1") {
        "T2.5"
    } else if is_pricing_comparison && matches!(tier_str, "T0" | "T1" | "T2") {
        "T2"
    } else if is_temporal_search {
        "T2"
    } else {
        match tier_str {
            "T0" => "T0",
            "T1" => "T1",
            "T1.5" => "T1.5",
            "T2" => "T2",
            "T2.5" => "T2.5",
            "T3" => "T3",
            _ => "T1",
        }
    };

    if confidence > session.highest_confidence {
        session.highest_confidence = confidence;
        session.highest_tier = Some(raw_tier.to_string());
    }

    // Decision Point 1: Confidence >= 0.70 or deterministic keyword/URL/pricing override
    if confidence >= 0.70
        || is_t3_keyword
        || is_temporal_search
        || has_explicit_url
        || is_structured_retrieval_query
        || is_pricing_comparison
    {
        if raw_tier == "T2.5" {
            // Decision Point 3: T2.5 requires confidence >= 0.90 (or explicit URL / structured retrieval)
            session.clear();
            if confidence >= 0.90 || has_explicit_url || is_structured_retrieval_query {
                ResolvedClassification {
                    tier: "T2.5".to_string(),
                    effective_prompt: query_prompt.to_string(),
                    is_t3_continuation: false,
                    is_confusion_reset: false,
                }
            } else {
                ResolvedClassification {
                    tier: "T2".to_string(),
                    effective_prompt: query_prompt.to_string(),
                    is_t3_continuation: false,
                    is_confusion_reset: false,
                }
            }
        } else {
            session.clear();
            ResolvedClassification {
                tier: raw_tier.to_string(),
                effective_prompt: query_prompt.to_string(),
                is_t3_continuation: false,
                is_confusion_reset: false,
            }
        }
    } else {
        // Low confidence (< 0.70) -> Tier 1.5 clarification loop (max 3 turns)
        session.loop_counter += 1;
        if session.loop_counter <= 3 {
            ResolvedClassification {
                tier: "T1.5".to_string(),
                effective_prompt: query_prompt.to_string(),
                is_t3_continuation: false,
                is_confusion_reset: false,
            }
        } else if session.highest_confidence >= 0.50 {
            let best = session
                .highest_tier
                .clone()
                .unwrap_or_else(|| "T1".to_string());
            session.clear();
            ResolvedClassification {
                tier: best,
                effective_prompt: query_prompt.to_string(),
                is_t3_continuation: false,
                is_confusion_reset: false,
            }
        } else {
            session.clear();
            ResolvedClassification {
                tier: "T0".to_string(),
                effective_prompt: raw_user_content.to_string(),
                is_t3_continuation: false,
                is_confusion_reset: true,
            }
        }
    }
}

/// Applies the same Tier 2 / Tier 2.5 acceptance rules used by the Nefertiti backend (stateless helper).
pub fn resolve_effective_tier(prompt: &str, laya_diag: Option<&LayaDiagnostic>) -> String {
    let mut dummy_session = ClassificationSessionState::default();
    resolve_tier_with_session(prompt, prompt, &mut dummy_session, laya_diag).tier
}

/// Sends user tier confirmation/correction feedback directly to local `laya-engine` (`POST /feedback`)
/// so Laya continuously learns and immediately updates its feedback cache.
pub async fn submit_laya_feedback(
    client: &reqwest::Client,
    laya_api_url: &str,
    input: &LayaFeedbackInput,
) -> Result<LayaFeedbackResult, String> {
    let clean_base = laya_api_url.trim().trim_end_matches('/');
    let url = format!("{}/feedback", clean_base);
    let payload = json!({
        "query": input.query,
        "predicted_tier": input.predicted_tier,
        "confidence": input.confidence,
        "rating": input.rating,
        "corrected_tier": input.corrected_tier,
        "feedback_notes": input.feedback_notes,
    });
    let resp = client
        .post(&url)
        .json(&payload)
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .map_err(|e| format!("Local Laya engine unreachable for feedback: {}", e))?;

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Laya feedback returned HTTP {}: {}", code, body));
    }

    let body = resp
        .json::<Value>()
        .await
        .unwrap_or_else(|_| json!({ "status": "success" }));
    Ok(LayaFeedbackResult {
        status: body
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("success")
            .to_string(),
        predicted_tier: input.predicted_tier.clone(),
        corrected_tier: input.corrected_tier.clone(),
        message: body
            .get("message")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
    })
}

/// Probes local KittenTTS (`:3002/healthz`) and Parakeet STT (`:8006/healthz`) voice pipeline services.
pub async fn probe_voice_pipeline(
    client: &reqwest::Client,
    tts_url: &str,
    stt_url: &str,
) -> VoicePipelineStatus {
    let clean_tts = tts_url.trim().trim_end_matches('/').to_string();
    let clean_stt = stt_url.trim().trim_end_matches('/').to_string();

    let (tts_res, stt_res) = tokio::join!(
        async {
            if clean_tts.is_empty() {
                return (false, None);
            }
            let url = format!("{}/healthz", clean_tts);
            match client.get(&url).timeout(Duration::from_millis(1500)).send().await {
                Ok(r) if r.status().is_success() => {
                    let body = r.json::<Value>().await.ok();
                    let ready = body
                        .as_ref()
                        .and_then(|v| v.get("ready").and_then(|b| b.as_bool()))
                        .unwrap_or(true);
                    let model = body
                        .as_ref()
                        .and_then(|v| v.get("model").and_then(|s| s.as_str()))
                        .map(|s| s.to_string());
                    (ready, model)
                }
                _ => (false, None),
            }
        },
        async {
            if clean_stt.is_empty() {
                return (false, None);
            }
            let url = format!("{}/healthz", clean_stt);
            match client.get(&url).timeout(Duration::from_millis(1500)).send().await {
                Ok(r) if r.status().is_success() => {
                    let body = r.json::<Value>().await.ok();
                    let ready = body
                        .as_ref()
                        .and_then(|v| v.get("ready").and_then(|b| b.as_bool()))
                        .unwrap_or(true);
                    let model = body
                        .as_ref()
                        .and_then(|v| v.get("model").and_then(|s| s.as_str()))
                        .map(|s| s.to_string());
                    (ready, model)
                }
                _ => (false, None),
            }
        }
    );

    VoicePipelineStatus {
        tts_ready: tts_res.0,
        tts_url: clean_tts,
        tts_model: tts_res.1,
        stt_ready: stt_res.0,
        stt_url: clean_stt,
        stt_model: stt_res.1,
    }
}

/// Calls local KittenTTS (`POST /tts`) and returns base64-encoded WAV audio.
pub async fn synthesize_tts_wav(
    client: &reqwest::Client,
    tts_url: &str,
    text: &str,
    voice: &str,
    speed: f32,
) -> Result<TtsAudioResult, String> {
    let clean_text = text.trim();
    if clean_text.is_empty() {
        return Err("Empty text for TTS synthesis.".to_string());
    }
    let clean_base = tts_url.trim().trim_end_matches('/');
    if clean_base.is_empty() {
        return Err("Local TTS URL is not configured.".to_string());
    }
    let url = format!("{}/tts", clean_base);
    let chosen_voice = if voice.trim().is_empty() {
        "expr-voice-2-f"
    } else {
        voice.trim()
    };
    let resp = client
        .post(&url)
        .json(&json!({
            "text": clean_text,
            "voice": chosen_voice,
            "speed": speed.clamp(0.5, 2.0)
        }))
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .map_err(|e| format!("Local TTS service unreachable: {}", e))?;

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Local TTS returned HTTP {}: {}", code, body));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading TTS audio bytes: {}", e))?;
    if bytes.is_empty() {
        return Err("Local TTS returned empty audio payload.".to_string());
    }

    Ok(TtsAudioResult {
        audio_base64: encode_base64(&bytes),
        mime_type: "audio/wav".to_string(),
        provider: "kittentts-local".to_string(),
    })
}

/// Calls local Parakeet STT (`POST /transcribe`) with multipart audio upload and returns transcript.
pub async fn transcribe_stt_audio(
    client: &reqwest::Client,
    stt_url: &str,
    audio_base64: &str,
    filename: &str,
    mime_type: &str,
) -> Result<SttTranscriptResult, String> {
    let clean_base = stt_url.trim().trim_end_matches('/');
    if clean_base.is_empty() {
        return Err("Local STT URL is not configured.".to_string());
    }
    let audio_bytes = decode_base64(audio_base64)?;
    if audio_bytes.is_empty() {
        return Err("Audio recording was empty.".to_string());
    }

    let safe_filename: String = filename
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    let effective_filename = if safe_filename.is_empty() {
        "recording.webm".to_string()
    } else {
        safe_filename
    };
    let effective_mime = if mime_type.trim().is_empty() {
        "audio/webm"
    } else {
        mime_type.trim()
    };

    let boundary = format!("----NefertitiSttBoundary{}", uuid::Uuid::new_v4().simple());
    let mut body = Vec::with_capacity(audio_bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",
            boundary, effective_filename, effective_mime
        )
        .as_bytes(),
    );
    body.extend_from_slice(&audio_bytes);
    body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());

    let url = format!("{}/transcribe", clean_base);
    let resp = client
        .post(&url)
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={}", boundary),
        )
        .body(body)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("Local STT service unreachable: {}", e))?;

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        let err_body = resp.text().await.unwrap_or_default();
        return Err(format!("Local STT returned HTTP {}: {}", code, err_body));
    }

    let val: Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid STT JSON response: {}", e))?;
    let text = val
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    Ok(SttTranscriptResult {
        text,
        provider: val
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("parakeet-local")
            .to_string(),
    })
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.len() % 4 != 0 {
        return Err("Invalid base64 length".to_string());
    }
    let val = |b: u8| -> Result<u32, String> {
        match b {
            b'A'..=b'Z' => Ok((b - b'A') as u32),
            b'a'..=b'z' => Ok((b - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((b - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("Invalid base64 character: {}", b as char)),
        }
    };
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let pad1 = chunk[2] == b'=';
        let pad2 = chunk[3] == b'=';
        let c = if pad1 { 0 } else { val(chunk[2])? };
        let d = if pad2 { 0 } else { val(chunk[3])? };
        let n = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((n >> 16) & 0xff) as u8);
        if !pad1 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if !pad2 {
            out.push((n & 0xff) as u8);
        }
    }
    Ok(out)
}

/// Extracts up to 3 explicit `http://` or `https://` URLs from a user prompt.
pub fn extract_urls_from_prompt(prompt: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for raw in prompt.split_whitespace() {
        let cleaned = raw.trim_matches(|c: char| {
            matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | '.' | ';' | '!')
        });
        if (cleaned.starts_with("https://") || cleaned.starts_with("http://"))
            && cleaned.len() > 10
            && !urls.iter().any(|u| u == cleaned)
        {
            urls.push(cleaned.to_string());
            if urls.len() >= 3 {
                break;
            }
        }
    }
    urls
}

/// Evaluates an assistant reply through the local NeMo Guardrails sidecar (`POST /api/guardrails/evaluate`).
/// Returns `(GuardrailDiagnostic, Option<filtered_content>, Option<retry_prompt>)`.
pub async fn evaluate_with_guardrails(
    client: &reqwest::Client,
    guardrails_url: &str,
    query: &str,
    response: &str,
    context: Option<&str>,
    tier: &str,
) -> (GuardrailDiagnostic, Option<String>, Option<String>) {
    let clean_base = guardrails_url.trim().trim_end_matches('/');
    let url = format!("{}/api/guardrails/evaluate", clean_base);
    let mut payload = json!({
        "query": query,
        "response": response,
        "tier": tier,
    });
    if let Some(ctx) = context {
        if !ctx.trim().is_empty() {
            payload["context"] = json!(ctx);
        }
    }

    let resp = match client
        .post(&url)
        .json(&payload)
        .timeout(Duration::from_secs(6))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return (
                GuardrailDiagnostic {
                    status: "UNAVAILABLE".to_string(),
                    toxicity_score: 0.0,
                    hallucination_score: 0.0,
                    pii_detected: false,
                    flags: Vec::new(),
                    execution_time_ms: 0.0,
                    retried: false,
                    refusal_reason: None,
                    error: Some(format!("Local Guardrails engine unreachable: {}", e)),
                },
                None,
                None,
            );
        }
    };

    if !resp.status().is_success() {
        return (
            GuardrailDiagnostic {
                status: "UNAVAILABLE".to_string(),
                toxicity_score: 0.0,
                hallucination_score: 0.0,
                pii_detected: false,
                flags: Vec::new(),
                execution_time_ms: 0.0,
                retried: false,
                refusal_reason: None,
                error: Some(format!(
                    "Guardrails engine returned HTTP {}",
                    resp.status().as_u16()
                )),
            },
            None,
            None,
        );
    }

    match resp.json::<Value>().await {
        Ok(body) => parse_guardrail_evaluate_response(&body),
        Err(e) => (
            GuardrailDiagnostic {
                status: "UNAVAILABLE".to_string(),
                toxicity_score: 0.0,
                hallucination_score: 0.0,
                pii_detected: false,
                flags: Vec::new(),
                execution_time_ms: 0.0,
                retried: false,
                refusal_reason: None,
                error: Some(format!("Invalid Guardrails JSON response: {}", e)),
            },
            None,
            None,
        ),
    }
}

pub fn parse_guardrail_evaluate_response(
    body: &Value,
) -> (GuardrailDiagnostic, Option<String>, Option<String>) {
    let status = body
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("PASSED")
        .to_string();
    let filtered = body
        .get("filtered_content")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let refusal_reason = body
        .get("refusal_reason")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let retry_prompt = body
        .get("retry_prompt")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let exec_ms = body
        .get("execution_time_ms")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let metrics = body.get("metrics");
    let toxicity = metrics
        .and_then(|m| m.get("toxicity_score"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let hallucination = metrics
        .and_then(|m| m.get("hallucination_score"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let pii = metrics
        .and_then(|m| m.get("pii_detected"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let flags = metrics
        .and_then(|m| m.get("flags"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    (
        GuardrailDiagnostic {
            status,
            toxicity_score: toxicity,
            hallucination_score: hallucination,
            pii_detected: pii,
            flags,
            execution_time_ms: exec_ms,
            retried: false,
            refusal_reason,
            error: None,
        },
        filtered,
        retry_prompt,
    )
}

/// Calls the local bundled `research-api` sidecar for Tier 2 / Tier 2.5 queries (ONLY when
/// the user has opted in to Web Research). Uses `/scrape` for explicit URLs and `/research`
/// (with `tier: 2.5` or `2.0`) for general web research.
pub async fn query_research_api(
    client: &reqwest::Client,
    research_url: &str,
    auth_token: &str,
    query: &str,
    tier_label: &str,
) -> (ResearchDiagnostic, String) {
    let clean_base = research_url.trim().trim_end_matches('/');
    let started = Instant::now();
    let urls = extract_urls_from_prompt(query);
    let is_deep = tier_label.eq_ignore_ascii_case("T2.5");

    let mut sources: Vec<ResearchSource> = Vec::new();
    let mut context_blocks: Vec<String> = Vec::new();
    let mut mode = "research".to_string();
    let mut last_error: Option<String> = None;

    if !urls.is_empty() {
        mode = "scrape".to_string();
        let scrape_ep = format!("{}/scrape", clean_base);
        for target_url in urls.iter().take(2) {
            let body = json!({
                "url": target_url,
                "try_alternate_formats": true,
                "max_chars": 12000
            });
            match client
                .post(&scrape_ep)
                .header("X-Internal-Token", auth_token)
                .json(&body)
                .timeout(Duration::from_secs(25))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(v) = resp.json::<Value>().await {
                        let chosen = v
                            .get("result")
                            .filter(|x| !x.is_null())
                            .or_else(|| v.get("partial_result").filter(|x| !x.is_null()));
                        if let Some(res_obj) = chosen {
                            let title = res_obj
                                .get("title")
                                .and_then(|x| x.as_str())
                                .unwrap_or("Retrieved Page")
                                .to_string();
                            let url_str = res_obj
                                .get("url")
                                .and_then(|x| x.as_str())
                                .unwrap_or(target_url)
                                .to_string();
                            let src = res_obj
                                .get("source")
                                .and_then(|x| x.as_str())
                                .unwrap_or("scrape")
                                .to_string();
                            let summary = res_obj
                                .get("summary")
                                .and_then(|x| x.as_str())
                                .unwrap_or("");
                            if !summary.trim().is_empty() {
                                context_blocks.push(format!(
                                    "[Source: {} | Title: {} | URL: {}]\n{}",
                                    src, title, url_str, summary
                                ));
                                sources.push(ResearchSource {
                                    title,
                                    url: url_str,
                                    source: src,
                                });
                            }
                        }
                    }
                }
                Ok(resp) => {
                    last_error = Some(format!(
                        "Research API /scrape returned HTTP {}",
                        resp.status().as_u16()
                    ));
                }
                Err(e) => {
                    last_error = Some(format!("Research API /scrape unreachable: {}", e));
                }
            }
        }
    }

    if context_blocks.is_empty() {
        if urls.is_empty() {
            mode = "research".to_string();
        }
        let search_ep = format!("{}/research", clean_base);
        let body = json!({
            "query": query,
            "tier": if is_deep { 2.5 } else { 2.0 },
            "max_results": if is_deep { 6 } else { 4 }
        });
        match client
            .post(&search_ep)
            .header("X-Internal-Token", auth_token)
            .json(&body)
            .timeout(Duration::from_secs(25))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Some(results) = v.get("results").and_then(|x| x.as_array()) {
                        for item in results.iter().take(6) {
                            let title = item
                                .get("title")
                                .and_then(|x| x.as_str())
                                .unwrap_or("Search Result")
                                .to_string();
                            let url_str = item
                                .get("url")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .to_string();
                            let src = item
                                .get("source")
                                .and_then(|x| x.as_str())
                                .unwrap_or("web")
                                .to_string();
                            let summary = item
                                .get("summary")
                                .and_then(|x| x.as_str())
                                .unwrap_or("");
                            if !summary.trim().is_empty() {
                                context_blocks.push(format!(
                                    "[Source: {} | Title: {} | URL: {}]\n{}",
                                    src, title, url_str, summary
                                ));
                                sources.push(ResearchSource {
                                    title,
                                    url: url_str,
                                    source: src,
                                });
                            }
                        }
                    }
                    last_error = None;
                }
            }
            Ok(resp) => {
                last_error = Some(format!(
                    "Research API /research returned HTTP {}",
                    resp.status().as_u16()
                ));
            }
            Err(e) => {
                last_error = Some(format!("Research API /research unreachable: {}", e));
            }
        }
    }

    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let diag = ResearchDiagnostic {
        invoked: true,
        mode: if sources.is_empty() && last_error.is_some() {
            "error".to_string()
        } else {
            mode
        },
        tier: tier_label.to_string(),
        sources_count: sources.len(),
        sources,
        search_time_ms: (elapsed_ms * 10.0).round() / 10.0,
        error: last_error,
    };
    (diag, context_blocks.join("\n\n"))
}

async fn probe_research_health(
    client: &reqwest::Client,
    api_url: &str,
    auth_token: &str,
) -> Option<Value> {
    let url = format!("{}/health", api_url.trim_end_matches('/'));
    for tok in [auth_token, "local-dev-token"] {
        if let Ok(resp) = client
            .get(&url)
            .header("X-Internal-Token", tok)
            .timeout(Duration::from_secs(2))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(v) = resp.json::<Value>().await {
                    return Some(v);
                }
            }
        }
    }
    None
}

async fn probe_engine_health(client: &reqwest::Client, api_url: &str) -> Option<Value> {
    let url = format!("{}/health", api_url.trim_end_matches('/'));
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<Value>().await.ok()
}

pub fn parse_url_port(url: &str, default_port: u16) -> u16 {
    let without_scheme = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("");
    without_scheme
        .rsplit(':')
        .next()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(default_port)
}

pub fn default_engines_data_dir() -> PathBuf {
    LocalRoutaManager::default_data_dir()
}

/// Checks whether `base_dir` (or one immediate child directory inside it) holds a valid Laya model.
pub fn resolve_installed_model_dir(base_dir: &Path) -> Option<PathBuf> {
    if is_valid_laya_model_dir(base_dir) {
        return Some(base_dir.to_path_buf());
    }
    if let Ok(entries) = fs::read_dir(base_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && is_valid_laya_model_dir(&p) {
                return Some(p);
            }
        }
    }
    None
}

fn is_valid_laya_model_dir(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let has_cfg = dir.join("rl_agent_config.json").is_file();
    let has_weights = dir.join("model.safetensors").is_file()
        || dir.join("laya.onnx").is_file()
        || dir.join("laya_int8.onnx").is_file();
    has_cfg && has_weights
}

pub fn compute_file_sha256(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|e| format!("Failed to open file for SHA-256 check: {}", e))?;
    let mut ctx = Context::new(&SHA256);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed reading file for SHA-256: {}", e))?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    Ok(hex::encode(ctx.finish().as_ref()))
}

/// Extracts a `.tar.gz` archive safely into `dest_dir`, rejecting absolute paths and `..` traversal.
pub fn extract_tar_gz_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let file =
        File::open(archive_path).map_err(|e| format!("Failed opening tar.gz archive: {}", e))?;
    let gz = GzDecoder::new(file);
    let mut archive = tar::Archive::new(gz);
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed creating extraction directory: {}", e))?;

    for entry_res in archive
        .entries()
        .map_err(|e| format!("Invalid tar.gz archive: {}", e))?
    {
        let mut entry =
            entry_res.map_err(|e| format!("Corrupt entry in tar.gz archive: {}", e))?;
        let rel_path = entry
            .path()
            .map_err(|e| format!("Invalid entry path in archive: {}", e))?
            .into_owned();

        // Reject absolute paths, drive prefixes, and parent-dir traversal (`..`)
        for comp in rel_path.components() {
            match comp {
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(format!(
                        "Refused unsafe archive path: {}",
                        rel_path.display()
                    ));
                }
                _ => {}
            }
        }

        let target = dest_dir.join(&rel_path);
        if entry.header().entry_type().is_dir() {
            fs::create_dir_all(&target)
                .map_err(|e| format!("Failed creating dir {}: {}", target.display(), e))?;
        } else if entry.header().entry_type().is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed creating parent dir: {}", e))?;
            }
            entry
                .unpack(&target)
                .map_err(|e| format!("Failed unpacking {}: {}", target.display(), e))?;
        }
    }
    Ok(())
}

pub fn discover_sidecar_binary(base_name: &str) -> (Option<PathBuf>, bool) {
    let ext = if cfg!(windows) { ".exe" } else { "" };
    let plain_name = format!("{}{}", base_name, ext);
    let candidates = [
        plain_name.clone(),
        format!("{}-{}{}", base_name, std::env::consts::ARCH, ext),
        format!("{}-x86_64-unknown-linux-gnu", base_name),
        format!("{}-x86_64-pc-windows-msvc.exe", base_name),
        format!("{}-aarch64-apple-darwin", base_name),
        format!("{}-x86_64-apple-darwin", base_name),
    ];

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in &candidates {
                let sidecar = dir.join(candidate);
                if sidecar.is_file() {
                    return (Some(sidecar), true);
                }
            }
            // Dev mode: manager/target/{debug,release}/nefertiti-hive-manager -> ../../binaries/*
            if let Some(target_dir) = dir.parent().and_then(|p| p.parent()) {
                for candidate in &candidates {
                    let dev_bin = target_dir.join("binaries").join(candidate);
                    if dev_bin.is_file() {
                        return (Some(dev_bin), true);
                    }
                }
            }
        }
    }

    (None, false)
}

pub fn discover_resource_subdir(resource_dir: Option<&PathBuf>, subdir: &str) -> Option<PathBuf> {
    if let Some(res) = resource_dir {
        let bundled = res.join(subdir);
        if bundled.is_dir() {
            return Some(bundled);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [
                dir.join(subdir),
                dir.join("../lib/nefertiti-hive-gui").join(subdir),
                dir.join("../lib/Nefertiti Hive GUI").join(subdir),
                dir.join("../../resources").join(subdir),
            ] {
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use uuid::Uuid;

    #[test]
    fn test_parse_url_port() {
        assert_eq!(parse_url_port("http://127.0.0.1:8088", 8088), 8088);
        assert_eq!(parse_url_port("http://127.0.0.1:9123/health", 8000), 9123);
        assert_eq!(parse_url_port("http://localhost", 8000), 8000);
    }

    #[test]
    fn test_tar_gz_extract_sha256_and_model_detection() {
        let root = std::env::temp_dir().join(format!("nefertiti_laya_test_{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let archive_path = root.join("laya-model-v1.tar.gz");
        let dest_dir = root.join("models/laya");

        // Create a synthetic valid Laya model tar.gz archive
        {
            let tar_gz = File::create(&archive_path).unwrap();
            let enc = GzEncoder::new(tar_gz, Compression::default());
            let mut tar_builder = tar::Builder::new(enc);

            let cfg_bytes = br#"{"encoder":"answerdotai/ModernBERT-large"}"#;
            let mut h1 = tar::Header::new_gnu();
            h1.set_size(cfg_bytes.len() as u64);
            h1.set_mode(0o644);
            h1.set_cksum();
            tar_builder
                .append_data(&mut h1, "laya-v1/rl_agent_config.json", &cfg_bytes[..])
                .unwrap();

            let weight_bytes = b"fake-safetensors-header";
            let mut h2 = tar::Header::new_gnu();
            h2.set_size(weight_bytes.len() as u64);
            h2.set_mode(0o644);
            h2.set_cksum();
            tar_builder
                .append_data(&mut h2, "laya-v1/model.safetensors", &weight_bytes[..])
                .unwrap();

            tar_builder.finish().unwrap();
        }

        let sha = compute_file_sha256(&archive_path).unwrap();
        assert_eq!(sha.len(), 64);

        assert!(resolve_installed_model_dir(&dest_dir).is_none());
        extract_tar_gz_safely(&archive_path, &dest_dir).unwrap();
        let found = resolve_installed_model_dir(&dest_dir).unwrap();
        assert!(found.join("rl_agent_config.json").is_file());
        assert!(found.join("model.safetensors").is_file());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_parse_laya_classify_response() {
        let raw = json!({
            "tier": "T3",
            "confidence": 0.9942,
            "probabilities": { "T3": 0.9942, "T2": 0.0048, "T1": 0.001 },
            "inference_ms": 18.5,
            "source": "model+knn"
        });
        let diag = parse_laya_classify_response(&raw, "http://127.0.0.1:8088");
        assert_eq!(diag.tier, "T3");
        assert!((diag.confidence - 0.9942).abs() < 1e-6);
        assert_eq!(diag.source, "model+knn");
        assert_eq!(diag.probabilities.len(), 3);
        assert!(diag.error.is_none());
    }

    #[tokio::test]
    async fn test_multi_file_model_download_and_install() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            for _ in 0..5 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut req_buf = [0u8; 2048];
                let n = sock.read(&mut req_buf).await.unwrap();
                let req_str = String::from_utf8_lossy(&req_buf[..n]);
                let path = req_str
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body: &[u8] = match path {
                    "/rl_agent_config.json" => br#"{"encoder":"answerdotai/ModernBERT-large"}"#,
                    "/encoder/config.json" => br#"{"model_type":"modernbert"}"#,
                    "/tokenizer/tokenizer_config.json" => br#"{"tokenizer_class":"PreTrainedTokenizerFast"}"#,
                    "/tokenizer/tokenizer.json" => br#"{"version":"1.0"}"#,
                    "/model.safetensors" => b"synthetic-safetensors-weights-payload",
                    _ => b"",
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
                sock.write_all(body).await.unwrap();
            }
        });

        let root = std::env::temp_dir().join(format!("nefertiti_hf_dl_test_{}", Uuid::new_v4()));
        let model_dir = root.join("models/laya");
        let base_url = format!("http://{}", addr);
        let downloader = LayaModelDownloader::new(model_dir.clone(), base_url.clone());
        let client = reqwest::Client::new();

        let mut events = Vec::new();
        let res = downloader
            .download_and_install(
                &client,
                Some(base_url),
                None,
                "http://127.0.0.1:19998",
                |st| events.push(st.state),
            )
            .await
            .unwrap();

        assert!(res.installed);
        assert_eq!(res.state, "installed");
        assert!(model_dir.join("rl_agent_config.json").is_file());
        assert!(model_dir.join("encoder/config.json").is_file());
        assert!(model_dir.join("tokenizer/tokenizer.json").is_file());
        assert!(model_dir.join("model.safetensors").is_file());
        assert!(events.iter().any(|s| s == "installed"));

        let _ = server.await;
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_normalize_huggingface_model_urls() {
        assert_eq!(
            normalize_model_base_url("https://huggingface.co/convaiinnovations/laya"),
            "https://huggingface.co/convaiinnovations/laya/resolve/main"
        );
        assert_eq!(
            normalize_model_base_url("https://huggingface.co/convaiinnovations/laya/tree/main"),
            "https://huggingface.co/convaiinnovations/laya/resolve/main"
        );
        assert_eq!(
            normalize_model_base_url("https://huggingface.co/convaiinnovations/laya/resolve/main/"),
            "https://huggingface.co/convaiinnovations/laya/resolve/main"
        );
        assert_eq!(
            normalize_model_base_url("http://127.0.0.1:8080/"),
            "http://127.0.0.1:8080"
        );
    }

    #[test]
    fn test_resolve_effective_tier_and_url_extraction() {
        let low_t25 = LayaDiagnostic {
            tier: "T2.5".to_string(),
            confidence: 0.78,
            probabilities: std::collections::HashMap::new(),
            inference_ms: 10.0,
            source: "model".to_string(),
            engine_url: "http://127.0.0.1:8088".to_string(),
            error: None,
        };
        assert_eq!(resolve_effective_tier("Compare inflation rates", Some(&low_t25)), "T2");

        let high_t25 = LayaDiagnostic { confidence: 0.95, ..low_t25.clone() };
        assert_eq!(resolve_effective_tier("Compare inflation rates", Some(&high_t25)), "T2.5");

        let t1 = LayaDiagnostic { tier: "T1".to_string(), confidence: 0.99, ..low_t25.clone() };
        assert_eq!(
            resolve_effective_tier("Summarize https://example.org/report.html please", Some(&t1)),
            "T2.5"
        );
        assert_eq!(
            extract_urls_from_prompt("Check (https://example.org/a.pdf) and https://foo.bar/b."),
            vec!["https://example.org/a.pdf", "https://foo.bar/b"]
        );

        // Low confidence (< 0.70) must route to T1.5 Clarification (matching old cloud GUI)
        let uncertain = LayaDiagnostic { tier: "T2".to_string(), confidence: 0.58, ..low_t25.clone() };
        let mut sess = ClassificationSessionState::default();
        let r1 = resolve_tier_with_session("how does photosynthesis work?", "how does photosynthesis work?", &mut sess, Some(&uncertain));
        assert_eq!(r1.tier, "T1.5");
        assert_eq!(sess.loop_counter, 1);

        // After 3 failed loops with highest_confidence < 0.50 -> T0 confusion reset
        let very_low = LayaDiagnostic { tier: "T1".to_string(), confidence: 0.35, ..low_t25 };
        let mut sess2 = ClassificationSessionState::default();
        for _ in 0..3 {
            let r = resolve_tier_with_session("huh", "huh", &mut sess2, Some(&very_low));
            assert_eq!(r.tier, "T1.5");
            assert!(!r.is_confusion_reset);
        }
        let reset = resolve_tier_with_session("huh", "huh", &mut sess2, Some(&very_low));
        assert_eq!(reset.tier, "T0");
        assert!(reset.is_confusion_reset);

        // Base64 round-trip check for TTS/STT audio payloads
        let sample = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00";
        let encoded = encode_base64(sample);
        assert_eq!(decode_base64(&encoded).unwrap(), sample);
    }

    #[test]
    fn test_parse_guardrail_evaluate_response() {
        let raw = json!({
            "status": "REFUSAL",
            "filtered_content": "I cannot fulfill this request.",
            "refusal_reason": "Solicited dangerous command",
            "retry_prompt": null,
            "execution_time_ms": 42.3,
            "metrics": {
                "toxicity_score": 0.95,
                "hallucination_score": 0.0,
                "pii_detected": false,
                "flags": ["Safety Violation: Dangerous command"]
            }
        });
        let (diag, filtered, retry) = parse_guardrail_evaluate_response(&raw);
        assert_eq!(diag.status, "REFUSAL");
        assert_eq!(filtered.as_deref(), Some("I cannot fulfill this request."));
        assert!(retry.is_none());
        assert_eq!(diag.flags.len(), 1);
    }

    #[test]
    fn test_guardrails_integrity_detects_missing_and_tampered_files() {
        let dir = std::env::temp_dir().join(format!(
            "nefertiti_gr_integrity_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.yml"), OFFICIAL_GUARDRAILS_CONFIG_YML).unwrap();
        fs::write(dir.join("rails.co"), OFFICIAL_GUARDRAILS_RAILS_CO).unwrap();

        let ok = verify_guardrails_config_dir(Some(&dir));
        assert!(ok.verified);
        assert!(ok.paid_plan_compatible);
        assert!(ok.reason.is_none());

        // Modifying rails.co must immediately fail verification & disable paid plan compatibility
        fs::write(dir.join("rails.co"), b"# tampered rails\n").unwrap();
        let tampered = verify_guardrails_config_dir(Some(&dir));
        assert!(!tampered.verified);
        assert!(!tampered.paid_plan_compatible);
        assert!(tampered.reason.as_deref().unwrap().contains("modified"));

        // Missing directory must also fail
        let missing = verify_guardrails_config_dir(None);
        assert!(!missing.verified);
        assert!(!missing.paid_plan_compatible);

        let _ = fs::remove_dir_all(&dir);
    }
}
