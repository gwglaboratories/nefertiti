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

export interface AppSettings {
  scan_interval_sec: number;
  trusted_hosts: string[];
  extra_scan_paths: string[];
  local_only_mode: boolean;
  hive_backend_url: string;
}

export interface HiveConnectionStatus {
  connected: boolean;
  local_only_mode: boolean;
  backend_url: string;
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
