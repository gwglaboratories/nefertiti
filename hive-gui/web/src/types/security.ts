export type PrivacyClass = 'LOCALHOST' | 'TRUSTED_HIVE' | 'EXTERNAL';

export interface NetworkConnection {
  protocol: string;
  local_addr: string;
  local_port: number;
  remote_addr: string;
  remote_port: number;
  state: string;
  pid: number | null;
  process_name: string;
  is_nefertiti_process: boolean;
  privacy_class: PrivacyClass;
}

export interface NetworkSnapshot {
  captured_at: string;
  hostname: string;
  os: string;
  total_connections: number;
  localhost_count: number;
  trusted_hive_count: number;
  external_count: number;
  nefertiti_external_count: number;
  listening_wildcard_count: number;
  connections: NetworkConnection[];
}

export type PacketDirection = 'INBOUND' | 'OUTBOUND' | 'LOOPBACK' | 'UNKNOWN';
export type CaptureMode = 'RAW_PACKET' | 'SOCKET_FALLBACK';

export interface PacketRecord {
  seq: number;
  timestamp: string;
  interface: string;
  direction: PacketDirection;
  protocol: string;
  src_ip: string;
  src_port: number | null;
  dst_ip: string;
  dst_port: number | null;
  length: number;
  flags: string;
  info: string;
  process_name: string | null;
  pid: number | null;
  is_nefertiti_process: boolean;
  privacy_class: PrivacyClass;
}

export interface PacketCaptureStatus {
  mode: CaptureMode;
  running: boolean;
  paused: boolean;
  buffered_count: number;
  capacity: number;
  total_captured: number;
  dropped_count: number;
  localhost_packets: number;
  trusted_hive_packets: number;
  external_packets: number;
  privilege_notice: string | null;
}

export interface PacketBatchResponse {
  status: PacketCaptureStatus;
  packets: PacketRecord[];
}

export interface LocalFinding {
  id: string;
  severity: 'CRITICAL' | 'HIGH' | 'MEDIUM' | 'LOW' | 'INFO' | string;
  category: string;
  title: string;
  description: string;
  target: string;
  recommendation: string;
  source: 'local' | 'hive';
  status: 'open' | 'remediating' | 'remediated' | string;
  detected_at: string;
  remediation_report?: string | null;
}

export interface FirewallStatus {
  enabled: boolean | null;
  engine: string;
  detail: string;
}

export interface PostureReport {
  scanned_at: string;
  hostname: string;
  os: string;
  posture_score: number;
  healthy: boolean;
  firewall: FirewallStatus;
  findings: LocalFinding[];
  checked_paths: number;
  checked_certs: number;
}

// Local Encrypted Credential Vault
export interface VaultEntrySummary {
  id: string;
  label: string;
  service: string;
  username: string;
  notes: string;
  is_reserved: boolean;
  has_secret: boolean;
  created_at: string;
  updated_at: string;
}

export interface SubscriptionKeyStatus {
  container_id: string;
  container_label: string;
  vault_unlocked: boolean;
  configured: boolean;
  key_preview: string | null;
  plan_tier: string | null;
  updated_at: string | null;
}

export interface SystemResourceMetrics {
  cpu_percent: number;
  ram_percent: number;
  ram_used_mb: number;
  ram_total_mb: number;
  threshold_percent: number;
  threshold_breached: boolean;
  sustained_breach_count: number;
  trial_popup_eligible: boolean;
  sampled_at: string;
}

export interface PqTunnelStatus {
  active: boolean;
  algorithm: string;
  session_id_prefix: string | null;
  established_at: string | null;
  expires_at: string | null;
  ephemeral_purge_enforced: boolean;
  error: string | null;
}

export interface VaultEntryInput {
  label: string;
  service: string;
  username: string;
  secret: string;
  notes: string;
}

export interface VaultStatus {
  initialized: boolean;
  unlocked: boolean;
  entry_count: number;
  vault_path: string;
}

// Local Routa & Kanban Board
export interface KanbanColumn {
  id: string;
  name: string;
  position: number;
}

