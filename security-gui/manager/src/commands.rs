use crate::hive_bridge::{
    delegate_finding_to_hive, fetch_overview_from_hive, mark_synced, HiveBridgeState,
};
use crate::models::{
    AppSettings, DelegateResult, HiveConnectionStatus, LocalFinding, NetworkSnapshot,
    PacketBatchResponse, PacketCaptureStatus, PostureReport,
};
use crate::net_monitor::capture_network_snapshot;
use crate::packet_monitor::{PacketCaptureEngine, DEFAULT_PACKET_BUFFER_CAPACITY};
use crate::posture_scan::run_local_posture_scan;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;
use tokio::sync::RwLock;

pub struct ManagerState {
    pub settings: RwLock<AppSettings>,
    pub hive: RwLock<HiveBridgeState>,
    pub last_network: RwLock<Option<NetworkSnapshot>>,
    pub last_posture: RwLock<Option<PostureReport>>,
    pub packet_engine: Arc<PacketCaptureEngine>,
    pub http_client: reqwest::Client,
}

impl ManagerState {
    pub fn new() -> Self {
        let default_settings = AppSettings::default();
        let packet_engine = PacketCaptureEngine::new(
            DEFAULT_PACKET_BUFFER_CAPACITY,
            default_settings.trusted_hosts.clone(),
        );
        Self {
            settings: RwLock::new(default_settings),
            hive: RwLock::new(HiveBridgeState::new_local_only()),
            last_network: RwLock::new(None),
            last_posture: RwLock::new(None),
            packet_engine,
            http_client: reqwest::Client::new(),
        }
    }
}

pub type SharedManagerState = Arc<ManagerState>;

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
    let report = tokio::task::spawn_blocking(move || {
        let net = capture_network_snapshot(&settings.trusted_hosts);
        let rep = run_local_posture_scan(&settings.extra_scan_paths, &net);
        (net, rep)
    })
    .await
    .map_err(|e| format!("Posture scan worker failed: {}", e))?;

    *state.last_network.write().await = Some(report.0);
    *state.last_posture.write().await = Some(report.1.clone());
    Ok(report.1)
}

#[tauri::command]
pub async fn get_settings(state: State<'_, SharedManagerState>) -> Result<AppSettings, String> {
    Ok(state.settings.read().await.clone())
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
    state
        .packet_engine
        .update_trusted_hosts(sanitized.trusted_hosts.clone());
    *state.settings.write().await = sanitized.clone();
    Ok(sanitized)
}

#[tauri::command]
pub async fn get_hive_status(
    state: State<'_, SharedManagerState>,
) -> Result<HiveConnectionStatus, String> {
    Ok(state.hive.read().await.status())
}

#[tauri::command]
pub async fn connect_hive(
    state: State<'_, SharedManagerState>,
    backend_url: String,
    auth_token: String,
) -> Result<HiveConnectionStatus, String> {
    let url = backend_url.trim().trim_end_matches('/').to_string();
    let token = auth_token.trim().to_string();
    if url.is_empty() || token.is_empty() {
        return Err("Backend URL and JWT token are required to connect.".to_string());
    }

    // Verify credentials against /api/admin/security/overview before transitioning out of Local-Only Mode
    if let Err(err) = fetch_overview_from_hive(&state.http_client, &url, &token).await {
        let mut guard = state.hive.write().await;
        guard.connected = false;
        guard.local_only_mode = true;
        guard.backend_url = url;
        guard.auth_token = None;
        guard.last_error = Some(err.clone());
        return Err(err);
    }

    let mut guard = state.hive.write().await;
    guard.connected = true;
    guard.local_only_mode = false;
    guard.backend_url = url.clone();
    guard.auth_token = Some(token);
    mark_synced(&mut guard);

    {
        let mut s = state.settings.write().await;
        s.local_only_mode = false;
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
    guard.auth_token = None;
    guard.last_error = None;
    {
        let mut s = state.settings.write().await;
        s.local_only_mode = true;
    }
    Ok(guard.status())
}

#[tauri::command]
pub async fn fetch_hive_overview(state: State<'_, SharedManagerState>) -> Result<Value, String> {
    let (connected, url, token) = {
        let guard = state.hive.read().await;
        (guard.connected, guard.backend_url.clone(), guard.auth_token.clone())
    };
    if !connected {
        return Err("Hive bridge is in Local-Only Mode. Connect first to fetch mesh overview.".to_string());
    }
    let tok = token.ok_or_else(|| "Missing session token".to_string())?;
    let data = fetch_overview_from_hive(&state.http_client, &url, &tok).await?;
    let mut guard = state.hive.write().await;
    mark_synced(&mut guard);
    Ok(data)
}

#[tauri::command]
pub async fn delegate_remediation_to_hive(
    state: State<'_, SharedManagerState>,
    finding: LocalFinding,
) -> Result<DelegateResult, String> {
    let (connected, url, token) = {
        let guard = state.hive.read().await;
        (guard.connected, guard.backend_url.clone(), guard.auth_token.clone())
    };
    if !connected {
        return Err("Hive bridge is in Local-Only Mode. Connect to a Hive instance to delegate remediation.".to_string());
    }
    let tok = token.ok_or_else(|| "Missing session token".to_string())?;
    let result = delegate_finding_to_hive(&state.http_client, &url, &tok, &finding).await?;
    let mut guard = state.hive.write().await;
    mark_synced(&mut guard);
    Ok(result)
}

#[tauri::command]
pub async fn export_audit_json(state: State<'_, SharedManagerState>) -> Result<String, String> {
    let posture = state.last_posture.read().await.clone();
    let network = state.last_network.read().await.clone();
    let hive = state.hive.read().await.status();
    let packet_status = state.packet_engine.status();
    let payload = json!({
        "schema": "nefertiti-security-gui-audit/v1",
        "exported_at": chrono::Utc::now().to_rfc3339(),
        "hive_bridge": hive,
        "posture_report": posture,
        "network_snapshot": network,
        "packet_capture_status": packet_status,
    });
    serde_json::to_string_pretty(&payload).map_err(|e| format!("Failed to serialize audit JSON: {}", e))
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
