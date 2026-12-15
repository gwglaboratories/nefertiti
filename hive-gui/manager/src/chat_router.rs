//! Offline-By-Default Chat Router & Queen Goal Confirmation Engine (Hive GUI).
//!
//! - Offline default: routes chat strictly to a local LLM (`127.0.0.1:11434` Ollama or local
//!   OpenAI-compatible endpoint). Never sends outbound internet requests in Local-Only Mode.
//! - Paid Plan (opt-in): routes chat to the configured Hosted No-Logs LLM API with Bearer auth.
//! - Smart Goal Detection: identifies multi-step actionable goals and proposes a structured
//!   Queen Goal Confirmation (`GoalConfirmationRequest`) for Local Vault credential checks
//!   and Routa Kanban card decomposition.

use crate::models::{AppSettings, ChatMessage, ChatReply};
use crate::pq_bridge::{decrypt_pq_response, encrypt_pq_envelope, PqSession};
use crate::routa_manager::build_goal_confirmation;
use chrono::Utc;
use serde_json::{json, Value};
use uuid::Uuid;

pub fn should_propose_hive_goal(prompt: &str) -> bool {
    let clean = prompt.trim();
    let lower = clean.to_ascii_lowercase();
    if clean.len() < 24 {
        return false;
    }
    let multi_clause = clean.contains('\n') || clean.contains(';') || lower.contains(" and then ");
    let goal_verbs = [
        "build ",
        "create ",
        "deploy ",
        "audit ",
        "automate ",
        "research ",
        "generate a report",
        "deliverable",
        "remediate ",
        "scan and fix",
        "delegate ",
        "kanban",
    ];
    let has_verb = goal_verbs.iter().any(|v| lower.contains(v));
    multi_clause || (has_verb && clean.len() >= 40)
}

