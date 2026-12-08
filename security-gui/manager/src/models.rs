use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub scan_interval_sec: u64,
    pub trusted_hosts: Vec<String>,
    pub extra_scan_paths: Vec<String>,
    pub local_only_mode: bool,
    pub hive_backend_url: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            scan_interval_sec: 60,
            trusted_hosts: vec!["127.0.0.1".to_string(), "::1".to_string()],
            extra_scan_paths: Vec::new(),
            local_only_mode: true,
            hive_backend_url: "http://127.0.0.1:42617".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HiveConnectionStatus {
    pub connected: bool,
    pub local_only_mode: bool,
    pub backend_url: String,
    pub last_sync: Option<String>,
    pub error: Option<String>,
}

impl Default for HiveConnectionStatus {
    fn default() -> Self {
        Self {
            connected: false,
            local_only_mode: true,
            backend_url: "http://127.0.0.1:42617".to_string(),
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
