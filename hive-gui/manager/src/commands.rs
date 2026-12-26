use crate::chat_router::{
    normalize_local_llm_url, probe_local_llm, route_chat_message_with_system, SYSTEM_T1,
    SYSTEM_T1_5, SYSTEM_T2_5_BACKGROUND, SYSTEM_T2_BACKGROUND, SYSTEM_T3_LOCAL,
};
use crate::engines_manager::{
    check_t3_session_continuation, classify_with_laya, default_engines_data_dir,
    evaluate_with_guardrails, extract_urls_from_prompt, probe_voice_pipeline, query_research_api,
    resolve_tier_with_session, submit_laya_feedback, synthesize_tts_wav, transcribe_stt_audio,
    ClassificationSessionState, LocalEnginesManager,
};
use crate::hive_bridge::{
    delegate_finding_to_hive, dispatch_card_to_fifo_queue, fetch_overview_from_hive, mark_synced,
    poll_fifo_job_status, request_anonymous_trial_key, send_final_result_email,
    sync_hosted_mcp_capabilities, synthesize_final_job_result, HiveBridgeState,
};
use crate::local_vault::LocalVault;
use crate::models::{
    AppSettings, ChatMessage, ChatReply, CloudJobUpdate, DelegateResult, FifoDispatchResult,
    GoalConfirmationRequest, HiveConnectionStatus, HostedMcpCapabilities, KanbanBoardSnapshot,
    KanbanCard, LayaFeedbackInput, LayaFeedbackResult, LayaModelStatus, LocalEnginesSnapshot,
    LocalFinding, LocalLlmStatus, NetworkSnapshot, PacketBatchResponse, PacketCaptureStatus,
    PostureReport, PqTunnelStatus, ResearchDiagnostic, RoutaStatus, SttTranscriptResult,
    SubscriptionKeyStatus, SystemResourceMetrics, TtsAudioResult, VaultEntryInput,
    VaultEntrySummary, VaultStatus, VoicePipelineStatus,
};
use crate::net_monitor::capture_network_snapshot;
use crate::packet_monitor::{PacketCaptureEngine, DEFAULT_PACKET_BUFFER_CAPACITY};
use crate::posture_scan::run_local_posture_scan;
use crate::resource_monitor::ResourceMonitor;
use crate::routa_manager::{build_goal_confirmation, LocalRoutaManager};
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::RwLock;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct ActiveCloudJob {
    pub job_id: String,
    pub card_id: String,
    pub card_title: String,
}

/// Tracks a multi-card planned goal so Chat & Email ONLY receive ONE synthesized final result
/// once the entirety of the job has completed (no per-task chatter), and automatically
/// progresses Backlog cards through the Hosted Cloud FIFO queue when Cloud Plan is active.
#[derive(Debug, Clone)]
pub struct TrackedGoal {
    pub goal_id: String,
    pub goal_summary: String,
    pub original_prompt: String,
    pub card_ids: Vec<String>,
    pub card_titles: HashMap<String, String>,
    pub dispatched_card_ids: HashSet<String>,
    pub completed_results: HashMap<String, String>,
    pub auto_dispatch_cloud: bool,
    pub final_delivered: bool,
    pub pending_chat_msg_id: Option<String>,
}

impl TrackedGoal {
    pub fn record_step_result(&mut self, card_id: &str, result: String) -> bool {
        if !self.card_ids.iter().any(|id| id == card_id) {
            return false;
        }
        self.dispatched_card_ids.insert(card_id.to_string());
        self.completed_results.insert(card_id.to_string(), result);
        !self.final_delivered
            && !self.card_ids.is_empty()
            && self
                .card_ids
                .iter()
                .all(|id| self.completed_results.contains_key(id))
    }

    pub fn next_pending_card_id(&self) -> Option<String> {
        if !self.auto_dispatch_cloud || self.final_delivered {
            return None;
        }
        self.card_ids
            .iter()
            .find(|id| {
                !self.completed_results.contains_key(*id)
                    && !self.dispatched_card_ids.contains(*id)
            })
            .cloned()
    }

    pub fn ordered_step_outputs(&self) -> Vec<(String, String)> {
        self.card_ids
            .iter()
            .filter_map(|id| {
                let body = self.completed_results.get(id)?;
                let title = self
                    .card_titles
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| "Task Step".to_string());
                Some((title, body.clone()))
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct PendingLocalT3Plan {
    pub plan_id: Option<String>,
    pub original_prompt: String,
    pub cards: Vec<serde_json::Value>,
    pub chat_proposal: String,
}

fn settings_file_path() -> PathBuf {
    LocalVault::default_path()
        .parent()
        .map(|p| p.join("settings.json"))
        .unwrap_or_else(|| PathBuf::from("settings.json"))
}

fn load_persisted_settings() -> AppSettings {
    let path = settings_file_path();
    let mut loaded = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<AppSettings>(&raw).ok())
        .unwrap_or_default();
    // Always boot strictly in Offline Mode until the user explicitly connects a Cloud Plan session.
    loaded.local_only_mode = true;
    loaded.paid_plan_enabled = false;
    if loaded.scan_interval_sec < 15 {
        loaded.scan_interval_sec = 15;
    }
    if loaded.local_llm_url.trim().is_empty() {
        loaded.local_llm_url = AppSettings::default().local_llm_url;
    }
    if loaded.local_llm_model.trim().is_empty() {
        loaded.local_llm_model = AppSettings::default().local_llm_model;
    }
    loaded
}

fn save_persisted_settings(settings: &AppSettings) {
    let path = settings_file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json_str) = serde_json::to_string_pretty(settings) {
        let _ = std::fs::write(&path, json_str);
    }
}

pub struct ManagerState {
    pub settings: RwLock<AppSettings>,
    pub hive: RwLock<HiveBridgeState>,
    pub last_network: RwLock<Option<NetworkSnapshot>>,
    pub last_posture: RwLock<Option<PostureReport>>,
    pub packet_engine: Arc<PacketCaptureEngine>,
    pub vault: RwLock<LocalVault>,
    pub routa: RwLock<LocalRoutaManager>,
    pub engines: RwLock<LocalEnginesManager>,
    pub resource_monitor: RwLock<ResourceMonitor>,
    pub chat_history: RwLock<Vec<ChatMessage>>,
    pub classification_session: RwLock<ClassificationSessionState>,
    pub pending_t3_plan: RwLock<Option<PendingLocalT3Plan>>,
    pub committed_goal_ids: RwLock<HashSet<String>>,
    pub tracked_goals: RwLock<HashMap<String, TrackedGoal>>,
    pub active_cloud_jobs: RwLock<HashMap<String, ActiveCloudJob>>,
    pub cloud_job_results: RwLock<HashMap<String, String>>,
    pub http_client: reqwest::Client,
    /// Dedicated loopback HTTP client with system/env proxy disabled so Windows VPN/proxy
    /// settings never intercept local `127.0.0.1` / `localhost` Ollama or sidecar traffic.
    pub local_http_client: reqwest::Client,
}

impl ManagerState {
    pub fn new() -> Self {
        let initial_settings = load_persisted_settings();
        let packet_engine = PacketCaptureEngine::new(
            DEFAULT_PACKET_BUFFER_CAPACITY,
            initial_settings.trusted_hosts.clone(),
        );
        let vault = LocalVault::new(LocalVault::default_path());
        let routa = LocalRoutaManager::new(
            initial_settings.local_routa_url.clone(),
            initial_settings.local_routa_binary.clone(),
            LocalRoutaManager::default_data_dir(),
        );
        let engines = LocalEnginesManager::new(
            initial_settings.local_guardrails_url.clone(),
            initial_settings.local_laya_url.clone(),
            initial_settings.local_research_url.clone(),
            initial_settings.laya_model_release_url.clone(),
            default_engines_data_dir(),
        );
        let local_http_client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            settings: RwLock::new(initial_settings),
            hive: RwLock::new(HiveBridgeState::new_local_only()),
            last_network: RwLock::new(None),
            last_posture: RwLock::new(None),
            packet_engine,
            vault: RwLock::new(vault),
            routa: RwLock::new(routa),
            engines: RwLock::new(engines),
            resource_monitor: RwLock::new(ResourceMonitor::new()),
            chat_history: RwLock::new(Vec::new()),
            classification_session: RwLock::new(ClassificationSessionState::default()),
            pending_t3_plan: RwLock::new(None),
            committed_goal_ids: RwLock::new(HashSet::new()),
            tracked_goals: RwLock::new(HashMap::new()),
            active_cloud_jobs: RwLock::new(HashMap::new()),
            cloud_job_results: RwLock::new(HashMap::new()),
            http_client: reqwest::Client::new(),
            local_http_client,
        }
    }

    pub fn chat_http_client(&self, settings: &AppSettings) -> &reqwest::Client {
        if settings.paid_plan_enabled && !settings.local_only_mode {
            &self.http_client
        } else {
            &self.local_http_client
        }
    }
}

pub type SharedManagerState = Arc<ManagerState>;

// ============================================================
// Security & Auditable Packet Monitor Commands
// ============================================================

#[tauri::command]
pub async fn get_network_snapshot(
    state: State<'_, SharedManagerState>,
) -> Result<NetworkSnapshot, String> {
    let trusted = state.settings.read().await.trusted_hosts.clone();
    let snap = tokio::task::spawn_blocking(move || capture_network_snapshot(&trusted))
        .await
        .map_err(|e| format!("Network snapshot worker failed: {}", e))?;
    state.packet_engine.update_process_index(&snap);
    *state.last_network.write().await = Some(snap.clone());
    Ok(snap)
}

#[tauri::command]
pub async fn run_posture_scan(
    state: State<'_, SharedManagerState>,
) -> Result<PostureReport, String> {
    let settings = state.settings.read().await.clone();
    let local_only_mode = state.hive.read().await.local_only_mode;
    let gr_integrity = state.engines.read().await.verify_guardrails_integrity();

    let (net, mut rep) = tokio::task::spawn_blocking(move || {
        let net = capture_network_snapshot(&settings.trusted_hosts);
        let rep = run_local_posture_scan(&settings.extra_scan_paths, &net);
        (net, rep)
    })
    .await
    .map_err(|e| format!("Posture scan worker failed: {}", e))?;

    // Merge live passive intrusion / unauthorized-access anomalies into Security Alerts
    let passive = state
        .packet_engine
        .detect_passive_anomalies(Some(&net), local_only_mode);
    for pf in passive {
        if !rep.findings.iter().any(|f| f.id == pf.id) {
            rep.posture_score = rep.posture_score.saturating_sub(10);
            rep.findings.push(pf);
        }
    }

    // Flag NeMo Guardrails tampering as a CRITICAL security alert
    if !gr_integrity.verified {
        rep.posture_score = rep.posture_score.saturating_sub(25);
        rep.findings.push(crate::models::LocalFinding {
            id: "local-guardrails-integrity-failed".to_string(),
            severity: "CRITICAL".to_string(),
            category: "guardrails-integrity".to_string(),
            title: "NeMo Guardrails Integrity Check Failed (Paid Plan Incompatible)".to_string(),
            description: gr_integrity.reason.unwrap_or_else(|| {
                "Bundled NeMo Guardrails files were removed or modified.".to_string()
            }),
            target: gr_integrity
                .config_dir
                .unwrap_or_else(|| "resources/guardrails-config".to_string()),
            recommendation: "Reinstall the official Nefertiti Hive package to restore unmodified NeMo Guardrails and Paid Plan compatibility.".to_string(),
            source: "local".to_string(),
            status: "open".to_string(),
            detected_at: chrono::Utc::now().to_rfc3339(),
            remediation_report: None,
        });
    }

    *state.last_network.write().await = Some(net);
    *state.last_posture.write().await = Some(rep.clone());
    Ok(rep)
}

#[tauri::command]
pub async fn get_passive_security_findings(
    state: State<'_, SharedManagerState>,
) -> Result<Vec<crate::models::LocalFinding>, String> {
    let local_only_mode = state.hive.read().await.local_only_mode;
    let last_net = state.last_network.read().await.clone();
    Ok(state
        .packet_engine
        .detect_passive_anomalies(last_net.as_ref(), local_only_mode))
}

