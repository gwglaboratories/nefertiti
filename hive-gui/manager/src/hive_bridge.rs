//! Opt-in Paid Plan Cloud Bridge — Hosted No-Logs LLM API, Hosted Hive Mind MCP & FIFO Queue.
//!
//! Strictly offline (`local_only_mode = true`, `paid_plan_enabled = false`) by default.
//! Zero outbound requests are ever emitted until the user explicitly connects their Paid Plan
//! or Hive instance with credentials.

use crate::models::{
    DelegateResult, FifoDispatchResult, HiveConnectionStatus, HostedMcpCapabilities, KanbanCard,
    LocalFinding, McpToolInfo,
};
use chrono::Utc;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

pub struct HiveBridgeState {
    pub connected: bool,
    pub local_only_mode: bool,
    pub paid_plan_enabled: bool,
    pub backend_url: String,
    pub mcp_url: String,
    pub fifo_queue_url: String,
    pub auth_token: Option<String>,
    pub mcp_capabilities: Option<HostedMcpCapabilities>,
    pub last_sync: Option<String>,
    pub last_error: Option<String>,
}

impl HiveBridgeState {
    pub fn new_local_only() -> Self {
        Self {
            connected: false,
            local_only_mode: true,
            paid_plan_enabled: false,
            backend_url: "http://127.0.0.1:42617".to_string(),
            mcp_url: String::new(),
            fifo_queue_url: String::new(),
            auth_token: None,
            mcp_capabilities: None,
            last_sync: None,
            last_error: None,
        }
    }

    pub fn status(&self) -> HiveConnectionStatus {
        HiveConnectionStatus {
            connected: self.connected,
            local_only_mode: self.local_only_mode,
            paid_plan_enabled: self.paid_plan_enabled,
            backend_url: self.backend_url.clone(),
            mcp_connected: self
                .mcp_capabilities
                .as_ref()
                .map(|c| c.connected)
                .unwrap_or(false),
            mcp_tool_count: self
                .mcp_capabilities
                .as_ref()
                .map(|c| c.tools.len())
                .unwrap_or(0),
            last_sync: self.last_sync.clone(),
            error: self.last_error.clone(),
        }
    }

    pub fn effective_mcp_url(&self) -> String {
        if !self.mcp_url.trim().is_empty() {
            self.mcp_url.trim().trim_end_matches('/').to_string()
        } else {
            format!("{}/mcp", self.backend_url.trim_end_matches('/'))
        }
    }

    pub fn effective_fifo_url(&self) -> String {
        if !self.fifo_queue_url.trim().is_empty() {
            self.fifo_queue_url.trim().trim_end_matches('/').to_string()
        } else {
            format!(
                "{}/api/hive/fifo/enqueue",
                self.backend_url.trim_end_matches('/')
            )
        }
    }
}

pub fn mark_synced(state: &mut HiveBridgeState) {
    state.last_sync = Some(Utc::now().to_rfc3339());
    state.last_error = None;
}

fn unwrap_error_body(status: u16, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        for key in ["error", "detail", "message"] {
            if let Some(s) = v.get(key).and_then(|x| x.as_str()) {
                if !s.trim().is_empty() {
                    return format!("HTTP {}: {}", status, s.trim());
                }
            }
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        format!("HTTP {}", status)
    } else {
        format!("HTTP {}: {}", status, trimmed)
    }
}