#[allow(clippy::too_many_arguments)]
pub async fn route_chat_message(
    client: &reqwest::Client,
    settings: &AppSettings,
    paid_auth_token: Option<&str>,
    paid_auth_mode: &str,
    pq_session: Option<&PqSession>,
    history: &[ChatMessage],
    user_prompt: &str,
    force_hive_goal: bool,
) -> Result<ChatReply, String> {
    let prompt = user_prompt.trim();
    if prompt.is_empty() {
        return Err("Message cannot be empty.".to_string());
    }

    // 1. Task Plan confirmation path — only when user explicitly clicks "Plan as Tasks"
    // so normal chat never gets trapped in a repeating confirmation loop.
    if force_hive_goal {
        let proposal = build_goal_confirmation(prompt);
        let cred_note = if proposal.required_credentials.is_empty() {
            "No external credentials appear to be required.".to_string()
        } else {
            format!(
                "Detected potential credentials needed: **{}** — verify they are stored in your Local Encrypted Vault before delegating.",
                proposal.required_credentials.join(", ")
            )
        };
        let reply_text = format!(
            "Here's a suggested **{}‑step plan** for your request.\n\n{}\n\nReview the steps below and click **Add Steps to Task Board** when you're ready.",
            proposal.suggested_steps.len(),
            cred_note
        );
        let msg = ChatMessage {
            id: Uuid::new_v4().to_string(),
            role: "assistant".to_string(),
            content: reply_text,
            timestamp: Utc::now().to_rfc3339(),
            route: "hive_goal_confirm".to_string(),
            goal_proposal: Some(proposal.clone()),
            laya_diagnostic: None,
            research_diagnostic: None,
            guardrail_diagnostic: None,
        };
        return Ok(ChatReply {
            message: msg,
            goal_proposal: Some(proposal),
            provider_used: "Queen Goal Confirmation (Local)".to_string(),
        });
    }

    // 2. Paid Plan Hosted No-Logs LLM API (opt-in only)
    if settings.paid_plan_enabled && !settings.local_only_mode {
        let base = if !settings.hosted_llm_api_url.trim().is_empty() {
            settings.hosted_llm_api_url.trim().trim_end_matches('/').to_string()
        } else {
            format!(
                "{}/api/pq/chat",
                settings.hive_backend_url.trim().trim_end_matches('/')
            )
        };
        let token = paid_auth_token
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| {
                "Your Cloud Plan isn't connected yet. Open the Cloud Plan tab to sign in with your product key or start a 14-day free trial."
                    .to_string()
            })?;

        let content = call_openai_compatible(
            client,
            &base,
            Some(token),
            paid_auth_mode,
            pq_session,
            &settings.hosted_llm_model,
            history,
            prompt,
        )
        .await?;

        let msg = ChatMessage {
            id: Uuid::new_v4().to_string(),
            role: "assistant".to_string(),
            content,
            timestamp: Utc::now().to_rfc3339(),
            route: if pq_session.is_some() {
                "paid_pq_no_logs_api".to_string()
            } else {
                "paid_no_logs_api".to_string()
            },
            goal_proposal: None,
            laya_diagnostic: None,
            research_diagnostic: None,
            guardrail_diagnostic: None,
        };
        return Ok(ChatReply {
            message: msg,
            goal_proposal: None,
            provider_used: format!(
                "Hosted No-Logs API{} ({})",
                if pq_session.is_some() { " [ML-KEM-768 PQ]" } else { "" },
                settings.hosted_llm_model
            ),
        });
    }

    // 3. Offline Default — Local LLM (127.0.0.1 Ollama or local OpenAI-compatible server)
    let local_base = settings.local_llm_url.trim().trim_end_matches('/');
    if local_base.is_empty() {
        return Err("Local LLM URL is not configured in Settings.".to_string());
    }

    let local_result = if local_base.contains("/v1/chat/completions") {
        call_openai_compatible(
            client,
            local_base,
            None,
            "none",
            None,
            &settings.local_llm_model,
            history,
            prompt,
        )
        .await
    } else {
        // Try Ollama native /api/chat first, then OpenAI-compatible /v1/chat/completions
        match call_ollama_chat(client, local_base, &settings.local_llm_model, history, prompt).await
        {
            Ok(text) => Ok(text),
            Err(ollama_err) => {
                let compat_url = format!("{}/v1/chat/completions", local_base);
                call_openai_compatible(
                    client,
                    &compat_url,
                    None,
                    "none",
                    None,
                    &settings.local_llm_model,
                    history,
                    prompt,
                )
                .await
                .map_err(|_| ollama_err)
            }
        }
    };

    match local_result {
        Ok(content) => {
            let msg = ChatMessage {
                id: Uuid::new_v4().to_string(),
                role: "assistant".to_string(),
                content,
                timestamp: Utc::now().to_rfc3339(),
                route: "offline_local_llm".to_string(),
                goal_proposal: None,
                laya_diagnostic: None,
                research_diagnostic: None,
                guardrail_diagnostic: None,
            };
            Ok(ChatReply {
                message: msg,
                goal_proposal: None,
                provider_used: format!("Local Offline LLM ({})", settings.local_llm_model),
            })
        }
        Err(err) => {
            // Return an honest offline notice — NEVER silently leak to external cloud APIs!
            let fallback = format!(
                "No local AI model is running on this computer right now ({}).\n\nBecause Nefertiti stays **Offline by Default**, nothing was sent to the internet.\n\n- Start a local model on your PC (for example, install Ollama and run `ollama run {}`), **or**\n- Click **Plan as Tasks** to turn your request into a checklist on your Task Board, **or**\n- Open the **Cloud Plan** tab to connect a Product Key or start a free 14-day trial.",
                err, settings.local_llm_model
            );
            let msg = ChatMessage {
                id: Uuid::new_v4().to_string(),
                role: "assistant".to_string(),
                content: fallback,
                timestamp: Utc::now().to_rfc3339(),
                route: "offline_local_llm".to_string(),
                goal_proposal: None,
                laya_diagnostic: None,
                research_diagnostic: None,
                guardrail_diagnostic: None,
            };
            Ok(ChatReply {
                message: msg,
                goal_proposal: None,
                provider_used: "Offline Mode (Local LLM Not Running)".to_string(),
            })
        }
    }
}