#[tauri::command]
pub async fn get_packet_status(
    state: State<'_, SharedManagerState>,
) -> Result<PacketCaptureStatus, String> {
    Ok(state.packet_engine.status())
}

#[tauri::command]
pub async fn get_packets(
    state: State<'_, SharedManagerState>,
    since_seq: Option<u64>,
    limit: Option<usize>,
) -> Result<PacketBatchResponse, String> {
    let max = limit.unwrap_or(2000).clamp(1, 50_000);
    Ok(state.packet_engine.fetch_batch(since_seq, max))
}

#[tauri::command]
pub async fn set_packet_capture_paused(
    state: State<'_, SharedManagerState>,
    paused: bool,
) -> Result<PacketCaptureStatus, String> {
    Ok(state.packet_engine.set_paused(paused))
}

#[tauri::command]
pub async fn clear_packet_buffer(
    state: State<'_, SharedManagerState>,
) -> Result<PacketCaptureStatus, String> {
    Ok(state.packet_engine.clear())
}

#[tauri::command]
pub async fn export_packets_json(state: State<'_, SharedManagerState>) -> Result<String, String> {
    state.packet_engine.export_json()
}

#[tauri::command]
pub async fn export_packets_csv(state: State<'_, SharedManagerState>) -> Result<String, String> {
    Ok(state.packet_engine.export_csv())
}

#[tauri::command]
pub async fn export_audit_json(state: State<'_, SharedManagerState>) -> Result<String, String> {
    let posture = state.last_posture.read().await.clone();
    let network = state.last_network.read().await.clone();
    let hive = state.hive.read().await.status();
    let packet_status = state.packet_engine.status();
    let routa = state.routa.read().await.status();
    let engines = state.engines.read().await.snapshot();
    let vault = state.vault.read().await.status();
    let resources = state.resource_monitor.read().await.last_metrics();
    let payload = json!({
        "schema": "nefertiti-hive-gui-audit/v2",
        "exported_at": Utc::now().to_rfc3339(),
        "hive_bridge": hive,
        "routa_engine": routa,
        "local_engines": engines,
        "local_vault": vault,
        "system_resources": resources,
        "posture_report": posture,
        "network_snapshot": network,
        "packet_capture_status": packet_status,
    });
    serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("Failed to serialize audit JSON: {}", e))
}

// ============================================================
// System CPU/RAM Load Monitor & 95% Free 7-Day Trial Commands
// ============================================================

#[tauri::command]
pub async fn get_system_resources(
    state: State<'_, SharedManagerState>,
) -> Result<SystemResourceMetrics, String> {
    let paid = state.hive.read().await.paid_plan_enabled;
    let mut guard = state.resource_monitor.write().await;
    Ok(guard.sample(paid))
}

#[tauri::command]
pub async fn dismiss_trial_offer(
    state: State<'_, SharedManagerState>,
    permanent: Option<bool>,
) -> Result<(), String> {
    state
        .resource_monitor
        .write()
        .await
        .dismiss_trial_offer(permanent.unwrap_or(false));
    Ok(())
}

// ============================================================
// Local Encrypted Credential Vault & Pre-Built Subscription Key Container
// ============================================================

#[tauri::command]
pub async fn vault_status(state: State<'_, SharedManagerState>) -> Result<VaultStatus, String> {
    Ok(state.vault.read().await.status())
}

#[tauri::command]
pub async fn vault_unlock(
    state: State<'_, SharedManagerState>,
    master_password: String,
) -> Result<VaultStatus, String> {
    state.vault.write().await.unlock_or_init(&master_password)
}

#[tauri::command]
pub async fn vault_lock(state: State<'_, SharedManagerState>) -> Result<VaultStatus, String> {
    Ok(state.vault.write().await.lock())
}

#[tauri::command]
pub async fn vault_list(
    state: State<'_, SharedManagerState>,
) -> Result<Vec<VaultEntrySummary>, String> {
    state.vault.read().await.list_summaries()
}

#[tauri::command]
pub async fn vault_upsert(
    state: State<'_, SharedManagerState>,
    entry: VaultEntryInput,
) -> Result<VaultEntrySummary, String> {
    state.vault.write().await.upsert_entry(entry)
}

#[tauri::command]
pub async fn vault_reveal(
    state: State<'_, SharedManagerState>,
    id: String,
) -> Result<String, String> {
    state.vault.read().await.reveal_secret(&id)
}

#[tauri::command]
pub async fn vault_delete(
    state: State<'_, SharedManagerState>,
    id: String,
) -> Result<VaultStatus, String> {
    state.vault.write().await.delete_entry(&id)
}

#[tauri::command]
pub async fn vault_get_subscription_key_status(
    state: State<'_, SharedManagerState>,
) -> Result<SubscriptionKeyStatus, String> {
    Ok(state.vault.read().await.subscription_key_status())
}

#[tauri::command]
pub async fn vault_set_subscription_key(
    state: State<'_, SharedManagerState>,
    product_key: String,
) -> Result<SubscriptionKeyStatus, String> {
    state.vault.write().await.set_subscription_key(&product_key)
}

#[tauri::command]
pub async fn vault_clear_subscription_key(
    state: State<'_, SharedManagerState>,
) -> Result<SubscriptionKeyStatus, String> {
    state.vault.write().await.clear_subscription_key()
}

// ============================================================
// Local Routa & Kanban Board Commands (Hive GUI)
// ============================================================

#[tauri::command]
pub async fn routa_status(state: State<'_, SharedManagerState>) -> Result<RoutaStatus, String> {
    Ok(state.routa.read().await.status())
}

#[tauri::command]
pub async fn routa_start_or_connect(
    state: State<'_, SharedManagerState>,
) -> Result<RoutaStatus, String> {
    let mut guard = state.routa.write().await;
    Ok(guard.ensure_ready(&state.http_client).await)
}

#[tauri::command]
pub async fn routa_stop(state: State<'_, SharedManagerState>) -> Result<RoutaStatus, String> {
    let mut guard = state.routa.write().await;
    guard.stop_sidecar();
    Ok(guard.status())
}

// ============================================================
// Bundled Guardrails & Laya Sidecars + Opt-In Laya Model Downloader
// ============================================================

#[tauri::command]
pub async fn engines_status(
    state: State<'_, SharedManagerState>,
) -> Result<LocalEnginesSnapshot, String> {
    Ok(state.engines.read().await.snapshot())
}

#[tauri::command]
pub async fn engines_start_or_connect(
    state: State<'_, SharedManagerState>,
) -> Result<LocalEnginesSnapshot, String> {
    let mut guard = state.engines.write().await;
    Ok(guard.ensure_ready(&state.http_client).await)
}

#[tauri::command]
pub async fn engines_stop(
    state: State<'_, SharedManagerState>,
) -> Result<LocalEnginesSnapshot, String> {
    let mut guard = state.engines.write().await;
    guard.stop_all();
    Ok(guard.snapshot())
}

#[tauri::command]
pub async fn laya_model_status(
    state: State<'_, SharedManagerState>,
) -> Result<LayaModelStatus, String> {
    let downloader = state.engines.read().await.model_downloader.clone();
    Ok(downloader.status())
}

/// Starts an opt-in background download of the Laya neural model archive from GitHub Releases.
/// Emits live `engines:laya_model_progress` events so the UI shows real-time progress without blocking.
#[tauri::command]
pub async fn laya_model_start_download(
    app: AppHandle,
    state: State<'_, SharedManagerState>,
    release_url: Option<String>,
    expected_sha256: Option<String>,
) -> Result<LayaModelStatus, String> {
    let (downloader, laya_url) = {
        let guard = state.engines.read().await;
        (guard.model_downloader.clone(), guard.laya_api_url())
    };
    let current = downloader.status();
    if current.downloading {
        return Ok(current);
    }

    let settings = state.settings.read().await.clone();
    let effective_url = release_url
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let s = settings.laya_model_release_url.trim();
            if s.is_empty() {
                None
            } else {
                Some(s.to_string())
            }
        });
    let effective_sha = expected_sha256
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let s = settings.laya_model_sha256.trim();
            if s.is_empty() {
                None
            } else {
                Some(s.to_string())
            }
        });

    let client = state.http_client.clone();
    let state_arc = Arc::clone(state.inner());
    let dl_clone = Arc::clone(&downloader);
    let app_handle = app.clone();

    tokio::spawn(async move {
        let res = dl_clone
            .download_and_install(
                &client,
                effective_url,
                effective_sha,
                &laya_url,
                |progress| {
                    let _ = app_handle.emit("engines:laya_model_progress", &progress);
                },
            )
            .await;

        if res.is_ok() {
            // Re-probe local laya-engine health so the UI reflects neural model ready state
            let mut engines = state_arc.engines.write().await;
            let _ = engines.ensure_ready(&state_arc.http_client).await;
        }
    });

    Ok(downloader.status())
}

#[tauri::command]
pub async fn laya_model_cancel_download(
    state: State<'_, SharedManagerState>,
) -> Result<LayaModelStatus, String> {
    let downloader = state.engines.read().await.model_downloader.clone();
    downloader.request_cancel();
    Ok(downloader.status())
}

#[tauri::command]
pub async fn laya_model_import_archive(
    app: AppHandle,
    state: State<'_, SharedManagerState>,
    archive_path: String,
    expected_sha256: Option<String>,
) -> Result<LayaModelStatus, String> {
    let (downloader, laya_url) = {
        let guard = state.engines.read().await;
        (guard.model_downloader.clone(), guard.laya_api_url())
    };
    let status = downloader
        .import_local_archive(
            &state.http_client,
            &PathBuf::from(archive_path.trim()),
            expected_sha256.as_deref(),
            &laya_url,
        )
        .await?;
    let _ = app.emit("engines:laya_model_progress", &status);
    {
        let mut engines = state.engines.write().await;
        let _ = engines.ensure_ready(&state.http_client).await;
    }
    Ok(status)
}

#[tauri::command]
pub async fn kanban_get_board(
    state: State<'_, SharedManagerState>,
) -> Result<KanbanBoardSnapshot, String> {
    let mut snap = {
        let mut guard = state.routa.write().await;
        guard.get_board_snapshot(&state.http_client).await
    };

    // Overlay active cloud jobs & full cloud results so both local Routa and offline store
    // reflect live cloud execution state and full Markdown deliverables.
    let active_jobs = state.active_cloud_jobs.read().await;
    let saved_results = state.cloud_job_results.read().await;
    for card in &mut snap.cards {
        if let Some(job) = active_jobs.values().find(|j| j.card_id == card.id) {
            card.fifo_job_id = Some(job.job_id.clone());
            // Ensure actively running cloud cards always render in In Progress (`dev`)
            if card.column_id.eq_ignore_ascii_case("backlog")
                || card.column_id.eq_ignore_ascii_case("todo")
            {
                card.column_id = "dev".to_string();
            }
        }
        if let Some(full_result) = saved_results.get(&card.id) {
            card.comment = Some(full_result.clone());
        }
    }

    Ok(snap)
}

#[tauri::command]
pub async fn kanban_create_card(
    state: State<'_, SharedManagerState>,
    title: String,
    description: String,
    column_id: String,
    labels: Vec<String>,
) -> Result<KanbanCard, String> {
    let mut guard = state.routa.write().await;
    guard
        .create_card(&state.http_client, title, description, column_id, labels)
        .await
}

#[tauri::command]
pub async fn kanban_move_card(
    state: State<'_, SharedManagerState>,
    card_id: String,
    target_column_id: String,
    comment: Option<String>,
) -> Result<(), String> {
    let mut guard = state.routa.write().await;
    guard
        .move_card(&state.http_client, &card_id, &target_column_id, comment, None)
        .await
}

#[tauri::command]
pub async fn kanban_delete_card(
    state: State<'_, SharedManagerState>,
    card_id: String,
) -> Result<(), String> {
    {
        let mut goals = state.tracked_goals.write().await;
        for g in goals.values_mut() {
            g.card_ids.retain(|id| id != &card_id);
            g.card_titles.remove(&card_id);
            g.dispatched_card_ids.remove(&card_id);
            g.completed_results.remove(&card_id);
        }
    }
    let mut guard = state.routa.write().await;
    guard.delete_card(&state.http_client, &card_id).await
}