export interface KanbanCard {
  id: string;
  title: string;
  description: string;
  column_id: string;
  labels: string[];
  created_at: string;
  comment?: string | null;
  source: string;
  fifo_job_id?: string | null;
}

export interface RoutaStatus {
  mode: string;
  running: boolean;
  api_url: string;
  binary_path: string | null;
  bundled_sidecar: boolean;
  static_dir: string | null;
  workspace_id: string;
  board_id: string | null;
  version: string | null;
  error: string | null;
}

export interface EngineSidecarStatus {
  name: string;
  mode: string;
  running: boolean;
  api_url: string;
  binary_path: string | null;
  bundled_sidecar: boolean;
  engine_ready: boolean;
  detail: string | null;
  error: string | null;
}

export interface LayaModelStatus {
  installed: boolean;
  downloading: boolean;
  state: string;
  model_dir: string;
  release_url: string;
  downloaded_bytes: number;
  total_bytes: number | null;
  percent: number;
  speed_mbps: number;
  error: string | null;
}

export interface GuardrailsIntegrityStatus {
  verified: boolean;
  paid_plan_compatible: boolean;
  manifest_sha256: string;
  expected_sha256: string;
  config_dir: string | null;
  reason: string | null;
}

export interface LocalEnginesSnapshot {
  guardrails: EngineSidecarStatus;
  guardrails_integrity?: GuardrailsIntegrityStatus;
  laya: EngineSidecarStatus;
  research: EngineSidecarStatus;
  laya_model: LayaModelStatus;
}

export interface KanbanBoardSnapshot {
  status: RoutaStatus;
  columns: KanbanColumn[];
  cards: KanbanCard[];
}

export interface GoalPlanStep {
  title: string;
  description: string;
  labels: string[];
}

export interface GoalConfirmationRequest {
  goal_id: string;
  goal_summary: string;
  original_prompt: string;
  suggested_steps: GoalPlanStep[];
  required_credentials: string[];
}

// Offline Chat & Smart Request Router
export interface LayaDiagnostic {
  tier: string;
  confidence: number;
  probabilities: Record<string, number>;
  inference_ms: number;
  source: string;
  engine_url: string;
  error?: string | null;
}

export interface ResearchSource {
  title: string;
  url: string;
  source: string;
}

export interface ResearchDiagnostic {
  invoked: boolean;
  mode: string;
  tier: string;
  sources_count: number;
  sources: ResearchSource[];
  search_time_ms: number;
  error?: string | null;
}

export interface GuardrailDiagnostic {
  status: string;
  toxicity_score: number;
  hallucination_score: number;
  pii_detected: boolean;
  flags: string[];
  execution_time_ms: number;
  retried: boolean;
  refusal_reason?: string | null;
  error?: string | null;
}

export interface ChatMessage {
  id: string;
  role: 'user' | 'assistant' | 'system' | string;
  content: string;
  timestamp: string;
  route: string;
  tier?: string | null;
  is_confirmation?: boolean;
  original_content?: string | null;
  agent_name?: string | null;
  goal_proposal?: GoalConfirmationRequest | null;
  laya_diagnostic?: LayaDiagnostic | null;
  research_diagnostic?: ResearchDiagnostic | null;
  guardrail_diagnostic?: GuardrailDiagnostic | null;
}

export interface LayaFeedbackInput {
  query: string;
  predicted_tier: string;
  confidence: number;
  rating: number;
  corrected_tier?: string | null;
  feedback_notes?: string | null;
}

export interface LayaFeedbackResult {
  status: string;
  predicted_tier: string;
  corrected_tier?: string | null;
  message?: string | null;
}

export interface VoicePipelineStatus {
  tts_ready: boolean;
  tts_url: string;
  tts_model?: string | null;
  stt_ready: boolean;
  stt_url: string;
  stt_model?: string | null;
}

export interface TtsAudioResult {
  audio_base64: string;
  mime_type: string;
  provider: string;
}

export interface SttTranscriptResult {
  text: string;
  provider: string;
}

export interface ChatReply {
  message: ChatMessage;
  goal_proposal: GoalConfirmationRequest | null;
  provider_used: string;
}

