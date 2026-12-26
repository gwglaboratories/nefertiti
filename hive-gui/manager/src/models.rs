use serde::{Deserialize, Serialize};

// ============================================================
// Security & Network Transparency Models
// ============================================================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PrivacyClass {
    Localhost,
    TrustedHive,
    External,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkConnection {
    pub protocol: String,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub state: String,
    pub pid: Option<u32>,
    pub process_name: String,
    pub is_nefertiti_process: bool,
    pub privacy_class: PrivacyClass,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkSnapshot {
    pub captured_at: String,
    pub hostname: String,
    pub os: String,
    pub total_connections: usize,
    pub localhost_count: usize,
    pub trusted_hive_count: usize,
    pub external_count: usize,
    pub nefertiti_external_count: usize,
    pub listening_wildcard_count: usize,
    pub connections: Vec<NetworkConnection>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PacketDirection {
    Inbound,
    Outbound,
    Loopback,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CaptureMode {
    RawPacket,
    SocketFallback,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PacketRecord {
    pub seq: u64,
    pub timestamp: String,
    pub interface: String,
    pub direction: PacketDirection,
    pub protocol: String,
    pub src_ip: String,
    pub src_port: Option<u16>,
    pub dst_ip: String,
    pub dst_port: Option<u16>,
    pub length: usize,
    pub flags: String,
    pub info: String,
    pub process_name: Option<String>,
    pub pid: Option<u32>,
    pub is_nefertiti_process: bool,
    pub privacy_class: PrivacyClass,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PacketCaptureStatus {
    pub mode: CaptureMode,
    pub running: bool,
    pub paused: bool,
    pub buffered_count: usize,
    pub capacity: usize,
    pub total_captured: u64,
    pub dropped_count: u64,
    pub localhost_packets: u64,
    pub trusted_hive_packets: u64,
    pub external_packets: u64,
    pub privilege_notice: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PacketBatchResponse {
    pub status: PacketCaptureStatus,
    pub packets: Vec<PacketRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalFinding {
    pub id: String,
    pub severity: String,
    pub category: String,
    pub title: String,
    pub description: String,
    pub target: String,
    pub recommendation: String,
    pub source: String,
    pub status: String,
    pub detected_at: String,
    #[serde(default)]
    pub remediation_report: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirewallStatus {
    pub enabled: Option<bool>,
    pub engine: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostureReport {
    pub scanned_at: String,
    pub hostname: String,
    pub os: String,
    pub posture_score: u8,
    pub healthy: bool,
    pub firewall: FirewallStatus,
    pub findings: Vec<LocalFinding>,
    pub checked_paths: usize,
    pub checked_certs: usize,
}

// ============================================================
// Local Encrypted Credential Vault Models (Hive GUI)
// ============================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultEntrySummary {
    pub id: String,
    pub label: String,
    pub service: String,
    pub username: String,
    pub notes: String,
    pub is_reserved: bool,
    pub has_secret: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubscriptionKeyStatus {
    pub container_id: String,
    pub container_label: String,
    pub vault_unlocked: bool,
    pub configured: bool,
    pub key_preview: Option<String>,
    pub plan_tier: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemResourceMetrics {
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub threshold_percent: f32,
    pub threshold_breached: bool,
    pub sustained_breach_count: u32,
    pub trial_popup_eligible: bool,
    pub sampled_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PqTunnelStatus {
    pub active: bool,
    pub algorithm: String,
    pub session_id_prefix: Option<String>,
    pub established_at: Option<String>,
    pub expires_at: Option<String>,
    pub ephemeral_purge_enforced: bool,
    pub error: Option<String>,
}

impl Default for PqTunnelStatus {
    fn default() -> Self {
        Self {
            active: false,
            algorithm: "ML-KEM-768 (FIPS 203) + AES-256-GCM".to_string(),
            session_id_prefix: None,
            established_at: None,
            expires_at: None,
            ephemeral_purge_enforced: true,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultEntryInput {
    pub label: String,
    pub service: String,
    pub username: String,
    pub secret: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultStatus {
    pub initialized: bool,
    pub unlocked: bool,
    pub entry_count: usize,
    pub vault_path: String,
}

// ============================================================
// Local Routa & Kanban Board Models (Hive GUI)
// ============================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KanbanColumn {
    pub id: String,
    pub name: String,
    pub position: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KanbanCard {
    pub id: String,
    pub title: String,
    pub description: String,
    pub column_id: String,
    pub labels: Vec<String>,
    pub created_at: String,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub source: String, // "routa" | "local_offline"
    #[serde(default)]
    pub fifo_job_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutaStatus {
    pub mode: String, // "routa_sidecar" | "routa_existing" | "local_offline_store"
    pub running: bool,
    pub api_url: String,
    pub binary_path: Option<String>,
    pub bundled_sidecar: bool,
    pub static_dir: Option<String>,
    pub workspace_id: String,
    pub board_id: Option<String>,
    pub version: Option<String>,
    pub error: Option<String>,
}

// ============================================================
// Local Guardrails & Laya Sidecars + Opt-in Laya Model Downloader
// ============================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineSidecarStatus {
    pub name: String, // "guardrails-engine" | "laya-engine"
    pub mode: String, // "bundled_sidecar" | "existing_local" | "stopped" | "not_bundled"
    pub running: bool,
    pub api_url: String,
    pub binary_path: Option<String>,
    pub bundled_sidecar: bool,
    pub engine_ready: bool,
    pub detail: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayaModelStatus {
    pub installed: bool,
    pub downloading: bool,
    pub state: String, // "not_installed" | "downloading" | "verifying" | "extracting" | "installed" | "cancelled" | "error"
    pub model_dir: String,
    pub release_url: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f32,
    pub speed_mbps: f32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardrailsIntegrityStatus {
    pub verified: bool,
    pub paid_plan_compatible: bool,
    pub manifest_sha256: String,
    pub expected_sha256: String,
    pub config_dir: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalEnginesSnapshot {
    pub guardrails: EngineSidecarStatus,
    pub guardrails_integrity: GuardrailsIntegrityStatus,
    pub laya: EngineSidecarStatus,
    pub research: EngineSidecarStatus,
    pub laya_model: LayaModelStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KanbanBoardSnapshot {
    pub status: RoutaStatus,
    pub columns: Vec<KanbanColumn>,
    pub cards: Vec<KanbanCard>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalPlanStep {
    pub title: String,
    pub description: String,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalConfirmationRequest {
    pub goal_id: String,
    pub goal_summary: String,
    pub original_prompt: String,
    pub suggested_steps: Vec<GoalPlanStep>,
    pub required_credentials: Vec<String>,
}

// ============================================================
// Chat & Smart Request Router Models (Offline Default -> Paid API)
// ============================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayaDiagnostic {
    pub tier: String,
    pub confidence: f64,
    pub probabilities: std::collections::HashMap<String, f64>,
    pub inference_ms: f64,
    pub source: String,
    pub engine_url: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchSource {
    pub title: String,
    pub url: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchDiagnostic {
    pub invoked: bool,
    pub mode: String, // "scrape" | "research" | "skipped_offline" | "error"
    pub tier: String,
    pub sources_count: usize,
    #[serde(default)]
    pub sources: Vec<ResearchSource>,
    pub search_time_ms: f64,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardrailDiagnostic {
    pub status: String, // "PASSED" | "REFUSAL" | "RETRY_REFINEMENT" | "UNAVAILABLE"
    pub toxicity_score: f64,
    pub hallucination_score: f64,
    pub pii_detected: bool,
    #[serde(default)]
    pub flags: Vec<String>,
    pub execution_time_ms: f64,
    #[serde(default)]
    pub retried: bool,
    #[serde(default)]
    pub refusal_reason: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub role: String, // "user" | "assistant" | "system"
    pub content: String,
    pub timestamp: String,
    pub route: String, // "offline_local_llm" | "paid_no_logs_api" | "confirmation_required" | "research_pending" | "research_complete" | "t3_delegating" | "cloud_final_result" | "t3_local_result"
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub is_confirmation: bool,
    #[serde(default)]
    pub original_content: Option<String>,
    #[serde(default)]
    pub agent_name: Option<String>,
    #[serde(default)]
    pub goal_proposal: Option<GoalConfirmationRequest>,
    #[serde(default)]
    pub laya_diagnostic: Option<LayaDiagnostic>,
    #[serde(default)]
    pub research_diagnostic: Option<ResearchDiagnostic>,
    #[serde(default)]
    pub guardrail_diagnostic: Option<GuardrailDiagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayaFeedbackInput {
    pub query: String,
    pub predicted_tier: String,
    pub confidence: f64,
    pub rating: i32,
    #[serde(default)]
    pub corrected_tier: Option<String>,
    #[serde(default)]
    pub feedback_notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayaFeedbackResult {
    pub status: String,
    pub predicted_tier: String,
    #[serde(default)]
    pub corrected_tier: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoicePipelineStatus {
    pub tts_ready: bool,
    pub tts_url: String,
    #[serde(default)]
    pub tts_model: Option<String>,
    pub stt_ready: bool,
    pub stt_url: String,
    #[serde(default)]
    pub stt_model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TtsAudioResult {
    pub audio_base64: String,
    pub mime_type: String,
    pub provider: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SttTranscriptResult {
    pub text: String,
    pub provider: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatReply {
    pub message: ChatMessage,
    pub goal_proposal: Option<GoalConfirmationRequest>,
    pub provider_used: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalLlmStatus {
    pub reachable: bool,
    pub api_url: String,
    pub models: Vec<String>,
    pub resolved_model: Option<String>,
    pub error: Option<String>,
}

// ============================================================
// Settings & Paid Plan (No-Logs LLM API + Hosted Hive Mind MCP + FIFO Queue)
// ============================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub scan_interval_sec: u64,
    pub trusted_hosts: Vec<String>,
    pub extra_scan_paths: Vec<String>,
    pub local_only_mode: bool,
    // Offline Local LLM defaults
    pub local_llm_url: String,
    pub local_llm_model: String,
    // Local Routa sidecar configuration
    pub local_routa_url: String,
    pub local_routa_binary: String,
    // Bundled NeMo Guardrails, Laya Decision Engine & Research API sidecars (127.0.0.1 loopback)
    #[serde(default = "default_local_guardrails_url")]
    pub local_guardrails_url: String,
    #[serde(default = "default_local_laya_url")]
    pub local_laya_url: String,
    #[serde(default = "default_local_research_url")]
    pub local_research_url: String,
    #[serde(default = "default_local_tts_url")]
    pub local_tts_url: String,
    #[serde(default = "default_local_stt_url")]
    pub local_stt_url: String,
    #[serde(default = "default_tts_voice")]
    pub tts_voice: String,
    #[serde(default)]
    pub web_research_enabled: bool,
    #[serde(default = "default_laya_model_release_url")]
    pub laya_model_release_url: String,
    #[serde(default)]
    pub laya_model_sha256: String,
    // Paid Plan (Opt-in only)
    pub paid_plan_enabled: bool,
    pub hive_backend_url: String,
    pub hosted_llm_api_url: String,
    pub hosted_llm_model: String,
    pub hosted_mcp_url: String,
    pub hosted_fifo_queue_url: String,
    // Optional final-result email delivery (strictly opt-in, final job summary only)
    #[serde(default)]
    pub email_final_results: bool,
    #[serde(default)]
    pub notification_email: String,
}

fn default_local_guardrails_url() -> String {
    "http://127.0.0.1:8000".to_string()
}

fn default_local_laya_url() -> String {
    "http://127.0.0.1:8088".to_string()
}

fn default_local_research_url() -> String {
    "http://127.0.0.1:8180".to_string()
}

fn default_local_tts_url() -> String {
    "http://127.0.0.1:3002".to_string()
}

fn default_local_stt_url() -> String {
    "http://127.0.0.1:8006".to_string()
}

fn default_tts_voice() -> String {
    "expr-voice-2-f".to_string()
}

pub fn default_laya_model_release_url() -> String {
    "https://huggingface.co/convaiinnovations/laya".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            scan_interval_sec: 60,
            trusted_hosts: vec!["127.0.0.1".to_string(), "::1".to_string()],
            extra_scan_paths: Vec::new(),
            local_only_mode: true,
            local_llm_url: "http://127.0.0.1:11434".to_string(),
            local_llm_model: "llama3.2".to_string(),
            local_routa_url: "http://127.0.0.1:3210".to_string(),
            local_routa_binary: String::new(),
            local_guardrails_url: default_local_guardrails_url(),
            local_laya_url: default_local_laya_url(),
            local_research_url: default_local_research_url(),
            local_tts_url: default_local_tts_url(),
            local_stt_url: default_local_stt_url(),
            tts_voice: default_tts_voice(),
            web_research_enabled: false,
            laya_model_release_url: default_laya_model_release_url(),
            laya_model_sha256: String::new(),
            paid_plan_enabled: false,
            hive_backend_url: "https://www.nefertitiai.com".to_string(),
            hosted_llm_api_url: String::new(),
            hosted_llm_model: "nefertiti-no-logs".to_string(),
            hosted_mcp_url: String::new(),
            hosted_fifo_queue_url: String::new(),
            email_final_results: false,
            notification_email: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostedMcpCapabilities {
    pub connected: bool,
    pub endpoint: String,
    pub server_name: Option<String>,
    pub agents: Vec<String>,
    pub skills: Vec<String>,
    pub tools: Vec<McpToolInfo>,
    pub synced_at: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FifoDispatchResult {
    pub status: String,
    pub card_id: String,
    pub card_title: String,
    pub fifo_job_id: Option<String>,
    pub queue_position: Option<usize>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudJobUpdate {
    pub job_id: String,
    pub card_id: String,
    pub card_title: String,
    pub status: String, // "queued" | "running" | "completed" | "failed" | "paused" | "not_found"
    pub response: Option<String>,
    pub error: Option<String>,
    pub user_data_purged: bool,
    #[serde(default)]
    pub is_final_job_result: bool,
    #[serde(default)]
    pub email_sent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HiveConnectionStatus {
    pub connected: bool,
    pub local_only_mode: bool,
    pub paid_plan_enabled: bool,
    pub backend_url: String,
    pub auth_mode: String, // "none" | "vault_product_key" | "bearer_token"
    pub pq_tunnel: PqTunnelStatus,
    pub mcp_connected: bool,
    pub mcp_tool_count: usize,
    pub last_sync: Option<String>,
    pub error: Option<String>,
}

impl Default for HiveConnectionStatus {
    fn default() -> Self {
        Self {
            connected: false,
            local_only_mode: true,
            paid_plan_enabled: false,
            backend_url: "https://www.nefertitiai.com".to_string(),
            auth_mode: "none".to_string(),
            pq_tunnel: PqTunnelStatus::default(),
            mcp_connected: false,
            mcp_tool_count: 0,
            last_sync: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DelegateResult {
    pub status: String,
    pub finding_id: String,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub remediation_status: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub vault_verified: Option<bool>,
}