async fn is_cloud_plan_active(state: &SharedManagerState) -> bool {
    let guard = state.hive.read().await;
    guard.connected && guard.paid_plan_enabled && !guard.local_only_mode && guard.auth_token.is_some()
}

/// Dispatches a specific Kanban card to the Hosted Hive Mind FIFO Queue via ML-KEM-768 PQ tunnel,
/// moves it to In Progress (`dev`), and registers it in `active_cloud_jobs`.
async fn dispatch_card_to_cloud_inner(
    state: &SharedManagerState,
    card: &KanbanCard,
) -> Result<FifoDispatchResult, String> {
    let (connected, paid, mcp_connected, mcp_url, fifo_url, token, auth_mode, pq_session) = {
        let guard = state.hive.read().await;
        (
            guard.connected,
            guard.paid_plan_enabled,
            guard
                .mcp_capabilities
                .as_ref()
                .map(|c| c.connected)
                .unwrap_or(false),
            guard.effective_mcp_url(),
            guard.effective_fifo_url(),
            guard.auth_token.clone(),
            guard.auth_mode.clone(),
            guard.pq.active_session(),
        )
    };

    if !connected || !paid {
        return Err(
            "Hosted Hive Mind FIFO delegation requires a connected Paid Plan. Activate Paid Plan in the Cloud Plan tab."
                .to_string(),
        );
    }
    let tok = token.ok_or_else(|| "Missing Paid Plan Product Key or session token.".to_string())?;

    let result = dispatch_card_to_fifo_queue(
        &state.http_client,
        mcp_connected,
        &mcp_url,
        &fifo_url,
        &tok,
        &auth_mode,
        pq_session.as_ref(),
        card,
    )
    .await?;

    {
        let mut routa = state.routa.write().await;
        let _ = routa
            .move_card(
                &state.http_client,
                &card.id,
                "dev",
                Some(result.summary.clone()),
                result.fifo_job_id.clone(),
            )
            .await;
    }

    {
        let mut goals = state.tracked_goals.write().await;
        for g in goals.values_mut() {
            if g.card_ids.iter().any(|id| id == &card.id) {
                g.dispatched_card_ids.insert(card.id.clone());
            }
        }
    }

    if let Some(ref job_id) = result.fifo_job_id {
        state.active_cloud_jobs.write().await.insert(
            job_id.clone(),
            ActiveCloudJob {
                job_id: job_id.clone(),
                card_id: card.id.clone(),
                card_title: card.title.clone(),
            },
        );
    }

    Ok(result)
}

/// Commits a planned goal onto the Task Board (Backlog), tracks it for single-final-result
/// synthesis, and — whenever Cloud Plan is active — immediately dispatches Step 1 to the
/// Hosted Cloud FIFO queue and enables automatic FIFO progression for remaining steps.
async fn commit_goal_and_maybe_autostart(
    state: &SharedManagerState,
    goal: &GoalConfirmationRequest,
    pending_chat_msg_id: Option<String>,
) -> Result<(Vec<KanbanCard>, Option<FifoDispatchResult>, Option<String>), String> {
    // Prevent duplicate task creation if clicked twice or after switching tabs
    {
        let mut committed = state.committed_goal_ids.write().await;
        if !committed.insert(goal.goal_id.clone()) {
            return Err("This task plan was already added to your Task Board.".to_string());
        }
    }

    let created = {
        let mut guard = state.routa.write().await;
        guard.commit_confirmed_goal(&state.http_client, goal).await
    };

    let cards = match created {
        Ok(cards) => cards,
        Err(e) => {
            state.committed_goal_ids.write().await.remove(&goal.goal_id);
            return Err(e);
        }
    };

    let cloud_active = is_cloud_plan_active(state).await;

    // Register this planned goal so Chat & Email only receive ONE final result
    // when every card in the goal finishes, and auto-advance remaining cards in Cloud Mode.
    let card_ids: Vec<String> = cards.iter().map(|c| c.id.clone()).collect();
    let card_titles: HashMap<String, String> = cards
        .iter()
        .map(|c| (c.id.clone(), c.title.clone()))
        .collect();
    state.tracked_goals.write().await.insert(
        goal.goal_id.clone(),
        TrackedGoal {
            goal_id: goal.goal_id.clone(),
            goal_summary: goal.goal_summary.clone(),
            original_prompt: goal.original_prompt.clone(),
            card_ids,
            card_titles,
            dispatched_card_ids: HashSet::new(),
            completed_results: HashMap::new(),
            auto_dispatch_cloud: cloud_active,
            final_delivered: false,
            pending_chat_msg_id,
        },
    );

    let mut first_dispatch = None;
    let mut dispatch_err = None;
    if cloud_active {
        if let Some(first_card) = cards.first() {
            match dispatch_card_to_cloud_inner(state, first_card).await {
                Ok(res) => first_dispatch = Some(res),
                Err(err) => dispatch_err = Some(err),
            }
        }
    }

    Ok((cards, first_dispatch, dispatch_err))
}

#[tauri::command]
pub async fn kanban_commit_goal(
    state: State<'_, SharedManagerState>,
    goal: GoalConfirmationRequest,
) -> Result<Vec<KanbanCard>, String> {
    let (cards, first_dispatch, dispatch_err) =
        commit_goal_and_maybe_autostart(state.inner(), &goal, None).await?;

    // Clear the pending proposal on the stored chat message so switching tabs never re-shows it
    let status_note = if let Some(ref disp) = first_dispatch {
        format!(
            "Added {} tasks to your Task Board ({}) and automatically started **Step 1: {}** in Nefertiti Cloud{}. Remaining steps will run automatically in order, and I will post the final results here once everything finishes.",
            cards.len(),
            goal.goal_summary,
            disp.card_title,
            disp.fifo_job_id
                .as_ref()
                .map(|j| format!(" (`{}`)", j))
                .unwrap_or_default()
        )
    } else if let Some(ref err) = dispatch_err {
        format!(
            "Added {} tasks to your Task Board ({}), but could not auto-start Step 1 in Nefertiti Cloud ({}). You can retry from the Task Board.",
            cards.len(),
            goal.goal_summary,
            err
        )
    } else {
        format!(
            "Added {} tasks to your Task Board ({}). Once all steps finish in the cloud, I will post the final results here.",
            cards.len(),
            goal.goal_summary
        )
    };

    let mut hist = state.chat_history.write().await;
    for m in hist.iter_mut() {
        if m.goal_proposal
            .as_ref()
            .map(|p| p.goal_id == goal.goal_id)
            .unwrap_or(false)
        {
            m.goal_proposal = None;
            m.content = status_note.clone();
            if first_dispatch.is_some() {
                m.route = "cloud_goal_auto_started".to_string();
            }
        }
    }
    Ok(cards)
}

/// Pops the next card in the local Kanban Backlog (FIFO order) and dispatches it
/// to the Hosted Hive Mind FIFO Queue via the Post-Quantum ML-KEM-768 Tunnel (Paid Plan opt-in).
#[tauri::command]
pub async fn kanban_delegate_next_backlog_fifo(
    state: State<'_, SharedManagerState>,
) -> Result<FifoDispatchResult, String> {
    if !is_cloud_plan_active(state.inner()).await {
        return Err(
            "Hosted Hive Mind FIFO delegation requires a connected Paid Plan. Activate Paid Plan in the Cloud Plan tab."
                .to_string(),
        );
    }

    let next_card = {
        let mut routa = state.routa.write().await;
        routa
            .peek_next_backlog_card(&state.http_client)
            .await
            .ok_or_else(|| "No cards waiting in the Kanban Backlog.".to_string())?
    };

    dispatch_card_to_cloud_inner(state.inner(), &next_card).await
}