async fn call_ollama_chat(
    client: &reqwest::Client,
    base_url: &str,
    model: &str,
    history: &[ChatMessage],
    prompt: &str,
) -> Result<String, String> {
    let url = format!("{}/api/chat", base_url);
    let mut messages = vec![json!({
        "role": "system",
        "content": "You are NefertitiAI running locally inside the offline Hive GUI desktop app. Be concise, accurate, and privacy-respecting."
    })];
    for m in history.iter().rev().take(12).rev() {
        if m.role == "user" || m.role == "assistant" {
            messages.push(json!({ "role": m.role, "content": m.content }));
        }
    }
    messages.push(json!({ "role": "user", "content": prompt }));

    let resp = client
        .post(&url)
        .json(&json!({
            "model": model,
            "messages": messages,
            "stream": false
        }))
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| format!("connection error: {}", e))?;

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("HTTP {}: {}", code, body));
    }

    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("invalid Ollama JSON: {}", e))?;
    body.get("message")
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "Ollama response missing message.content".to_string())
}

#[allow(clippy::too_many_arguments)]
async fn call_openai_compatible(
    client: &reqwest::Client,
    endpoint: &str,
    bearer_token: Option<&str>,
    auth_mode: &str,
    pq_session: Option<&PqSession>,
    model: &str,
    history: &[ChatMessage],
    prompt: &str,
) -> Result<String, String> {
    let mut messages = vec![json!({
        "role": "system",
        "content": "You are NefertitiAI inside the Hive GUI desktop app. Be concise, clear, and helpful."
    })];
    for m in history.iter().rev().take(12).rev() {
        if m.role == "user" || m.role == "assistant" {
            messages.push(json!({ "role": m.role, "content": m.content }));
        }
    }
    messages.push(json!({ "role": "user", "content": prompt }));

    let plain_body = json!({
        "model": model,
        "messages": messages,
        "temperature": 0.3,
        "ephemeral_purge": true
    });
    let wire_body = match pq_session {
        Some(sess) => encrypt_pq_envelope(sess, &plain_body)?,
        None => plain_body,
    };

    let mut req = client
        .post(endpoint)
        .header("X-Ephemeral-Purge", "true")
        .header("ngrok-skip-browser-warning", "1")
        .json(&wire_body)
        .timeout(std::time::Duration::from_secs(90));

    if let Some(tok) = bearer_token {
        if auth_mode == "vault_product_key" || tok.to_ascii_uppercase().starts_with("NFRT-") {
            req = req.header("X-Nefertiti-Product-Key", tok);
        }
        req = req.bearer_auth(tok);
    }
    if let Some(sess) = pq_session {
        req = req.header("X-MLKEM-Session-Id", &sess.session_id);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("LLM API unreachable: {}", e))?;
    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        if code == 401 {
            return Err(
                "Your product key wasn't recognized or has expired. Open Cloud Plan to check your key or start a 14-day free trial."
                    .to_string(),
            );
        }
        return Err(format!("Could not reach Private Cloud AI (HTTP {}): {}", code, body));
    }
    let raw_body: Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid LLM response JSON: {}", e))?;
    let body = match pq_session {
        Some(sess) => decrypt_pq_response(sess, &raw_body)?,
        None => raw_body,
    };
    body.get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c0| c0.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|s| s.as_str())
        .or_else(|| body.get("response").and_then(|s| s.as_str()))
        .map(|s| s.to_string())
        .ok_or_else(|| "LLM API response missing choices[0].message.content".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_smart_goal_detection() {
        assert!(!should_propose_hive_goal("Hi there!"));
        assert!(!should_propose_hive_goal("What is TCP?"));
        assert!(should_propose_hive_goal(
            "Audit our local firewall rules and then generate a report with remediation steps"
        ));
    }
}
