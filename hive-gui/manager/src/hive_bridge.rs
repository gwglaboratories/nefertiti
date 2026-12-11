//! Opt-in Paid Plan Cloud Bridge — Post-Quantum ML-KEM-768 Tunnel, Hosted No-Logs LLM API,
//! Hosted Hive Mind MCP & Ephemeral FIFO Queue.
//!
//! Strictly offline (`local_only_mode = true`, `paid_plan_enabled = false`) by default.
//! Zero outbound requests are ever emitted until the user explicitly connects their Paid Plan
//! (using their anonymous Product Key from the pre-built Local Vault container, or a Bearer token).

use crate::models::{
    CloudJobUpdate, DelegateResult, FifoDispatchResult, HiveConnectionStatus,
    HostedMcpCapabilities, KanbanCard, LocalFinding, McpToolInfo,
};
use crate::pq_bridge::{decrypt_pq_response, encrypt_pq_envelope, PqBridgeState, PqSession};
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
    pub auth_mode: String, // "none" | "vault_product_key" | "bearer_token"
    pub pq: PqBridgeState,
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
            backend_url: "https://www.nefertitiai.com".to_string(),
            mcp_url: String::new(),
            fifo_queue_url: String::new(),
            auth_token: None,
            auth_mode: "none".to_string(),
            pq: PqBridgeState::new(),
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
            auth_mode: self.auth_mode.clone(),
            pq_tunnel: self.pq.status(),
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
            format!("{}/api/pq/mcp", self.backend_url.trim_end_matches('/'))
        }
    }

    pub fn effective_fifo_url(&self) -> String {
        if !self.fifo_queue_url.trim().is_empty() {
            self.fifo_queue_url.trim().trim_end_matches('/').to_string()
        } else {
            format!(
                "{}/api/pq/fifo/enqueue",
                self.backend_url.trim_end_matches('/')
            )
        }
    }

    pub fn effective_fifo_status_url(&self) -> String {
        let enqueue = self.effective_fifo_url();
        if let Some(prefix) = enqueue.strip_suffix("/enqueue") {
            format!("{}/status", prefix)
        } else {
            format!(
                "{}/api/pq/fifo/status",
                self.backend_url.trim_end_matches('/')
            )
        }
    }

    pub fn effective_chat_url(&self, custom_llm_url: &str) -> String {
        let trimmed = custom_llm_url.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            trimmed.to_string()
        } else {
            format!("{}/api/pq/chat", self.backend_url.trim_end_matches('/'))
        }
    }

    pub fn effective_email_url(&self) -> String {
        format!(
            "{}/api/pq/email/final-result",
            self.backend_url.trim_end_matches('/')
        )
    }
}

pub fn mark_synced(state: &mut HiveBridgeState) {
    state.last_sync = Some(Utc::now().to_rfc3339());
    state.last_error = None;
}

fn attach_auth_headers(
    mut req: reqwest::RequestBuilder,
    auth_token: &str,
    auth_mode: &str,
    pq_session: Option<&PqSession>,
) -> reqwest::RequestBuilder {
    req = req
        .header("X-Ephemeral-Purge", "true")
        .header("ngrok-skip-browser-warning", "1");
    if auth_mode == "vault_product_key" || auth_token.to_ascii_uppercase().starts_with("NFRT-") {
        req = req.header("X-Nefertiti-Product-Key", auth_token);
    }
    req = req.bearer_auth(auth_token);
    if let Some(sess) = pq_session {
        req = req.header("X-MLKEM-Session-Id", &sess.session_id);
    }
    req
}

/// Requests an anonymous 14-day Paid Plan trial Product Key over the ML-KEM-768 PQ tunnel
/// (zero credit card, zero email, zero personal information).
pub async fn request_anonymous_trial_key(
    client: &reqwest::Client,
    backend_url: &str,
    pq_session: &PqSession,
) -> Result<String, String> {
    let url = format!("{}/api/pq/trial/issue", backend_url.trim().trim_end_matches('/'));
    let envelope = encrypt_pq_envelope(pq_session, &json!({ "request": "14_day_trial" }))?;
    let resp = client
        .post(&url)
        .header("ngrok-skip-browser-warning", "1")
        .header("X-MLKEM-Session-Id", &pq_session.session_id)
        .json(&envelope)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("Failed to reach trial endpoint ({}): {}", url, e))?;

    let status = resp.status();
    let raw_text = resp.text().await.unwrap_or_default();
    let raw_json: Value = serde_json::from_str(&raw_text).unwrap_or_else(|_| json!({}));
    let body = decrypt_pq_response(pq_session, &raw_json).unwrap_or(raw_json);

    if !status.is_success() {
        let msg = body
            .get("error")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| unwrap_error_body(status.as_u16(), &raw_text));
        return Err(msg);
    }

    body.get("product_key")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Trial server response missing product_key".to_string())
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