/// Polls all currently running cloud tasks against `/api/pq/fifo/status`, fetches encrypted
/// finished results (which are immediately purged from server RAM), saves them onto each card,
/// and moves finished cards from In Progress (`dev`) -> Done (`done`) (or `review` on error).
pub async fn poll_active_cloud_jobs_inner(state: &SharedManagerState) -> Vec<CloudJobUpdate> {
    let jobs: Vec<ActiveCloudJob> = {
        let map = state.active_cloud_jobs.read().await;
        if map.is_empty() {
            return Vec::new();
        }
        map.values().cloned().collect()
    };

    let settings = state.settings.read().await.clone();
    let (connected, paid, status_url, chat_url, email_url, token, auth_mode, pq_session) = {
        let guard = state.hive.read().await;
        (
            guard.connected,
            guard.paid_plan_enabled,
            guard.effective_fifo_status_url(),
            guard.effective_chat_url(&settings.hosted_llm_api_url),
            guard.effective_email_url(),
            guard.auth_token.clone(),
            guard.auth_mode.clone(),
            guard.pq.active_session(),
        )
    };

    if !connected || !paid {
        return Vec::new();
    }
    let Some(tok) = token else {
        return Vec::new();
    };

    let mut updates = Vec::new();
    for job in jobs {
        match poll_fifo_job_status(
            &state.http_client,
            &status_url,
            &tok,
            &auth_mode,
            pq_session.as_ref(),
            &job.job_id,
            &job.card_id,
            &job.card_title,
        )
        .await
        {
            Ok(mut upd) => match upd.status.as_str() {
                "completed" => {
                    let result_text = upd
                        .response
                        .clone()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "Completed in Nefertiti Cloud.".to_string());
                    state
                        .cloud_job_results
                        .write()
                        .await
                        .insert(job.card_id.clone(), result_text.clone());
                    {
                        let mut routa = state.routa.write().await;
                        let _ = routa
                            .move_card(
                                &state.http_client,
                                &job.card_id,
                                "done",
                                Some(result_text.clone()),
                                Some(job.job_id.clone()),
                            )
                            .await;
                    }

                    // Check whether this card belongs to a multi-step planned goal.
                    // Intermediate cards ONLY update the Task Board and automatically trigger the
                    // next FIFO card in the goal; Chat & Email receive ONLY the single final result
                    // once the ENTIRE job is completed.
                    let (final_delivery, next_auto_card_id): (
                        Option<(String, String, Vec<(String, String)>, Option<String>)>,
                        Option<String>,
                    ) = {
                        let mut goals = state.tracked_goals.write().await;
                        let owner_goal_id = goals
                            .iter()
                            .find(|(_, g)| g.card_ids.iter().any(|id| id == &job.card_id))
                            .map(|(gid, _)| gid.clone());

                        if let Some(gid) = owner_goal_id {
                            if let Some(g) = goals.get_mut(&gid) {
                                if g.record_step_result(&job.card_id, result_text.clone()) {
                                    g.final_delivered = true;
                                    (
                                        Some((
                                            g.goal_summary.clone(),
                                            g.original_prompt.clone(),
                                            g.ordered_step_outputs(),
                                            g.pending_chat_msg_id.clone(),
                                        )),
                                        None,
                                    )
                                } else {
                                    // Intermediate step finished — queue the next pending card automatically
                                    (None, g.next_pending_card_id())
                                }
                            } else {
                                (None, None)
                            }
                        } else {
                            // Standalone single-card job: completing this card completes the entire job
                            (
                                Some((
                                    job.card_title.clone(),
                                    job.card_title.clone(),
                                    vec![(job.card_title.clone(), result_text.clone())],
                                    None,
                                )),
                                None,
                            )
                        }
                    };

                    if let Some(next_id) = next_auto_card_id {
                        let next_card_opt = {
                            let mut routa = state.routa.write().await;
                            let snap = routa.get_board_snapshot(&state.http_client).await;
                            snap.cards.into_iter().find(|c| {
                                c.id == next_id
                                    && matches!(
                                        c.column_id.to_ascii_lowercase().as_str(),
                                        "backlog" | "todo"
                                    )
                            })
                        };
                        if let Some(next_card) = next_card_opt {
                            let _ = dispatch_card_to_cloud_inner(state, &next_card).await;
                        }
                    }

                    if let Some((goal_title, original_prompt, step_outputs, pending_msg_id)) =
                        final_delivery
                    {
                        let final_body = if step_outputs.len() > 1 {
                            synthesize_final_job_result(
                                &state.http_client,
                                &chat_url,
                                &settings.hosted_llm_model,
                                &tok,
                                &auth_mode,
                                pq_session.as_ref(),
                                &original_prompt,
                                &step_outputs,
                            )
                            .await
                        } else {
                            step_outputs
                                .first()
                                .map(|(_, b)| b.clone())
                                .unwrap_or_else(|| result_text.clone())
                        };

                        // Run synthesized final cloud output through local NeMo Guardrails when available
                        let (guardrails_running, guardrails_url) = {
                            let eng = state.engines.read().await;
                            (eng.snapshot().guardrails.running, eng.guardrails_api_url())
                        };
                        let mut final_body_checked = final_body;
                        let mut final_guardrail_diag = None;
                        if guardrails_running {
                            let (g_diag, filtered, _) = evaluate_with_guardrails(
                                &state.http_client,
                                &guardrails_url,
                                &original_prompt,
                                &final_body_checked,
                                None,
                                "T3",
                            )
                            .await;
                            if g_diag.status == "REFUSAL" {
                                if let Some(refusal) = filtered {
                                    final_body_checked = refusal;
                                }
                            }
                            if g_diag.error.is_none() {
                                final_guardrail_diag = Some(g_diag);
                            }
                        }

                        let mut email_sent = false;
                        if settings.email_final_results
                            && !settings.notification_email.trim().is_empty()
                        {
                            let step_titles: Vec<String> =
                                step_outputs.iter().map(|(t, _)| t.clone()).collect();
                            if let Ok(true) = send_final_result_email(
                                &state.http_client,
                                &email_url,
                                &tok,
                                &auth_mode,
                                pq_session.as_ref(),
                                &settings.notification_email,
                                &goal_title,
                                &final_body_checked,
                                &step_titles,
                            )
                            .await
                            {
                                email_sent = true;
                            }
                        }

                        let email_footer = if email_sent {
                            "\n\n---\n*A copy of this final result was also emailed to your configured notification address.*"
                        } else {
                            ""
                        };

                        let final_content = format!("{}{}", final_body_checked, email_footer);
                        {
                            let mut hist = state.chat_history.write().await;
                            let mut replaced = false;
                            if let Some(ref pid) = pending_msg_id {
                                if let Some(existing) = hist.iter_mut().find(|m| &m.id == pid) {
                                    existing.content = final_content.clone();
                                    existing.timestamp = Utc::now().to_rfc3339();
                                    existing.route = "cloud_final_result".to_string();
                                    existing.tier = Some("T3".to_string());
                                    existing.agent_name = Some("Nefertiti Coordinator".to_string());
                                    existing.guardrail_diagnostic = final_guardrail_diag.clone();
                                    replaced = true;
                                }
                            }
                            if !replaced {
                                hist.push(ChatMessage {
                                    id: Uuid::new_v4().to_string(),
                                    role: "assistant".to_string(),
                                    content: final_content,
                                    timestamp: Utc::now().to_rfc3339(),
                                    route: "cloud_final_result".to_string(),
                                    tier: Some("T3".to_string()),
                                    is_confirmation: false,
                                    original_content: Some(original_prompt.clone()),
                                    agent_name: Some("Nefertiti Coordinator".to_string()),
                                    goal_proposal: None,
                                    laya_diagnostic: None,
                                    research_diagnostic: None,
                                    guardrail_diagnostic: final_guardrail_diag,
                                });
                            }
                        }
                        upd.is_final_job_result = true;
                        upd.email_sent = email_sent;
                        upd.card_title = goal_title;
                    }

                    state.active_cloud_jobs.write().await.remove(&job.job_id);
                    updates.push(upd);
                }
                "failed" | "paused" => {
                    let err_msg = upd
                        .error
                        .clone()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "Cloud task stopped before completion.".to_string());
                    let display = format!("Cloud task needs attention: {}", err_msg);
                    state
                        .cloud_job_results
                        .write()
                        .await
                        .insert(job.card_id.clone(), display.clone());
                    {
                        let mut routa = state.routa.write().await;
                        let _ = routa
                            .move_card(
                                &state.http_client,
                                &job.card_id,
                                "review",
                                Some(display),
                                Some(job.job_id.clone()),
                            )
                            .await;
                    }
                    // Pause automatic FIFO dispatch on the owning goal if a step fails so
                    // downstream steps do not run blindly on top of a failed prerequisite.
                    let (is_part_of_multi_goal, pending_msg_id) = {
                        let mut goals = state.tracked_goals.write().await;
                        let mut multi = false;
                        let mut pid = None;
                        for g in goals.values_mut() {
                            if g.card_ids.iter().any(|id| id == &job.card_id) {
                                g.auto_dispatch_cloud = false;
                                pid = g.pending_chat_msg_id.clone();
                                if g.card_ids.len() > 1 {
                                    multi = true;
                                }
                            }
                        }
                        (multi, pid)
                    };
                    if !is_part_of_multi_goal {
                        let err_body = format!(
                            "### Cloud Job Needs Attention: {}\n\n{}",
                            job.card_title, err_msg
                        );
                        let mut hist = state.chat_history.write().await;
                        let mut replaced = false;
                        if let Some(ref pid) = pending_msg_id {
                            if let Some(existing) = hist.iter_mut().find(|m| &m.id == pid) {
                                existing.content = err_body.clone();
                                existing.timestamp = Utc::now().to_rfc3339();
                                existing.route = "cloud_task_error".to_string();
                                existing.tier = Some("T3".to_string());
                                replaced = true;
                            }
                        }
                        if !replaced {
                            hist.push(ChatMessage {
                                id: Uuid::new_v4().to_string(),
                                role: "assistant".to_string(),
                                content: err_body,
                                timestamp: Utc::now().to_rfc3339(),
                                route: "cloud_task_error".to_string(),
                                tier: Some("T3".to_string()),
                                is_confirmation: false,
                                original_content: None,
                                agent_name: Some("Nefertiti Coordinator".to_string()),
                                goal_proposal: None,
                                laya_diagnostic: None,
                                research_diagnostic: None,
                                guardrail_diagnostic: None,
                            });
                        }
                        upd.is_final_job_result = true;
                    }
                    state.active_cloud_jobs.write().await.remove(&job.job_id);
                    updates.push(upd);
                }
                "not_found" => {
                    state.active_cloud_jobs.write().await.remove(&job.job_id);
                    updates.push(upd);
                }
                _ => {
                    // Still queued or running — keep polling
                }
            },
            Err(_) => {
                // Transient network hiccup — keep job active and retry on next cycle
            }
        }
    }
    updates
}

#[tauri::command]
pub async fn kanban_poll_cloud_jobs(
    state: State<'_, SharedManagerState>,
) -> Result<Vec<CloudJobUpdate>, String> {
    Ok(poll_active_cloud_jobs_inner(state.inner()).await)
}

// ============================================================
// Offline Chat & Queen Goal Confirmation Commands
// ============================================================

#[tauri::command]
pub async fn chat_get_history(
    state: State<'_, SharedManagerState>,
) -> Result<Vec<ChatMessage>, String> {
    Ok(state.chat_history.read().await.clone())
}

#[tauri::command]
pub async fn chat_clear_history(state: State<'_, SharedManagerState>) -> Result<(), String> {
    state.chat_history.write().await.clear();
    state.classification_session.write().await.clear();
    *state.pending_t3_plan.write().await = None;
    Ok(())
}

#[tauri::command]
pub async fn chat_dismiss_confirmation(
    state: State<'_, SharedManagerState>,
    message_id: String,
) -> Result<(), String> {
    *state.pending_t3_plan.write().await = None;
    state
        .chat_history
        .write()
        .await
        .retain(|m| m.id != message_id);
    Ok(())
}

#[tauri::command]
pub async fn laya_submit_feedback(
    state: State<'_, SharedManagerState>,
    feedback: LayaFeedbackInput,
) -> Result<LayaFeedbackResult, String> {
    let laya_url = state.engines.read().await.laya_api_url();
    submit_laya_feedback(&state.http_client, &laya_url, &feedback).await
}

#[tauri::command]
pub async fn audio_voice_status(
    state: State<'_, SharedManagerState>,
) -> Result<VoicePipelineStatus, String> {
    let settings = state.settings.read().await.clone();
    Ok(probe_voice_pipeline(
        &state.http_client,
        &settings.local_tts_url,
        &settings.local_stt_url,
    )
    .await)
}

#[tauri::command]
pub async fn audio_tts_synthesize(
    state: State<'_, SharedManagerState>,
    text: String,
    voice: Option<String>,
    speed: Option<f32>,
) -> Result<TtsAudioResult, String> {
    let settings = state.settings.read().await.clone();
    let chosen_voice = voice
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| settings.tts_voice.clone());
    synthesize_tts_wav(
        &state.http_client,
        &settings.local_tts_url,
        &text,
        &chosen_voice,
        speed.unwrap_or(1.0),
    )
    .await
}

#[tauri::command]
pub async fn audio_stt_transcribe(
    state: State<'_, SharedManagerState>,
    audio_base64: String,
    filename: Option<String>,
    mime_type: Option<String>,
) -> Result<SttTranscriptResult, String> {
    let settings = state.settings.read().await.clone();
    transcribe_stt_audio(
        &state.http_client,
        &settings.local_stt_url,
        &audio_base64,
        filename.as_deref().unwrap_or("recording.webm"),
        mime_type.as_deref().unwrap_or("audio/webm"),
    )
    .await
}

fn local_routa_t3_gateway_base() -> String {
    if let Ok(raw) = std::env::var("ROUTA_T3_GATEWAY_URL") {
        let trimmed = raw.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let port = std::env::var("ROUTA_T3_PORT").unwrap_or_else(|_| "3211".to_string());
    format!("http://127.0.0.1:{}", port.trim())
}

fn classify_local_plan_feedback_intent(message: &str) -> &'static str {
    let lower = message.trim().to_lowercase();
    let has_rev_cue = ["but", "except", "change", "reassign", "assign", "split", "remove", "delete", "drop", "add a card", "rename", "instead", "modify", "update"]
        .iter()
        .any(|k| lower.contains(k));
    if !has_rev_cue && ["cancel", "abort", "stop", "nevermind", "never mind", "discard", "no"].iter().any(|k| lower == *k || lower.starts_with(&format!("{} ", k))) {
        return "cancel";
    }
    if !has_rev_cue && ["yes", "yep", "yeah", "ok", "okay", "sure", "approve", "approved", "lgtm", "looks good", "go ahead", "proceed", "confirm", "execute", "run it", "sounds good"].iter().any(|k| lower == *k || lower.starts_with(&format!("{} ", k))) {
        return "approve";
    }
    "revise"
}

async fn draft_local_t3_session_plan(
    client: &reqwest::Client,
    prompt: &str,
) -> PendingLocalT3Plan {
    let url = format!("{}/api/v1/t3/plan", local_routa_t3_gateway_base());
    let payload = json!({
        "prompt": prompt,
        "user_name": "desktop-user",
        "mode": "debug",
        "use_llm": false,
        "ephemeral": false,
    });
    if let Ok(resp) = client
        .post(&url)
        .timeout(std::time::Duration::from_secs(4))
        .json(&payload)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<serde_json::Value>().await {
                let plan_id = val.get("plan_id").and_then(|v| v.as_str()).map(|s| s.to_string());
                let cards = val
                    .get("cards")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                if let Some(chat_prop) = val.get("chat_proposal").and_then(|v| v.as_str()) {
                    return PendingLocalT3Plan {
                        plan_id,
                        original_prompt: prompt.to_string(),
                        cards,
                        chat_proposal: chat_prop.to_string(),
                    };
                }
            }
        }
    }

    // Offline fallback when local T3 gateway (:3211) is not running
    let local_goal = build_goal_confirmation(prompt);
    let mut lines = vec![
        format!("### Proposed Atomic Task Plan ({} card(s))", local_goal.suggested_steps.len()),
        String::new(),
    ];
    for (idx, t) in local_goal.suggested_steps.iter().enumerate() {
        lines.push(format!("{}. **{}** — {}", idx + 1, t.title, t.description));
    }
    lines.push(String::new());
    lines.push(
        "Reply in natural language to **approve** (e.g., *\"looks good, proceed\"*), **revise**, or **cancel**, or click **Proceed** below before any Kanban cards are created.".to_string()
    );
    PendingLocalT3Plan {
        plan_id: None,
        original_prompt: prompt.to_string(),
        cards: Vec::new(),
        chat_proposal: lines.join("\n"),
    }
}