export interface LocalLlmStatus {
  reachable: boolean;
  api_url: string;
  models: string[];
  resolved_model: string | null;
  error: string | null;
}

// Settings & Paid Plan (No-Logs LLM API + Hosted Hive Mind MCP + FIFO Queue)
export interface AppSettings {
  scan_interval_sec: number;
  trusted_hosts: string[];
  extra_scan_paths: string[];
  local_only_mode: boolean;
  local_llm_url: string;
  local_llm_model: string;
  local_routa_url: string;
  local_routa_binary: string;
  local_guardrails_url: string;
  local_laya_url: string;
  local_research_url: string;
  local_tts_url: string;
  local_stt_url: string;
  tts_voice: string;
  web_research_enabled: boolean;
  laya_model_release_url: string;
  laya_model_sha256: string;
  paid_plan_enabled: boolean;
  hive_backend_url: string;
  hosted_llm_api_url: string;
  hosted_llm_model: string;
  hosted_mcp_url: string;
  hosted_fifo_queue_url: string;
  email_final_results: boolean;
  notification_email: string;
}

export interface McpToolInfo {
  name: string;
  description: string;
}

export interface HostedMcpCapabilities {
  connected: boolean;
  endpoint: string;
  server_name: string | null;
  agents: string[];
  skills: string[];
  tools: McpToolInfo[];
  synced_at: string;
  error: string | null;
}

export interface FifoDispatchResult {
  status: string;
  card_id: string;
  card_title: string;
  fifo_job_id: string | null;
  queue_position: number | null;
  summary: string;
}

export interface CloudJobUpdate {
  job_id: string;
  card_id: string;
  card_title: string;
  status: string;
  response: string | null;
  error: string | null;
  user_data_purged: boolean;
  is_final_job_result: boolean;
  email_sent: boolean;
}

export interface HiveConnectionStatus {
  connected: boolean;
  local_only_mode: boolean;
  paid_plan_enabled: boolean;
  backend_url: string;
  auth_mode: string;
  pq_tunnel: PqTunnelStatus;
  mcp_connected: boolean;
  mcp_tool_count: number;
  last_sync: string | null;
  error: string | null;
}

export interface HiveOverviewData {
  timestamp?: string;
  security_scanner_supported?: boolean;
  security_agent?: {
    agent?: string;
    status?: string;
    auto_remediate_enabled?: boolean;
    routa_timeout_sec?: number;
    active_cooldowns?: Record<string, number>;
    missed_vulnerabilities?: string[];
    findings?: Array<{
      id: string;
      severity: string;
      category: string;
      title: string;
      description: string;
      target?: string;
      status: string;
      detected_at?: string;
      remediation_report?: string;
    }>;
    last_report?: {
      scan_time?: string;
      vulnerabilities_found?: number;
      vault_integrity_ok?: boolean;
      healthy?: boolean;
    };
  };
  queen_redundancy?: {
    escalation_level?: string;
    hive_paused?: boolean;
    hive_monitor_status?: string;
    security_monitor_status?: string;
    queen_takeover_active?: boolean;
    queen_takeover_count?: number;
    incidents_count?: number;
    queen_logs?: string[];
    remediations?: Array<{
      id: string;
      failed_agent: string;
      remediation_path: string;
      success: boolean;
      summary: string;
      timestamp: string;
    }>;
  };
  hive_monitor?: {
    metrics?: {
      audit_count?: number;
      hive_paused?: boolean;
      processes_count?: number;
    };
    queen_integrity?: {
      status?: string;
      healthy?: boolean;
      consecutive_failures?: number;
      failure_threshold?: number;
      recovery_attempts?: number;
    };
  };
}

export interface DelegateResult {
  status: string;
  finding_id: string;
  task_id?: string | null;
  remediation_status?: string | null;
  summary?: string | null;
  vault_verified?: boolean | null;
}

export type AppTab =
  | 'overview'
  | 'network'
  | 'chat'
  | 'kanban'
  | 'vault'
  | 'findings'
  | 'hive'
  | 'settings';