/// Connects to the Hosted Hive Mind MCP server (JSON-RPC 2.0 `initialize` + `tools/list`),
/// encrypting payloads through the active ML-KEM-768 PQ tunnel when established.
pub async fn sync_hosted_mcp_capabilities(
    client: &reqwest::Client,
    mcp_url: &str,
    auth_token: &str,
    auth_mode: &str,
    pq_session: Option<&PqSession>,
) -> HostedMcpCapabilities {
    let now = Utc::now().to_rfc3339();
    let mut server_name = None;

    let init_payload = json!({
        "jsonrpc": "2.0",
        "id": Uuid::new_v4().to_string(),
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": { "pq_mlkem768": pq_session.is_some() },
            "clientInfo": {
                "name": "nefertiti-hive-gui",
                "version": "0.1.0"
            }
        }
    });

    let wire_init = match pq_session {
        Some(sess) => encrypt_pq_envelope(sess, &init_payload).unwrap_or(init_payload),
        None => init_payload,
    };

    let init_req = attach_auth_headers(
        client.post(mcp_url).header("Accept", "application/json"),
        auth_token,
        auth_mode,
        pq_session,
    )
    .json(&wire_init)
    .timeout(Duration::from_secs(12));

    match init_req.send().await {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(raw_v) = resp.json::<Value>().await {
                let v = match pq_session {
                    Some(sess) => decrypt_pq_response(sess, &raw_v).unwrap_or(raw_v),
                    None => raw_v,
                };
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

    let list_payload = json!({
        "jsonrpc": "2.0",
        "id": Uuid::new_v4().to_string(),
        "method": "tools/list",
        "params": {}
    });
    let wire_list = match pq_session {
        Some(sess) => encrypt_pq_envelope(sess, &list_payload).unwrap_or(list_payload),
        None => list_payload,
    };

    let mut tools = Vec::new();
    let mut agents = Vec::new();
    let mut skills = Vec::new();

    if let Ok(resp) = attach_auth_headers(
        client.post(mcp_url).header("Accept", "application/json"),
        auth_token,
        auth_mode,
        pq_session,
    )
    .json(&wire_list)
    .timeout(Duration::from_secs(12))
    .send()
    .await
    {
        if resp.status().is_success() {
            if let Ok(raw_v) = resp.json::<Value>().await {
                let v = match pq_session {
                    Some(sess) => decrypt_pq_response(sess, &raw_v).unwrap_or(raw_v),
                    None => raw_v,
                };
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
/// wrapped inside the ML-KEM-768 + AES-256-GCM post-quantum envelope (with `ephemeral_purge: true`).
#[allow(clippy::too_many_arguments)]
pub async fn dispatch_card_to_fifo_queue(
    client: &reqwest::Client,
    mcp_connected: bool,
    mcp_url: &str,
    fifo_url: &str,
    auth_token: &str,
    auth_mode: &str,
    pq_session: Option<&PqSession>,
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
                    "source": "nefertiti-hive-gui",
                    "ephemeral_purge_user_data": true,
                    "retain_sanitized_capabilities": true
                }
            }
        });
        let wire_body = match pq_session {
            Some(sess) => encrypt_pq_envelope(sess, &mcp_call)?,
            None => mcp_call,
        };
        if let Ok(resp) = attach_auth_headers(client.post(mcp_url), auth_token, auth_mode, pq_session)
            .json(&wire_body)
            .timeout(Duration::from_secs(30))
            .send()
            .await
        {
            if resp.status().is_success() {
                let raw_body: Value = resp.json().await.unwrap_or_else(|_| json!({}));
                let body = match pq_session {
                    Some(sess) => decrypt_pq_response(sess, &raw_body).unwrap_or(raw_body),
                    None => raw_body,
                };
                let job_id = body
                    .get("result")
                    .and_then(|r| r.get("job_id"))
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| Some(format!("fifo-{}", &Uuid::new_v4().to_string()[..8])));
                return Ok(FifoDispatchResult {
                    status: if pq_session.is_some() {
                        "enqueued_pq_mcp".to_string()
                    } else {
                        "enqueued_via_mcp".to_string()
                    },
                    card_id: card.id.clone(),
                    card_title: card.title.clone(),
                    fifo_job_id: job_id,
                    queue_position: body
                        .get("result")
                        .and_then(|r| r.get("queue_position"))
                        .and_then(|x| x.as_u64())
                        .map(|n| n as usize),
                    summary: format!(
                        "Sent '{}' to Nefertiti Cloud — running privately now (results will appear here when finished).",
                        card.title
                    ),
                });
            }
        }
    }

    let plain_payload = json!({
        "card_id": card.id,
        "title": card.title,
        "description": card.description,
        "labels": card.labels,
        "source": "nefertiti-hive-gui",
        "ephemeral_purge_user_data": true,
        "retain_sanitized_capabilities": true
    });
    let wire_payload = match pq_session {
        Some(sess) => encrypt_pq_envelope(sess, &plain_payload)?,
        None => plain_payload,
    };

    let resp = attach_auth_headers(client.post(fifo_url), auth_token, auth_mode, pq_session)
        .json(&wire_payload)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("Hosted Hive Mind FIFO queue unreachable ({}): {}", fifo_url, e))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(unwrap_error_body(status.as_u16(), &text));
    }

    let raw_body: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    let body = match pq_session {
        Some(sess) => decrypt_pq_response(sess, &raw_body).unwrap_or(raw_body),
        None => raw_body,
    };
    Ok(FifoDispatchResult {
        status: body
            .get("status")
            .and_then(|x| x.as_str())
            .unwrap_or(if pq_session.is_some() { "enqueued_pq" } else { "enqueued" })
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
        summary: format!(
            "Sent '{}' to Nefertiti Cloud — running privately now (results will appear here when finished).",
            card.title
        ),
    })
}