fn build_goal_from_approved_plan(
    fallback_prompt: &str,
    approved: Option<&PendingLocalT3Plan>,
) -> GoalConfirmationRequest {
    if let Some(plan) = approved {
        if !plan.cards.is_empty() {
            let mut steps = Vec::new();
            for c in plan.cards.iter() {
                let title = c
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Atomic Task")
                    .to_string();
                let mut description = c
                    .get("objective")
                    .and_then(|v| v.as_str())
                    .unwrap_or(fallback_prompt)
                    .to_string();
                if let Some(spec) = c.get("specialist_name").and_then(|v| v.as_str()) {
                    description.push_str(&format!("\nSpecialist: {}", spec));
                }
                let mut labels = vec!["t3".to_string()];
                if let Some(sid) = c.get("specialist_id").and_then(|v| v.as_str()) {
                    labels.push(format!("specialist:{}", sid));
                }
                steps.push(crate::models::GoalPlanStep {
                    title,
                    description,
                    labels,
                });
            }
            return GoalConfirmationRequest {
                goal_id: Uuid::new_v4().to_string(),
                goal_summary: plan.original_prompt.chars().take(120).collect(),
                original_prompt: plan.original_prompt.clone(),
                suggested_steps: steps,
                required_credentials: Vec::new(),
            };
        }
    }
    build_goal_confirmation(fallback_prompt)
}

