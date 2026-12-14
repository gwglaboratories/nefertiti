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
    default_laya_model_release_url, EngineSidecarStatus, LayaDiagnostic, LayaModelStatus,
    LocalEnginesSnapshot,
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

pub struct LocalEnginesManager {
    guardrails_url: String,
    laya_url: String,
    data_dir: PathBuf,
    resource_dir: Option<PathBuf>,
    guardrails_child: Option<Child>,
    laya_child: Option<Child>,
    guardrails_mode: String,
    laya_mode: String,
    guardrails_ready: bool,
    laya_ready: bool,
    guardrails_detail: Option<String>,
    laya_detail: Option<String>,
    guardrails_error: Option<String>,
    laya_error: Option<String>,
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
        release_url: String,
        data_dir: PathBuf,
    ) -> Self {
        let model_dir = data_dir.join("models").join("laya");
        let downloader = Arc::new(LayaModelDownloader::new(model_dir, release_url));
        Self {
            guardrails_url: guardrails_url.trim_end_matches('/').to_string(),
            laya_url: laya_url.trim_end_matches('/').to_string(),
            data_dir,
            resource_dir: None,
            guardrails_child: None,
            laya_child: None,
            guardrails_mode: "stopped".to_string(),
            laya_mode: "stopped".to_string(),
            guardrails_ready: false,
            laya_ready: false,
            guardrails_detail: None,
            laya_detail: None,
            guardrails_error: None,
            laya_error: None,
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
        self.model_downloader.set_release_url(release_url);
    }

    pub fn laya_api_url(&self) -> String {
        self.laya_url.clone()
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
        if self.guardrails_mode == "bundled_sidecar" {
            self.guardrails_mode = "stopped".to_string();
            self.guardrails_ready = false;
        }
        if self.laya_mode == "bundled_sidecar" {
            self.laya_mode = "stopped".to_string();
            self.laya_ready = false;
        }
    }

    pub fn snapshot(&self) -> LocalEnginesSnapshot {
        let (g_bin, g_bundled) = discover_sidecar_binary("guardrails-engine");
        let (l_bin, l_bundled) = discover_sidecar_binary("laya-engine");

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
            laya_model: self.model_downloader.status(),
        }
    }

    /// Probes existing local instances or spawns bundled `guardrails-engine` and `laya-engine`
    /// sidecars strictly on `127.0.0.1` (100% offline by default).
    pub async fn ensure_ready(&mut self, client: &reqwest::Client) -> LocalEnginesSnapshot {
        self.ensure_guardrails_ready(client).await;
        self.ensure_laya_ready(client).await;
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
}