/// Polls `/api/pq/fifo/status` over the encrypted Post-Quantum tunnel for a running cloud task.
/// Once the task finishes (`completed` / `failed` / `paused`), the server returns the encrypted
/// result once and immediately purges it from server memory.
pub async fn poll_fifo_job_status(
    client: &reqwest::Client,
    status_url: &str,
    auth_token: &str,
    auth_mode: &str,
    pq_session: Option<&PqSession>,
    job_id: &str,
    card_id: &str,
    card_title: &str,
) -> Result<CloudJobUpdate, String> {
    let plain_payload = json!({ "job_id": job_id });
    let wire_payload = match pq_session {
        Some(sess) => encrypt_pq_envelope(sess, &plain_payload)?,
        None => plain_payload,
    };

    let resp = attach_auth_headers(client.post(status_url), auth_token, auth_mode, pq_session)
        .json(&wire_payload)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| format!("Could not check cloud task status: {}", e))?;

    let status_code = resp.status();
    if status_code == reqwest::StatusCode::NOT_FOUND {
        return Ok(CloudJobUpdate {
            job_id: job_id.to_string(),
            card_id: card_id.to_string(),
            card_title: card_title.to_string(),
            status: "not_found".to_string(),
            response: None,
            error: Some("Cloud task result already collected or expired.".to_string()),
            user_data_purged: true,
            is_final_job_result: false,
            email_sent: false,
        });
    }

    let text = resp.text().await.unwrap_or_default();
    if !status_code.is_success() {
        return Err(unwrap_error_body(status_code.as_u16(), &text));
    }

    let raw_body: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid cloud task status response: {}", e))?;
    let body = match pq_session {
        Some(sess) => decrypt_pq_response(sess, &raw_body)?,
        None => raw_body,
    };

    let job_status = body
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("running")
        .to_string();
    let response = body
        .get("response")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let error = body
        .get("error")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let purged = body
        .get("user_data_purged")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    Ok(CloudJobUpdate {
        job_id: job_id.to_string(),
        card_id: card_id.to_string(),
        card_title: card_title.to_string(),
        status: job_status,
        response,
        error,
        user_data_purged: purged,
        is_final_job_result: false,
        email_sent: false,
    })
}