#[tauri::command]
pub async fn chat_send_message(
    app: AppHandle,
    state: State<'_, SharedManagerState>,
    prompt: String,
    confirmed: Option<bool>,
    force_hive_goal: Option<bool>,
    include_diagnostics: Option<bool>,
) -> Result<ChatReply, String> {
    let clean_prompt = prompt.trim();
    if clean_prompt.is_empty() {
        return Err("Message cannot be empty.".to_string());
    }

    let settings = state.settings.read().await.clone();
    let (paid_token, paid_auth_mode, pq_session) = {
        let hive = state.hive.read().await;
        (
            hive.auth_token.clone(),
            hive.auth_mode.clone(),
            hive.pq.active_session(),
        )
    };
    let history_snapshot = state.chat_history.read().await.clone();
    let mut is_confirmed = confirmed.unwrap_or(false);
    let want_goal = force_hive_goal.unwrap_or(false);
    let want_diag = include_diagnostics.unwrap_or(false);
    let cloud_active = is_cloud_plan_active(state.inner()).await;

    // 0. Check if there is a pending Coordinator/Session T3 plan awaiting natural-language feedback or approval
    let mut approved_session_plan: Option<PendingLocalT3Plan> = None;
    let mut effective_input_override: Option<String> = None;
    if !is_confirmed {
        let pending_opt = state.pending_t3_plan.read().await.clone();
        if let Some(pending) = pending_opt {
            let user_turn = ChatMessage {
                id: Uuid::new_v4().to_string(),
                role: "user".to_string(),
                content: clean_prompt.to_string(),
                timestamp: Utc::now().to_rfc3339(),
                route: "user".to_string(),
                tier: Some("T3".to_string()),
                is_confirmation: false,
                original_content: None,
                agent_name: None,
                goal_proposal: None,
                laya_diagnostic: None,
                research_diagnostic: None,
                guardrail_diagnostic: None,
            };

            let mut intent = classify_local_plan_feedback_intent(clean_prompt).to_string();
            let mut revised_cards = pending.cards.clone();
            let mut revised_proposal = pending.chat_proposal.clone();

            if let Some(ref pid) = pending.plan_id {
                let fb_url = format!("{}/api/v1/t3/plan/{}/feedback", local_routa_t3_gateway_base(), pid);
                if let Ok(resp) = state
                    .http_client
                    .post(&fb_url)
                    .timeout(std::time::Duration::from_secs(4))
                    .json(&json!({ "message": clean_prompt, "user_name": "desktop-user", "auto_execute": false }))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(val) = resp.json::<serde_json::Value>().await {
                            if let Some(i_str) = val.get("intent").and_then(|v| v.as_str()) {
                                intent = i_str.to_string();
                            }
                            if let Some(arr) = val.get("cards").and_then(|v| v.as_array()) {
                                revised_cards = arr.clone();
                            }
                            if let Some(prop) = val.get("chat_proposal").and_then(|v| v.as_str()) {
                                revised_proposal = prop.to_string();
                            }
                        }
                    }
                }
            }

            if intent == "cancel" {
                *state.pending_t3_plan.write().await = None;
                let cancel_msg = ChatMessage {
                    id: Uuid::new_v4().to_string(),
                    role: "assistant".to_string(),
                    content: "Plan cancelled. No Kanban cards were created.".to_string(),
                    timestamp: Utc::now().to_rfc3339(),
                    route: "plan_cancelled".to_string(),
                    tier: Some("T3".to_string()),
                    is_confirmation: false,
                    original_content: None,
                    agent_name: Some("Nefertiti Coordinator".to_string()),
                    goal_proposal: None,
                    laya_diagnostic: None,
                    research_diagnostic: None,
                    guardrail_diagnostic: None,
                };
                {
                    let mut hist = state.chat_history.write().await;
                    hist.retain(|m| !m.is_confirmation);
                    hist.push(user_turn);
                    hist.push(cancel_msg.clone());
                }
                return Ok(ChatReply {
                    message: cancel_msg,
                    goal_proposal: None,
                    provider_used: "Routa Coordinator Session".to_string(),
                });
            } else if intent == "approve" {
                *state.pending_t3_plan.write().await = None;
                effective_input_override = Some(pending.original_prompt.clone());
                approved_session_plan = Some(pending);
                is_confirmed = true;
            } else {
                let updated = PendingLocalT3Plan {
                    plan_id: pending.plan_id.clone(),
                    original_prompt: pending.original_prompt.clone(),
                    cards: revised_cards,
                    chat_proposal: revised_proposal.clone(),
                };
                *state.pending_t3_plan.write().await = Some(updated);
                let rev_msg = ChatMessage {
                    id: Uuid::new_v4().to_string(),
                    role: "assistant".to_string(),
                    content: revised_proposal,
                    timestamp: Utc::now().to_rfc3339(),
                    route: "confirmation_required".to_string(),
                    tier: Some("T3".to_string()),
                    is_confirmation: true,
                    original_content: Some(pending.original_prompt),
                    agent_name: Some("Nefertiti Coordinator".to_string()),
                    goal_proposal: None,
                    laya_diagnostic: None,
                    research_diagnostic: None,
                    guardrail_diagnostic: None,
                };
                {
                    let mut hist = state.chat_history.write().await;
                    hist.retain(|m| !m.is_confirmation);
                    hist.push(user_turn);
                    hist.push(rev_msg.clone());
                }
                return Ok(ChatReply {
                    message: rev_msg,
                    goal_proposal: None,
                    provider_used: "Routa Coordinator Session".to_string(),
                });
            }
        }
    }

    let effective_clean_prompt = effective_input_override.as_deref().unwrap_or(clean_prompt);

    let (
        laya_url,
        guardrails_running,
        guardrails_url,
        research_url,
        research_token,
    ) = {
        let eng = state.engines.read().await;
        let snap = eng.snapshot();
        (
            eng.laya_api_url(),
            snap.guardrails.running,
            eng.guardrails_api_url(),
            eng.research_api_url(),
            eng.research_auth_token(),
        )
    };

    // 1. LAYA CLASSIFICATION (Exact old cloud GUI state machine: T3 continuation,
    //    T1.5 low-confidence clarification loops, T2.5 confidence >= 0.90 gate, keyword/URL rules)
    let (resolved, laya_diagnostic) = if is_confirmed {
        state.classification_session.write().await.clear();
        (
            crate::engines_manager::ResolvedClassification {
                tier: "T3".to_string(),
                effective_prompt: effective_clean_prompt.to_string(),
                is_t3_continuation: false,
                is_confusion_reset: false,
            },
            None,
        )
    } else if !want_goal && check_t3_session_continuation(&history_snapshot, clean_prompt) {
        state.classification_session.write().await.clear();
        (
            crate::engines_manager::ResolvedClassification {
                tier: "T3".to_string(),
                effective_prompt: clean_prompt.to_string(),
                is_t3_continuation: true,
                is_confusion_reset: false,
            },
            None,
        )
    } else {
        let query_prompt = {
            let mut sess = state.classification_session.write().await;
            sess.prepare_query_prompt(clean_prompt)
        };
        let diag = classify_with_laya(&state.http_client, &laya_url, &query_prompt, 8).await;
        let diag_opt = if diag.error.is_none() || want_diag {
            Some(diag)
        } else {
            None
        };
        let mut res = {
            let mut sess = state.classification_session.write().await;
            resolve_tier_with_session(&query_prompt, clean_prompt, &mut sess, diag_opt.as_ref())
        };
        if want_goal {
            res.tier = "T3".to_string();
            res.is_confusion_reset = false;
        }
        (res, diag_opt)
    };

    let effective_tier = resolved.tier.clone();
    let effective_query = resolved.effective_prompt.clone();
    let is_t3_cont = resolved.is_t3_continuation;

    let user_msg = ChatMessage {
        id: Uuid::new_v4().to_string(),
        role: "user".to_string(),
        content: clean_prompt.to_string(),
        timestamp: Utc::now().to_rfc3339(),
        route: if settings.paid_plan_enabled && !settings.local_only_mode {
            if pq_session.is_some() {
                "paid_pq_no_logs_api".to_string()
            } else {
                "paid_no_logs_api".to_string()
            }
        } else {
            "offline_local_llm".to_string()
        },
        tier: Some(effective_tier.clone()),
        is_confirmation: false,
        original_content: None,
        agent_name: None,
        goal_proposal: None,
        laya_diagnostic: None,
        research_diagnostic: None,
        guardrail_diagnostic: None,
    };

    // 2. TIER 0 CONFUSION RESET (after 3 low-confidence clarification loops < 0.50)
    if resolved.is_confusion_reset {
        let reset_msg = ChatMessage {
            id: Uuid::new_v4().to_string(),
            role: "assistant".to_string(),
            content: "System is really confused. Please rephrase.".to_string(),
            timestamp: Utc::now().to_rfc3339(),
            route: "t0_reset".to_string(),
            tier: Some("T0".to_string()),
            is_confirmation: false,
            original_content: Some(clean_prompt.to_string()),
            agent_name: None,
            goal_proposal: None,
            laya_diagnostic,
            research_diagnostic: None,
            guardrail_diagnostic: None,
        };
        {
            let mut hist = state.chat_history.write().await;
            hist.clear();
            hist.push(reset_msg.clone());
        }
        return Ok(ChatReply {
            message: reset_msg,
            goal_proposal: None,
            provider_used: "Nefertiti T0 Reset".to_string(),
        });
    }

    // 3. TIER 3 — Propose atomic task cards in Session mode first (zero Kanban cards created),
    //    accept natural-language feedback/approval or Proceed click, then delegate!
    if effective_tier == "T3" {
        if !is_confirmed && !is_t3_cont {
            let drafted_plan = draft_local_t3_session_plan(&state.http_client, &effective_query).await;
            let proposal_text = drafted_plan.chat_proposal.clone();
            *state.pending_t3_plan.write().await = Some(drafted_plan);
            let confirm_msg = ChatMessage {
                id: Uuid::new_v4().to_string(),
                role: "assistant".to_string(),
                content: proposal_text,
                timestamp: Utc::now().to_rfc3339(),
                route: "confirmation_required".to_string(),
                tier: Some("T3".to_string()),
                is_confirmation: true,
                original_content: Some(effective_clean_prompt.to_string()),
                agent_name: Some("Nefertiti Coordinator".to_string()),
                goal_proposal: None,
                laya_diagnostic,
                research_diagnostic: None,
                guardrail_diagnostic: None,
            };
            {
                let mut hist = state.chat_history.write().await;
                hist.push(user_msg);
                hist.push(confirm_msg.clone());
            }
            return Ok(ChatReply {
                message: confirm_msg,
                goal_proposal: None,
                provider_used: "Routa Coordinator Session".to_string(),
            });
        }

        let final_approved_plan = match approved_session_plan {
            Some(p) => Some(p),
            None => state.pending_t3_plan.write().await.take(),
        };

        // Confirmed T3 or T3 continuation -> dismiss confirmation bubble, show transient ack,
        // create approved atomic card(s), and execute via Hosted Cloud FIFO or Local T3 Coordinator!
        let ack_id = Uuid::new_v4().to_string();
        let ack_msg = ChatMessage {
            id: ack_id.clone(),
            role: "assistant".to_string(),
            content: "Initiating multi-agent task delegation...".to_string(),
            timestamp: Utc::now().to_rfc3339(),
            route: "t3_delegating".to_string(),
            tier: Some("T3".to_string()),
            is_confirmation: false,
            original_content: Some(effective_query.clone()),
            agent_name: Some("Nefertiti Coordinator".to_string()),
            goal_proposal: None,
            laya_diagnostic: laya_diagnostic.clone(),
            research_diagnostic: None,
            guardrail_diagnostic: None,
        };

        {
            let mut hist = state.chat_history.write().await;
            hist.retain(|m| !m.is_confirmation);
            if !is_confirmed {
                hist.push(user_msg);
            }
            hist.push(ack_msg.clone());
        }

        let proposal = build_goal_from_approved_plan(&effective_query, final_approved_plan.as_ref());
        let _ = app.emit(
            "chat:research_started",
            json!({
                "message_id": ack_id,
                "tier": "T3",
                "agent_name": "Nefertiti Coordinator"
            }),
        );

        if cloud_active {
            match commit_goal_and_maybe_autostart(state.inner(), &proposal, Some(ack_id.clone()))
                .await
            {
                Ok((_cards, Some(_disp), _)) => {
                    return Ok(ChatReply {
                        message: ack_msg,
                        goal_proposal: None,
                        provider_used: "Nefertiti Cloud Multi-Agent Orchestrator".to_string(),
                    });
                }
                Ok((_cards, None, err_opt)) => {
                    let err_note = format!(
                        "Added task to your Task Board, but could not start it in Nefertiti Cloud ({}). You can retry from the Task Board tab.",
                        err_opt.unwrap_or_else(|| "cloud runner unavailable".to_string())
                    );
                    let mut final_msg = ack_msg.clone();
                    final_msg.content = err_note;
                    final_msg.route = "cloud_task_error".to_string();
                    let mut hist = state.chat_history.write().await;
                    if let Some(existing) = hist.iter_mut().find(|m| m.id == ack_id) {
                        *existing = final_msg.clone();
                    }
                    let _ = app.emit("chat:message_updated", &final_msg);
                    return Ok(ChatReply {
                        message: final_msg,
                        goal_proposal: None,
                        provider_used: "Nefertiti Cloud Multi-Agent Orchestrator".to_string(),
                    });
                }
                Err(e) => return Err(e),
            }
        } else {
            // Offline Local Mode: record task on local Routa board, move to In Progress,
            // execute with local LLM + Guardrails in background, move to Done, and replace ack!
            let created_cards = {
                let mut routa = state.routa.write().await;
                routa
                    .commit_confirmed_goal(&state.http_client, &proposal)
                    .await
                    .unwrap_or_default()
            };
            if let Some(first) = created_cards.first() {
                let mut routa = state.routa.write().await;
                let _ = routa
                    .move_card(
                        &state.http_client,
                        &first.id,
                        "dev",
                        Some("Running locally with Nefertiti Coordinator".to_string()),
                        None,
                    )
                    .await;
            }

            let state_bg = Arc::clone(state.inner());
            let app_bg = app.clone();
            let ack_id_bg = ack_id.clone();
            let query_bg = effective_query.clone();
            let settings_bg = settings.clone();
            let history_bg = history_snapshot.clone();
            let laya_bg = laya_diagnostic.clone();
            let card_ids_bg: Vec<String> = created_cards.iter().map(|c| c.id.clone()).collect();

            tokio::spawn(async move {
                let reply_res = route_chat_message_with_system(
                    state_bg.chat_http_client(&settings_bg),
                    &settings_bg,
                    None,
                    "none",
                    None,
                    &history_bg,
                    &query_bg,
                    SYSTEM_T3_LOCAL,
                    0.4,
                    false,
                )
                .await;

                let (mut content, is_real) = match reply_res {
                    Ok(r) => (
                        r.message.content,
                        r.provider_used != "Offline Mode (Local LLM Not Running)",
                    ),
                    Err(e) => (format!("Tier 3 local execution failed: {}", e), false),
                };

                let mut g_diag_opt = None;
                if is_real && guardrails_running {
                    let (g_diag, filtered, _) = evaluate_with_guardrails(
                        &state_bg.http_client,
                        &guardrails_url,
                        &query_bg,
                        &content,
                        None,
                        "T3",
                    )
                    .await;
                    if g_diag.status == "REFUSAL" {
                        if let Some(refusal) = filtered {
                            content = refusal;
                        }
                    }
                    if g_diag.error.is_none() || want_diag {
                        g_diag_opt = Some(g_diag);
                    }
                }

                for cid in &card_ids_bg {
                    let mut routa = state_bg.routa.write().await;
                    let _ = routa
                        .move_card(
                            &state_bg.http_client,
                            cid,
                            "done",
                            Some(content.clone()),
                            None,
                        )
                        .await;
                }

                let final_msg = ChatMessage {
                    id: ack_id_bg.clone(),
                    role: "assistant".to_string(),
                    content,
                    timestamp: Utc::now().to_rfc3339(),
                    route: "t3_local_result".to_string(),
                    tier: Some("T3".to_string()),
                    is_confirmation: false,
                    original_content: Some(query_bg),
                    agent_name: Some("Nefertiti Coordinator".to_string()),
                    goal_proposal: None,
                    laya_diagnostic: laya_bg,
                    research_diagnostic: None,
                    guardrail_diagnostic: g_diag_opt,
                };

                {
                    let mut hist = state_bg.chat_history.write().await;
                    if let Some(existing) = hist.iter_mut().find(|m| m.id == ack_id_bg) {
                        *existing = final_msg.clone();
                    } else {
                        hist.push(final_msg.clone());
                    }
                }
                let _ = app_bg.emit("chat:message_updated", &final_msg);
            });

            return Ok(ChatReply {
                message: ack_msg,
                goal_proposal: None,
                provider_used: "Nefertiti Local T3 Coordinator".to_string(),
            });
        }
    }

    // 4. TIER 2 & TIER 2.5 — Ack immediately + background Research API retrieval + synthesis
    //    (exact match to old cloud GUI `backend/src/main.rs` lines 8241-8717)
    if effective_tier == "T2" || effective_tier == "T2.5" {
        let is_deep = effective_tier == "T2.5";
        let do_web_research = cloud_active || settings.web_research_enabled;
        let agent_name = if is_deep { "Mustafa Deep" } else { "Mustafa" }.to_string();

        if do_web_research {
            let ack_id = Uuid::new_v4().to_string();
            let ack_msg = ChatMessage {
                id: ack_id.clone(),
                role: "assistant".to_string(),
                content: "On it — research results incoming shortly.".to_string(),
                timestamp: Utc::now().to_rfc3339(),
                route: "research_pending".to_string(),
                tier: Some(effective_tier.clone()),
                is_confirmation: false,
                original_content: Some(effective_query.clone()),
                agent_name: Some(agent_name.clone()),
                goal_proposal: None,
                laya_diagnostic: laya_diagnostic.clone(),
                research_diagnostic: None,
                guardrail_diagnostic: None,
            };

            {
                let mut hist = state.chat_history.write().await;
                hist.push(user_msg);
                hist.push(ack_msg.clone());
            }

            let _ = app.emit(
                "chat:research_started",
                json!({
                    "message_id": ack_id,
                    "tier": effective_tier,
                    "agent_name": agent_name
                }),
            );

            let state_bg = Arc::clone(state.inner());
            let app_bg = app.clone();
            let ack_id_bg = ack_id.clone();
            let query_bg = effective_query.clone();
            let tier_bg = effective_tier.clone();
            let agent_bg = agent_name.clone();
            let settings_bg = settings.clone();
            let paid_token_bg = paid_token.clone();
            let paid_auth_mode_bg = paid_auth_mode.clone();
            let pq_session_bg = pq_session.clone();
            let history_bg = history_snapshot.clone();
            let laya_bg = laya_diagnostic.clone();

            tokio::spawn(async move {
                // Check recent user messages for URLs if follow-up references pdf/link/report/page
                let mut search_input = query_bg.clone();
                if extract_urls_from_prompt(&search_input).is_empty() {
                    let lower_q = search_input.to_lowercase();
                    if lower_q.contains("pdf")
                        || lower_q.contains("link")
                        || lower_q.contains("report")
                        || lower_q.contains("page")
                        || lower_q.contains("publication")
                    {
                        for msg in history_bg.iter().rev() {
                            if msg.role == "user" {
                                let prev_urls = extract_urls_from_prompt(&msg.content);
                                if !prev_urls.is_empty() {
                                    search_input = format!("{}\n{}", search_input, prev_urls.join(" "));
                                    break;
                                }
                            }
                        }
                    }
                }

                let (r_diag, research_ctx) = query_research_api(
                    &state_bg.http_client,
                    &research_url,
                    &research_token,
                    &search_input,
                    &tier_bg,
                )
                .await;

                let enriched_prompt = if !research_ctx.trim().is_empty() {
                    format!(
                        "{}\n\n[VERIFIED RETRIEVED CONTENT]\n{}\n\nAnswer accurately using the verified retrieved sources above and include concise source citations where helpful.",
                        query_bg, research_ctx
                    )
                } else {
                    let err_detail = r_diag
                        .error
                        .as_deref()
                        .unwrap_or("No verified web sources returned");
                    format!(
                        "{}\n\n[RETRIEVAL DIAGNOSTICS]\nResearch API status: {} (sources: 0).\nAnswer accurately from verified knowledge where possible, and clearly note if live web retrieval could not access the requested external source without fabricating records.",
                        query_bg, err_detail
                    )
                };

                let bg_system = if is_deep {
                    SYSTEM_T2_5_BACKGROUND
                } else {
                    SYSTEM_T2_BACKGROUND
                };

                let reply_res = route_chat_message_with_system(
                    state_bg.chat_http_client(&settings_bg),
                    &settings_bg,
                    paid_token_bg.as_deref(),
                    &paid_auth_mode_bg,
                    pq_session_bg.as_ref(),
                    &history_bg,
                    &enriched_prompt,
                    bg_system,
                    0.5,
                    false,
                )
                .await;

                let (mut content, is_real) = match reply_res {
                    Ok(r) => (
                        r.message.content,
                        r.provider_used != "Offline Mode (Local LLM Not Running)",
                    ),
                    Err(e) => (format!("Research synthesis failed: {}", e), false),
                };

                // Local NeMo Guardrails check (+ 1 bounded retry refinement)
                let mut g_diag_opt = None;
                if is_real && (guardrails_running || want_diag) {
                    let ctx_ref = if research_ctx.trim().is_empty() {
                        None
                    } else {
                        Some(research_ctx.as_str())
                    };
                    let (mut g_diag, filtered, retry_prompt) = evaluate_with_guardrails(
                        &state_bg.http_client,
                        &guardrails_url,
                        &query_bg,
                        &content,
                        ctx_ref,
                        &tier_bg,
                    )
                    .await;
                    if g_diag.status == "REFUSAL" {
                        if let Some(refusal) = filtered {
                            content = refusal;
                        }
                    } else if g_diag.status == "RETRY_REFINEMENT" {
                        if let Some(ref fb) = retry_prompt {
                            let refined_prompt = format!(
                                "{}\n\n[Guardrail Self-Correction Instruction]\n{}\nPlease regenerate a corrected, grounded response.",
                                enriched_prompt, fb
                            );
                            if let Ok(refined) = route_chat_message_with_system(
                                state_bg.chat_http_client(&settings_bg),
                                &settings_bg,
                                paid_token_bg.as_deref(),
                                &paid_auth_mode_bg,
                                pq_session_bg.as_ref(),
                                &history_bg,
                                &refined_prompt,
                                bg_system,
                                0.3,
                                false,
                            )
                            .await
                            {
                                let (mut g2, f2, _) = evaluate_with_guardrails(
                                    &state_bg.http_client,
                                    &guardrails_url,
                                    &query_bg,
                                    &refined.message.content,
                                    ctx_ref,
                                    &tier_bg,
                                )
                                .await;
                                g2.retried = true;
                                content = if g2.status == "REFUSAL" {
                                    f2.unwrap_or(refined.message.content)
                                } else {
                                    refined.message.content
                                };
                                g_diag = g2;
                            }
                        }
                    }
                    if g_diag.error.is_none() || want_diag {
                        g_diag_opt = Some(g_diag);
                    }
                }

                let final_msg = ChatMessage {
                    id: ack_id_bg.clone(),
                    role: "assistant".to_string(),
                    content,
                    timestamp: Utc::now().to_rfc3339(),
                    route: "research_complete".to_string(),
                    tier: Some(tier_bg),
                    is_confirmation: false,
                    original_content: Some(query_bg),
                    agent_name: Some(agent_bg),
                    goal_proposal: None,
                    laya_diagnostic: laya_bg,
                    research_diagnostic: Some(r_diag),
                    guardrail_diagnostic: g_diag_opt,
                };

                {
                    let mut hist = state_bg.chat_history.write().await;
                    if let Some(existing) = hist.iter_mut().find(|m| m.id == ack_id_bg) {
                        *existing = final_msg.clone();
                    } else {
                        hist.push(final_msg.clone());
                    }
                }
                let _ = app_bg.emit("chat:message_updated", &final_msg);
            });

            return Ok(ChatReply {
                message: ack_msg,
                goal_proposal: None,
                provider_used: format!("Nefertiti Research Agent ({})", agent_name),
            });
        }
    }

    // 5. TIER 0 (Greeting) / TIER 1 / TIER 1.5 (Clarification) / Offline-only T2
    let (system_prompt, temperature) = match effective_tier.as_str() {
        "T1.5" => (SYSTEM_T1_5, 0.3),
        "T2" => (SYSTEM_T2_BACKGROUND, 0.5),
        "T2.5" => (SYSTEM_T2_5_BACKGROUND, 0.5),
        _ => (SYSTEM_T1, 0.5),
    };

    let research_diagnostic = if effective_tier == "T2" || effective_tier == "T2.5" {
        Some(ResearchDiagnostic {
            invoked: false,
            mode: "skipped_offline".to_string(),
            tier: effective_tier.clone(),
            sources_count: 0,
            sources: Vec::new(),
            search_time_ms: 0.0,
            error: None,
        })
    } else {
        None
    };

    let mut reply = route_chat_message_with_system(
        state.chat_http_client(&settings),
        &settings,
        paid_token.as_deref(),
        &paid_auth_mode,
        pq_session.as_ref(),
        &history_snapshot,
        &effective_query,
        system_prompt,
        temperature,
        false,
    )
    .await?;

    // 6. NEMO GUARDRAILS: Intercept assistant LLM response through local guardrails-engine
    // (supports PASSED, REFUSAL replacement, and 1 automatic RETRY_REFINEMENT loop).
    let is_real_llm_reply = reply.provider_used != "Offline Mode (Local LLM Not Running)";
    let guardrail_diagnostic = if is_real_llm_reply && (guardrails_running || want_diag) {
        let (mut g_diag, filtered, retry_prompt) = evaluate_with_guardrails(
            &state.http_client,
            &guardrails_url,
            clean_prompt,
            &reply.message.content,
            None,
            &effective_tier,
        )
        .await;

        if g_diag.status == "REFUSAL" {
            if let Some(refusal_text) = filtered {
                reply.message.content = refusal_text;
            }
        } else if g_diag.status == "RETRY_REFINEMENT" {
            if let Some(ref feedback) = retry_prompt {
                let refined_prompt = format!(
                    "{}\n\n[Guardrail Self-Correction Instruction]\n{}\nPlease regenerate a corrected, grounded response.",
                    effective_query, feedback
                );
                if let Ok(refined_reply) = route_chat_message_with_system(
                    state.chat_http_client(&settings),
                    &settings,
                    paid_token.as_deref(),
                    &paid_auth_mode,
                    pq_session.as_ref(),
                    &history_snapshot,
                    &refined_prompt,
                    system_prompt,
                    0.2,
                    false,
                )
                .await
                {
                    let (mut g_diag2, filtered2, _) = evaluate_with_guardrails(
                        &state.http_client,
                        &guardrails_url,
                        clean_prompt,
                        &refined_reply.message.content,
                        None,
                        &effective_tier,
                    )
                    .await;
                    g_diag2.retried = true;
                    reply.message.content = if g_diag2.status == "REFUSAL" {
                        filtered2.unwrap_or(refined_reply.message.content)
                    } else {
                        refined_reply.message.content
                    };
                    g_diag = g_diag2;
                }
            }
        }

        if g_diag.error.is_none() || want_diag {
            Some(g_diag)
        } else {
            None
        }
    } else {
        None
    };

    reply.message.tier = Some(effective_tier);
    reply.message.original_content = Some(clean_prompt.to_string());
    reply.message.laya_diagnostic = laya_diagnostic;
    reply.message.research_diagnostic = research_diagnostic;
    reply.message.guardrail_diagnostic = guardrail_diagnostic;

    {
        let mut hist = state.chat_history.write().await;
        hist.push(user_msg);
        hist.push(reply.message.clone());
    }

    Ok(reply)
}