/// Connects to the Hosted Hive Mind MCP server (JSON-RPC 2.0 `initialize` + `tools/list`)
/// so local Routa has live capability context on what the hosted Hive Mind can execute.
pub async fn sync_hosted_mcp_capabilities(
    client: &reqwest::Client,
    mcp_url: &str,
    auth_token: &str,
) -> HostedMcpCapabilities {
    let now = Utc::now().to_rfc3339();
    let mut server_name = None;

    // 1. MCP initialize handshake
    let init_payload = json!({
        "jsonrpc": "2.0",
        "id": Uuid::new_v4().to_string(),
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": {
                "name": "nefertiti-hive-gui",
                "version": "0.1.0"
            }
        }
    });

    let init_resp = client
        .post(mcp_url)
        .bearer_auth(auth_token)
        .header("Accept", "application/json")
        .json(&init_payload)
        .timeout(Duration::from_secs(12))
        .send()
        .await;

    match init_resp {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(v) = resp.json::<Value>().await {
                server_name = v
                    .get("result")
                    .and_then(|r| r.get("serverInfo"))
                    .and_then(|s| s.get("name"))
                    .and_then(|n| n.as_str())
                    .map(|s| s.to_string());
            }
        }
        Ok(resp) => {
            let code = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return HostedMcpCapabilities {
                connected: false,
                endpoint: mcp_url.to_string(),
                server_name: None,
                agents: Vec::new(),
                skills: Vec::new(),
                tools: Vec::new(),
                synced_at: now,
                error: Some(unwrap_error_body(code, &text)),
            };
        }
        Err(e) => {
            return HostedMcpCapabilities {
                connected: false,
                endpoint: mcp_url.to_string(),
                server_name: None,
                agents: Vec::new(),
                skills: Vec::new(),
                tools: Vec::new(),
                synced_at: now,
                error: Some(format!("MCP endpoint unreachable: {}", e)),
            };
        }
    }

    // 2. MCP tools/list
    let list_payload = json!({
        "jsonrpc": "2.0",
        "id": Uuid::new_v4().to_string(),
        "method": "tools/list",
        "params": {}
    });

    let mut tools = Vec::new();
    let mut agents = Vec::new();
    let mut skills = Vec::new();

    if let Ok(resp) = client
        .post(mcp_url)
        .bearer_auth(auth_token)
        .header("Accept", "application/json")
        .json(&list_payload)
        .timeout(Duration::from_secs(12))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(v) = resp.json::<Value>().await {
                if let Some(arr) = v
                    .get("result")
                    .and_then(|r| r.get("tools"))
                    .and_then(|t| t.as_array())
                {
                    for t in arr {
                        let name = t
                            .get("name")
                            .and_then(|x| x.as_str())
                            .unwrap_or_default()
                            .to_string();
                        if name.is_empty() {
                            continue;
                        }
                        let desc = t
                            .get("description")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        if name.contains("agent") {
                            agents.push(name.clone());
                        } else if name.contains("skill") {
                            skills.push(name.clone());
                        }
                        tools.push(McpToolInfo {
                            name,
                            description: desc,
                        });
                    }
                }
            }
        }
    }

    HostedMcpCapabilities {
        connected: true,
        endpoint: mcp_url.to_string(),
        server_name: server_name.or_else(|| Some("Nefertiti Hosted Hive Mind MCP".to_string())),
        agents,
        skills,
        tools,
        synced_at: now,
        error: None,
    }
}