/// Merges multiple completed step results from a single multi-card job into ONE clean,
/// cohesive final answer via the ephemeral No-Logs Cloud AI (falling back cleanly to a
/// structured Markdown merge locally if the synthesis call is unavailable).
#[allow(clippy::too_many_arguments)]
pub async fn synthesize_final_job_result(
    client: &reqwest::Client,
    chat_url: &str,
    model: &str,
    auth_token: &str,
    auth_mode: &str,
    pq_session: Option<&PqSession>,
    original_goal: &str,
    step_outputs: &[(String, String)],
) -> String {
    let mut fallback = String::new();
    let mut compiled = String::new();
    for (idx, (title, body)) in step_outputs.iter().enumerate() {
        let trimmed = body.trim();
        fallback.push_str(&format!("#### {}. {}\n\n{}\n\n", idx + 1, title, trimmed));
        compiled.push_str(&format!("--- Step {}: {} ---\n{}\n\n", idx + 1, title, trimmed));
    }

    if step_outputs.len() <= 1 {
        return step_outputs
            .first()
            .map(|(_, b)| b.trim().to_string())
            .unwrap_or_else(|| "Job completed.".to_string());
    }

    let synthesis_prompt = format!(
        "The user's original goal was:\n{}\n\nAll {} task steps have now finished. Below are the completed step outputs:\n\n{}\nCombine these into ONE clear, well-structured final response in Markdown that directly answers the user's original goal. Do not repeat raw step boilerplate or mention internal task cards.",
        original_goal,
        step_outputs.len(),
        compiled
    );

    let plain_payload = json!({
        "model": model,
        "messages": [
            {
                "role": "system",
                "content": "You produce a single, polished, final answer for the user by synthesizing completed work cleanly in Markdown."
            },
            {
                "role": "user",
                "content": synthesis_prompt
            }
        ],
        "temperature": 0.2
    });

    let wire_payload = match pq_session {
        Some(sess) => match encrypt_pq_envelope(sess, &plain_payload) {
            Ok(env) => env,
            Err(_) => return fallback.trim().to_string(),
        },
        None => plain_payload,
    };

    if let Ok(resp) = attach_auth_headers(client.post(chat_url), auth_token, auth_mode, pq_session)
        .json(&wire_payload)
        .timeout(Duration::from_secs(45))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(raw_body) = resp.json::<Value>().await {
                let body = match pq_session {
                    Some(sess) => decrypt_pq_response(sess, &raw_body).unwrap_or(raw_body),
                    None => raw_body,
                };
                if let Some(reply) = body
                    .get("response")
                    .and_then(|v| v.as_str())
                    .or_else(|| {
                        body.get("choices")
                            .and_then(|c| c.get(0))
                            .and_then(|c| c.get("message"))
                            .and_then(|m| m.get("content"))
                            .and_then(|v| v.as_str())
                    })
                {
                    let clean = reply.trim();
                    if !clean.is_empty() {
                        return clean.to_string();
                    }
                }
            }
        }
    }

    fallback.trim().to_string()
}

/// Sends ONLY the final completed job result to the user's opted-in email address via the
/// encrypted ephemeral backend endpoint (`/api/pq/email/final-result`).
#[allow(clippy::too_many_arguments)]
pub async fn send_final_result_email(
    client: &reqwest::Client,
    email_url: &str,
    auth_token: &str,
    auth_mode: &str,
    pq_session: Option<&PqSession>,
    recipient_email: &str,
    task_title: &str,
    final_result: &str,
    completed_steps: &[String],
) -> Result<bool, String> {
    let clean_email = recipient_email.trim();
    if clean_email.is_empty() || !clean_email.contains('@') || !clean_email.contains('.') {
        return Err("Invalid notification email address.".to_string());
    }

    let plain_payload = json!({
        "recipient_email": clean_email,
        "task_title": task_title,
        "final_result": final_result,
        "completed_steps": completed_steps,
    });
    let wire_payload = match pq_session {
        Some(sess) => encrypt_pq_envelope(sess, &plain_payload)?,
        None => plain_payload,
    };

    let resp = attach_auth_headers(client.post(email_url), auth_token, auth_mode, pq_session)
        .json(&wire_payload)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| format!("Failed to reach email delivery service: {}", e))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(unwrap_error_body(status.as_u16(), &text));
    }
    let raw_body: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    let body = match pq_session {
        Some(sess) => decrypt_pq_response(sess, &raw_body).unwrap_or(raw_body),
        None => raw_body,
    };
    Ok(body.get("sent").and_then(|v| v.as_bool()).unwrap_or(true))
}

pub async fn fetch_overview_from_hive(
    client: &reqwest::Client,
    backend_url: &str,
    auth_token: &str,
    auth_mode: &str,
) -> Result<Value, String> {
    let url = format!("{}/api/admin/security/overview", backend_url.trim_end_matches('/'));
    let resp = attach_auth_headers(client.get(&url), auth_token, auth_mode, None)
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
    auth_mode: &str,
    finding: &LocalFinding,
) -> Result<DelegateResult, String> {
    let url = format!("{}/api/admin/security/remediate", backend_url.trim_end_matches('/'));
    let payload = json!({ "finding_id": finding.id });

    let resp = attach_auth_headers(client.post(&url), auth_token, auth_mode, None)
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
        assert!(!st.pq.is_valid());
    }
}