// ============================================================
// Settings & Paid Plan Post-Quantum Bridge Commands
// ============================================================

#[tauri::command]
pub async fn get_settings(state: State<'_, SharedManagerState>) -> Result<AppSettings, String> {
    Ok(state.settings.read().await.clone())
}

#[tauri::command]
pub async fn list_local_llm_models(
    state: State<'_, SharedManagerState>,
    local_llm_url: Option<String>,
) -> Result<LocalLlmStatus, String> {
    let current = state.settings.read().await.clone();
    let target_url = local_llm_url
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(current.local_llm_url);
    Ok(probe_local_llm(
        &state.local_http_client,
        &target_url,
        &current.local_llm_model,
    )
    .await)
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, SharedManagerState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let mut sanitized = settings;
    if sanitized.scan_interval_sec < 15 {
        sanitized.scan_interval_sec = 15;
    }
    let (norm_llm_url, _) = normalize_local_llm_url(&sanitized.local_llm_url);
    sanitized.local_llm_url = norm_llm_url;
    sanitized.local_llm_model = sanitized.local_llm_model.trim().to_string();
    if sanitized.local_llm_model.is_empty() {
        sanitized.local_llm_model = "llama3.2".to_string();
    }
    state
        .packet_engine
        .update_trusted_hosts(sanitized.trusted_hosts.clone());
    state.routa.write().await.update_config(
        sanitized.local_routa_url.clone(),
        sanitized.local_routa_binary.clone(),
    );
    state.engines.write().await.update_config(
        sanitized.local_guardrails_url.clone(),
        sanitized.local_laya_url.clone(),
        sanitized.local_research_url.clone(),
        sanitized.laya_model_release_url.clone(),
    );
    {
        let mut hive = state.hive.write().await;
        hive.mcp_url = sanitized.hosted_mcp_url.clone();
        hive.fifo_queue_url = sanitized.hosted_fifo_queue_url.clone();
    }
    *state.settings.write().await = sanitized.clone();
    save_persisted_settings(&sanitized);
    Ok(sanitized)
}

#[tauri::command]
pub async fn get_hive_status(
    state: State<'_, SharedManagerState>,
) -> Result<HiveConnectionStatus, String> {
    Ok(state.hive.read().await.status())
}

#[tauri::command]
pub async fn establish_pq_tunnel(
    state: State<'_, SharedManagerState>,
    backend_url: Option<String>,
) -> Result<PqTunnelStatus, String> {
    let target = backend_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| state.hive.try_read().map(|g| g.backend_url.clone()).unwrap_or_default());
    if target.trim().is_empty() {
        return Err("Hosted backend URL is required for ML-KEM-768 handshake.".to_string());
    }
    let mut guard = state.hive.write().await;
    guard.pq.establish(&state.http_client, &target).await
}

#[tauri::command]
pub async fn connect_hive(
    state: State<'_, SharedManagerState>,
    backend_url: String,
    auth_token: Option<String>,
    hosted_llm_api_url: Option<String>,
    hosted_mcp_url: Option<String>,
    hosted_fifo_queue_url: Option<String>,
) -> Result<HiveConnectionStatus, String> {
    let url = backend_url.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        return Err("Hosted Hive Backend URL is required.".to_string());
    }

    // Enforce NeMo Guardrails integrity before allowing Paid Plan connectivity (ToS requirement)
    let gr_integrity = state.engines.read().await.verify_guardrails_integrity();
    if !gr_integrity.verified {
        let detail = gr_integrity.reason.unwrap_or_else(|| {
            "Bundled NeMo Guardrails files are missing or modified.".to_string()
        });
        let msg = format!(
            "Paid Plan incompatible: {} Removing or modifying NeMo Guardrails violates Nefertiti's Terms of Service. Reinstall the official package to restore Paid Plan access.",
            detail
        );
        let mut guard = state.hive.write().await;
        guard.connected = false;
        guard.local_only_mode = true;
        guard.paid_plan_enabled = false;
        guard.last_error = Some(msg.clone());
        return Err(msg);
    }

    // Resolve credential: explicit input OR automatically read from the pre-built Local Vault Subscription Key container
    let manual_token = auth_token.unwrap_or_default().trim().to_string();
    let (resolved_token, auth_mode) = if !manual_token.is_empty() {
        let mode = if manual_token.to_ascii_uppercase().starts_with("NFRT-") {
            // If Vault is unlocked, also store it inside the pre-built Subscription Key container
            let mut v = state.vault.write().await;
            if v.is_unlocked() {
                let _ = v.set_subscription_key(&manual_token);
            }
            "vault_product_key".to_string()
        } else {
            "bearer_token".to_string()
        };
        (manual_token, mode)
    } else {
        let vault_key = state.vault.read().await.get_subscription_key();
        match vault_key {
            Some(k) => (k, "vault_product_key".to_string()),
            None => {
                return Err(
                    "No Product Key or token provided. Unlock your Local Vault and store your Subscription Product Key in the pre-built container, or paste a key/token here."
                        .to_string(),
                );
            }
        }
    };

    // 1. Establish Post-Quantum ML-KEM-768 + AES-256-GCM tunnel with server
    let pq_res = {
        let mut guard = state.hive.write().await;
        guard.pq.establish(&state.http_client, &url).await
    };
    let pq_session = state.hive.read().await.pq.active_session();

    // 2. Discover Hosted Hive Mind MCP capabilities & optionally fetch security overview
    let mcp_target = hosted_mcp_url
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{}/api/pq/mcp", url));

    let overview_ok = fetch_overview_from_hive(&state.http_client, &url, &resolved_token, &auth_mode).await;
    let mcp_caps = sync_hosted_mcp_capabilities(
        &state.http_client,
        &mcp_target,
        &resolved_token,
        &auth_mode,
        pq_session.as_ref(),
    )
    .await;

    // Require actual credential verification via MCP or Security Overview —
    // never mark Paid Plan as connected if the server rejected the Product Key (e.g. HTTP 401).
    if !mcp_caps.connected && overview_ok.is_err() {
        let raw_err = mcp_caps
            .error
            .clone()
            .or_else(|| overview_ok.err())
            .or_else(|| pq_res.err())
            .unwrap_or_else(|| "Could not connect to Nefertiti Cloud.".to_string());
        let friendly_err = if raw_err.contains("401") || raw_err.to_ascii_lowercase().contains("invalid") || raw_err.to_ascii_lowercase().contains("expired") {
            "Your product key wasn't recognized or has expired. Double-check your key in Password Vault, or get a 7-Day Free Trial on nefertitiai.com/billing.".to_string()
        } else {
            format!("Could not connect to Nefertiti Cloud ({}).", raw_err)
        };
        let mut guard = state.hive.write().await;
        guard.connected = false;
        guard.local_only_mode = true;
        guard.paid_plan_enabled = false;
        guard.backend_url = url;
        guard.auth_token = None;
        guard.auth_mode = "none".to_string();
        guard.pq.clear();
        guard.last_error = Some(friendly_err.clone());
        return Err(friendly_err);
    }

    let mut guard = state.hive.write().await;
    guard.connected = true;
    guard.local_only_mode = false;
    guard.paid_plan_enabled = true;
    guard.backend_url = url.clone();
    guard.mcp_url = hosted_mcp_url.clone().unwrap_or_default();
    guard.fifo_queue_url = hosted_fifo_queue_url.clone().unwrap_or_default();
    guard.auth_token = Some(resolved_token);
    guard.auth_mode = auth_mode;
    guard.mcp_capabilities = Some(mcp_caps);
    mark_synced(&mut guard);

    {
        let mut s = state.settings.write().await;
        s.local_only_mode = false;
        s.paid_plan_enabled = true;
        s.web_research_enabled = true;
        s.hive_backend_url = url;
        if let Some(llm) = hosted_llm_api_url {
            s.hosted_llm_api_url = llm.trim().to_string();
        }
        if let Some(mcp) = hosted_mcp_url {
            s.hosted_mcp_url = mcp.trim().to_string();
        }
        if let Some(fifo) = hosted_fifo_queue_url {
            s.hosted_fifo_queue_url = fifo.trim().to_string();
        }
    }

    Ok(guard.status())
}

