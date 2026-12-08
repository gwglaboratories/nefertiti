//! Optional opt-in Hive Bridge client.
//!
//! Enforces **Local-Only Mode** by default: refuses all outbound HTTP requests unless the user
//! explicitly connects to a Nefertiti Backend instance with a session JWT (held strictly in RAM).

use crate::models::{DelegateResult, HiveConnectionStatus, LocalFinding};
use chrono::Utc;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Default)]
pub struct HiveBridgeState {
    pub connected: bool,
    pub local_only_mode: bool,
    pub backend_url: String,
    pub auth_token: Option<String>,
    pub last_sync: Option<String>,
    pub last_error: Option<String>,
}

impl HiveBridgeState {
    pub fn new_local_only() -> Self {
        Self {
            connected: false,
            local_only_mode: true,
            backend_url: "http://127.0.0.1:42617".to_string(),
            auth_token: None,
            last_sync: None,
            last_error: None,
        }
    }

    pub fn status(&self) -> HiveConnectionStatus {
        HiveConnectionStatus {
            connected: self.connected,
            local_only_mode: self.local_only_mode,
            backend_url: self.backend_url.clone(),
            last_sync: self.last_sync.clone(),
            error: self.last_error.clone(),
        }
    }
}

fn unwrap_error_body(raw: &str, status: u16) -> String {
    let trimmed = raw.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if let Some(msg) = v
            .get("error")
            .or_else(|| v.get("detail"))
            .or_else(|| v.get("message"))
            .and_then(|s| s.as_str())
        {
            if !msg.trim().is_empty() {
                return msg.trim().to_string();
            }
        }
    }
    if trimmed.is_empty() {
        format!("Hive backend returned HTTP {}", status)
    } else {
        trimmed.to_string()
    }
}

pub async fn fetch_overview_from_hive(
    client: &reqwest::Client,
    backend_url: &str,
    auth_token: &str,
) -> Result<Value, String> {
    let base = backend_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("Backend URL is required".to_string());
    }
    let url = format!("{}/api/admin/security/overview", base);
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(15))
        .header("Authorization", format!("Bearer {}", auth_token))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Hive backend at {}: {}", base, e))?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(unwrap_error_body(&body, status.as_u16()));
    }
    serde_json::from_str::<Value>(&body)
        .map_err(|e| format!("Invalid JSON from Hive security overview: {}", e))
}

pub async fn delegate_finding_to_hive(
    client: &reqwest::Client,
    backend_url: &str,
    auth_token: &str,
    finding: &LocalFinding,
) -> Result<DelegateResult, String> {
    let base = backend_url.trim().trim_end_matches('/');
    let url = format!("{}/api/admin/security/remediate", base);
    let payload = json!({
        "finding_id": finding.id,
        "severity": finding.severity,
        "category": finding.category,
        "title": finding.title,
        "description": finding.description,
        "target": finding.target,
    });

    let resp = client
        .post(&url)
        .timeout(Duration::from_secs(650))
        .header("Authorization", format!("Bearer {}", auth_token))
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Failed to delegate remediation to Hive: {}", e))?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(unwrap_error_body(&body, status.as_u16()));
    }

    serde_json::from_str::<DelegateResult>(&body)
        .map_err(|e| format!("Invalid remediation response from Hive: {}", e))
}

pub fn mark_synced(state: &mut HiveBridgeState) {
    state.last_sync = Some(Utc::now().to_rfc3339());
    state.last_error = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_state_is_strictly_local_only() {
        let s = HiveBridgeState::new_local_only();
        assert!(!s.connected);
        assert!(s.local_only_mode);
        assert!(s.auth_token.is_none());
    }

    #[test]
    fn test_unwrap_error_body() {
        assert_eq!(
            unwrap_error_body(r#"{"error":"Unauthorized: Admin privilege required"}"#, 403),
            "Unauthorized: Admin privilege required"
        );
        assert_eq!(
            unwrap_error_body(r#"{"detail":"vault pre-check failed"}"#, 503),
            "vault pre-check failed"
        );
    }
}