/// Dispatches the next Kanban backlog card into the Hosted Hive Mind FIFO Queue
/// (via MCP `enqueue_backlog_card` if MCP is connected, else HTTPS POST to `fifo_url`).
pub async fn dispatch_card_to_fifo_queue(
    client: &reqwest::Client,
    mcp_connected: bool,
    mcp_url: &str,
    fifo_url: &str,
    auth_token: &str,
    card: &KanbanCard,
) -> Result<FifoDispatchResult, String> {
    if mcp_connected {
        let mcp_call = json!({
            "jsonrpc": "2.0",
            "id": Uuid::new_v4().to_string(),
            "method": "tools/call",
            "params": {
                "name": "enqueue_backlog_card",
                "arguments": {
                    "card_id": card.id,
                    "title": card.title,
                    "description": card.description,
                    "labels": card.labels,
                    "source": "nefertiti-hive-gui"
                }
            }
        });
        if let Ok(resp) = client
            .post(mcp_url)
            .bearer_auth(auth_token)
            .json(&mcp_call)
            .timeout(Duration::from_secs(30))
            .send()
            .await
        {
            if resp.status().is_success() {
                let body: Value = resp.json().await.unwrap_or_else(|_| json!({}));
                let job_id = body
                    .get("result")
                    .and_then(|r| r.get("job_id"))
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| Some(format!("fifo-{}", &Uuid::new_v4().to_string()[..8])));
                return Ok(FifoDispatchResult {
                    status: "enqueued_via_mcp".to_string(),
                    card_id: card.id.clone(),
                    card_title: card.title.clone(),
                    fifo_job_id: job_id,
                    queue_position: body
                        .get("result")
                        .and_then(|r| r.get("queue_position"))
                        .and_then(|x| x.as_u64())
                        .map(|n| n as usize),
                    summary: format!(
                        "Card '{}' enqueued onto Hosted Hive Mind FIFO Queue via MCP.",
                        card.title
                    ),
                });
            }
        }
    }

    // Fallback: direct HTTPS FIFO queue endpoint
    let resp = client
        .post(fifo_url)
        .bearer_auth(auth_token)
        .json(&json!({
            "card_id": card.id,
            "title": card.title,
            "description": card.description,
            "labels": card.labels,
            "source": "nefertiti-hive-gui"
        }))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("Hosted Hive Mind FIFO queue unreachable ({}): {}", fifo_url, e))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(unwrap_error_body(status.as_u16(), &text));
    }

    let body: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    Ok(FifoDispatchResult {
        status: body
            .get("status")
            .and_then(|x| x.as_str())
            .unwrap_or("enqueued")
            .to_string(),
        card_id: card.id.clone(),
        card_title: card.title.clone(),
        fifo_job_id: body
            .get("job_id")
            .or_else(|| body.get("task_id"))
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        queue_position: body
            .get("queue_position")
            .and_then(|x| x.as_u64())
            .map(|n| n as usize),
        summary: format!("Card '{}' enqueued onto Hosted Hive Mind FIFO Queue.", card.title),
    })
}

pub async fn fetch_overview_from_hive(
    client: &reqwest::Client,
    backend_url: &str,
    auth_token: &str,
) -> Result<Value, String> {
    let url = format!("{}/api/admin/security/overview", backend_url.trim_end_matches('/'));
    let resp = client
        .get(&url)
        .bearer_auth(auth_token)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Hive backend at {}: {}", url, e))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(unwrap_error_body(status.as_u16(), &text));
    }
    serde_json::from_str(&text)
        .map_err(|e| format!("Invalid JSON returned by Hive security overview: {}", e))
}

pub async fn delegate_finding_to_hive(
    client: &reqwest::Client,
    backend_url: &str,
    auth_token: &str,
    finding: &LocalFinding,
) -> Result<DelegateResult, String> {
    let url = format!("{}/api/admin/security/remediate", backend_url.trim_end_matches('/'));
    let payload = json!({ "finding_id": finding.id });

    let resp = client
        .post(&url)
        .bearer_auth(auth_token)
        .json(&payload)
        .timeout(Duration::from_secs(650))
        .send()
        .await
        .map_err(|e| format!("Failed to delegate remediation to Hive: {}", e))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(unwrap_error_body(status.as_u16(), &text));
    }

    let v: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid JSON returned by Hive remediation endpoint: {}", e))?;

    Ok(DelegateResult {
        status: v
            .get("status")
            .and_then(|x| x.as_str())
            .unwrap_or("delegated")
            .to_string(),
        finding_id: v
            .get("finding_id")
            .and_then(|x| x.as_str())
            .unwrap_or(&finding.id)
            .to_string(),
        task_id: v.get("task_id").and_then(|x| x.as_str()).map(|s| s.to_string()),
        remediation_status: v
            .get("remediation_status")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        summary: v
            .get("summary")
            .or_else(|| v.get("message"))
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        vault_verified: v.get("vault_verified").and_then(|x| x.as_bool()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_state_is_strictly_offline() {
        let st = HiveBridgeState::new_local_only();
        assert!(st.local_only_mode);
        assert!(!st.paid_plan_enabled);
        assert!(!st.connected);
        assert!(st.auth_token.is_none());
    }
}