#[tauri::command]
pub async fn activate_free_7_day_trial(
    state: State<'_, SharedManagerState>,
    backend_url: Option<String>,
) -> Result<HiveConnectionStatus, String> {
    let url = backend_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            state
                .settings
                .try_read()
                .map(|s| s.hive_backend_url.clone())
                .unwrap_or_else(|_| "https://www.nefertitiai.com".to_string())
        })
        .trim()
        .trim_end_matches('/')
        .to_string();

    // 1. Establish ML-KEM-768 post-quantum tunnel first
    {
        let mut guard = state.hive.write().await;
        guard.pq.establish(&state.http_client, &url).await?;
    }
    let pq_session = state
        .hive
        .read()
        .await
        .pq
        .active_session()
        .ok_or_else(|| "ML-KEM-768 session unavailable".to_string())?;

    // 2. Direct user to website billing flow to activate 7-day free trial via Polar
    let trial_key = request_anonymous_trial_key(&state.http_client, &url, &pq_session).await?;

    // 3. Store automatically in pre-built Local Vault Subscription Key container if unlocked
    {
        let mut v = state.vault.write().await;
        if v.is_unlocked() {
            let _ = v.set_subscription_key(&trial_key);
        }
    }

    // 4. Sync Hosted Hive Mind MCP capabilities over the active PQ tunnel
    let mcp_target = format!("{}/api/pq/mcp", url);
    let mcp_caps = sync_hosted_mcp_capabilities(
        &state.http_client,
        &mcp_target,
        &trial_key,
        "vault_product_key",
        Some(&pq_session),
    )
    .await;

    let mut guard = state.hive.write().await;
    guard.connected = true;
    guard.local_only_mode = false;
    guard.paid_plan_enabled = true;
    guard.backend_url = url.clone();
    guard.auth_token = Some(trial_key);
    guard.auth_mode = "vault_product_key".to_string();
    guard.mcp_capabilities = Some(mcp_caps);
    mark_synced(&mut guard);

    {
        let mut s = state.settings.write().await;
        s.local_only_mode = false;
        s.paid_plan_enabled = true;
        s.web_research_enabled = true;
        s.hive_backend_url = url;
    }

    Ok(guard.status())
}

#[tauri::command]
pub async fn disconnect_hive(
    state: State<'_, SharedManagerState>,
) -> Result<HiveConnectionStatus, String> {
    let mut guard = state.hive.write().await;
    guard.connected = false;
    guard.local_only_mode = true;
    guard.paid_plan_enabled = false;
    guard.auth_token = None;
    guard.auth_mode = "none".to_string();
    guard.pq.clear();
    guard.mcp_capabilities = None;
    guard.last_error = None;
    {
        let mut s = state.settings.write().await;
        s.local_only_mode = true;
        s.paid_plan_enabled = false;
    }
    Ok(guard.status())
}

#[tauri::command]
pub async fn sync_hosted_mcp(
    state: State<'_, SharedManagerState>,
) -> Result<HostedMcpCapabilities, String> {
    let (connected, mcp_url, token, auth_mode, pq_session) = {
        let guard = state.hive.read().await;
        (
            guard.connected,
            guard.effective_mcp_url(),
            guard.auth_token.clone(),
            guard.auth_mode.clone(),
            guard.pq.active_session(),
        )
    };
    if !connected {
        return Err("Connect Paid Plan first to sync Hosted Hive Mind MCP capabilities.".to_string());
    }
    let tok = token.ok_or_else(|| "Missing session token.".to_string())?;
    let caps = sync_hosted_mcp_capabilities(
        &state.http_client,
        &mcp_url,
        &tok,
        &auth_mode,
        pq_session.as_ref(),
    )
    .await;
    state.hive.write().await.mcp_capabilities = Some(caps.clone());
    Ok(caps)
}

#[tauri::command]
pub async fn get_hosted_mcp_capabilities(
    state: State<'_, SharedManagerState>,
) -> Result<Option<HostedMcpCapabilities>, String> {
    Ok(state.hive.read().await.mcp_capabilities.clone())
}

#[tauri::command]
pub async fn fetch_hive_overview(state: State<'_, SharedManagerState>) -> Result<Value, String> {
    let (connected, url, token, auth_mode) = {
        let guard = state.hive.read().await;
        (
            guard.connected,
            guard.backend_url.clone(),
            guard.auth_token.clone(),
            guard.auth_mode.clone(),
        )
    };
    if !connected {
        return Err("Hive GUI is in Offline / Local-Only Mode.".to_string());
    }
    let tok = token.ok_or_else(|| "Missing session token".to_string())?;
    let data = fetch_overview_from_hive(&state.http_client, &url, &tok, &auth_mode).await?;
    let mut guard = state.hive.write().await;
    mark_synced(&mut guard);
    Ok(data)
}

#[tauri::command]
pub async fn delegate_remediation_to_hive(
    state: State<'_, SharedManagerState>,
    finding: LocalFinding,
) -> Result<DelegateResult, String> {
    let (connected, url, token, auth_mode) = {
        let guard = state.hive.read().await;
        (
            guard.connected,
            guard.backend_url.clone(),
            guard.auth_token.clone(),
            guard.auth_mode.clone(),
        )
    };
    if !connected {
        return Err("Hive GUI is in Offline / Local-Only Mode. Activate Paid Plan to delegate remediation.".to_string());
    }
    let tok = token.ok_or_else(|| "Missing session token".to_string())?;
    let result = delegate_finding_to_hive(&state.http_client, &url, &tok, &auth_mode, &finding).await?;
    let mut guard = state.hive.write().await;
    mark_synced(&mut guard);
    Ok(result)
}

pub fn validate_external_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("URL cannot be empty.".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err("Only http:// and https:// URLs can be opened externally.".to_string());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("URL contains invalid whitespace or control characters.".to_string());
    }
    Ok(trimmed.to_string())
}

#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    let validated = validate_external_url(&url)?;
    tokio::task::spawn_blocking(move || launch_system_browser(&validated))
        .await
        .map_err(|e| format!("Failed to spawn browser launcher: {}", e))?
}

fn launch_system_browser(url: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};

    #[cfg(target_os = "linux")]
    {
        let launchers: &[(&str, &[&str])] = &[
            ("xdg-open", &[]),
            ("gio", &["open"]),
            ("sensible-browser", &[]),
            ("x-www-browser", &[]),
        ];
        let mut last_err = String::new();
        for (bin, prefix_args) in launchers {
            let mut cmd = Command::new(bin);
            cmd.args(*prefix_args)
                .arg(url)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            match cmd.spawn() {
                Ok(_) => return Ok(()),
                Err(e) => {
                    last_err = format!("{}: {}", bin, e);
                }
            }
        }
        Err(format!("Could not open browser for {}: {}", url, last_err))
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not open browser for {}: {}", url, e))
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not open browser for {}: {}", url, e))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Err(format!("Opening external URLs is not supported on this OS: {}", url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_external_url() {
        assert_eq!(
            validate_external_url("https://ollama.com/download").unwrap(),
            "https://ollama.com/download"
        );
        assert_eq!(
            validate_external_url("  https://www.nefertitiai.com/billing  ").unwrap(),
            "https://www.nefertitiai.com/billing"
        );
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("file:///etc/passwd").is_err());
        assert!(validate_external_url("https://example.com/a b").is_err());
        assert!(validate_external_url("").is_err());
    }

    #[test]
    fn test_tracked_goal_only_triggers_final_delivery_when_all_cards_complete() {
        let mut titles = HashMap::new();
        titles.insert("c1".to_string(), "Step 1".to_string());
        titles.insert("c2".to_string(), "Step 2".to_string());
        titles.insert("c3".to_string(), "Step 3".to_string());

        let mut goal = TrackedGoal {
            goal_id: "g-1".to_string(),
            goal_summary: "Research quantum computing".to_string(),
            original_prompt: "Research quantum computing advances".to_string(),
            card_ids: vec!["c1".to_string(), "c2".to_string(), "c3".to_string()],
            card_titles: titles,
            dispatched_card_ids: HashSet::new(),
            completed_results: HashMap::new(),
            auto_dispatch_cloud: true,
            final_delivered: false,
            pending_chat_msg_id: None,
        };

        assert_eq!(goal.next_pending_card_id().as_deref(), Some("c1"));
        goal.dispatched_card_ids.insert("c1".to_string());
        assert_eq!(goal.next_pending_card_id().as_deref(), Some("c2"));

        assert!(!goal.record_step_result("c1", "Output 1".to_string()));
        assert_eq!(goal.next_pending_card_id().as_deref(), Some("c2"));

        goal.dispatched_card_ids.insert("c2".to_string());
        assert!(!goal.record_step_result("c2", "Output 2".to_string()));
        assert_eq!(goal.next_pending_card_id().as_deref(), Some("c3"));

        goal.dispatched_card_ids.insert("c3".to_string());
        assert!(goal.record_step_result("c3", "Output 3".to_string()));
        assert_eq!(goal.next_pending_card_id(), None);

        let ordered = goal.ordered_step_outputs();
        assert_eq!(ordered.len(), 3);
        assert_eq!(ordered[0], ("Step 1".to_string(), "Output 1".to_string()));
        assert_eq!(ordered[2], ("Step 3".to_string(), "Output 3".to_string()));

        goal.final_delivered = true;
        assert!(!goal.record_step_result("c3", "Output 3 duplicate".to_string()));
        assert_eq!(goal.next_pending_card_id(), None);
    }

    #[test]
    fn test_tracked_goal_pauses_auto_dispatch_when_disabled() {
        let mut goal = TrackedGoal {
            goal_id: "g-2".to_string(),
            goal_summary: "Audit server".to_string(),
            original_prompt: "Audit server firewall".to_string(),
            card_ids: vec!["c1".to_string(), "c2".to_string()],
            card_titles: HashMap::new(),
            dispatched_card_ids: HashSet::from(["c1".to_string()]),
            completed_results: HashMap::new(),
            auto_dispatch_cloud: false,
            final_delivered: false,
            pending_chat_msg_id: None,
        };

        assert_eq!(goal.next_pending_card_id(), None);
        goal.auto_dispatch_cloud = true;
        assert_eq!(goal.next_pending_card_id().as_deref(), Some("c2"));
    }
}
