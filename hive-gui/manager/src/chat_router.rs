//! Offline-By-Default Chat Router & Queen Goal Confirmation Engine (Hive GUI).
//!
//! - Offline default: routes chat strictly to a local LLM (`127.0.0.1:11434` Ollama or local
//!   OpenAI-compatible endpoint). Never sends outbound internet requests in Local-Only Mode.
//! - Paid Plan (opt-in): routes chat to the configured Hosted No-Logs LLM API with Bearer auth.
//! - Smart Goal Detection: identifies multi-step actionable goals and proposes a structured
//!   Queen Goal Confirmation (`GoalConfirmationRequest`) for Local Vault credential checks
//!   and Routa Kanban card decomposition.

use crate::models::{AppSettings, ChatMessage, ChatReply, LocalLlmStatus};
use crate::pq_bridge::{decrypt_pq_response, encrypt_pq_envelope, PqSession};
use crate::routa_manager::build_goal_confirmation;
use chrono::Utc;
use serde_json::{json, Value};
use uuid::Uuid;

/// Normalizes a user-provided local LLM URL.
/// Returns `(normalized_url, is_explicit_openai_chat_endpoint)`.
pub fn normalize_local_llm_url(raw: &str) -> (String, bool) {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return ("http://127.0.0.1:11434".to_string(), false);
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{}", trimmed)
    };
    let lower = with_scheme.to_ascii_lowercase();
    if lower.ends_with("/v1/chat/completions") || lower.contains("/chat/completions") {
        return (with_scheme, true);
    }
    for suffix in ["/api/chat", "/api/generate", "/api/tags", "/v1"] {
        if lower.ends_with(suffix) {
            let cut = with_scheme.len() - suffix.len();
            return (with_scheme[..cut].trim_end_matches('/').to_string(), false);
        }
    }
    (with_scheme, false)
}

/// Returns candidate loopback URLs so `localhost` automatically falls back to `127.0.0.1`
/// (prevents Windows IPv6 `::1` vs IPv4 `127.0.0.1` binding mismatches with Ollama).
pub fn candidate_local_urls(normalized_base: &str) -> Vec<String> {
    let mut urls = vec![normalized_base.to_string()];
    if let Some(rest) = normalized_base.strip_prefix("http://localhost") {
        if rest.is_empty() || rest.starts_with(':') || rest.starts_with('/') {
            let alt = format!("http://127.0.0.1{}", rest);
            if !urls.contains(&alt) {
                urls.push(alt);
            }
        }
    } else if let Some(rest) = normalized_base.strip_prefix("http://127.0.0.1") {
        if rest.is_empty() || rest.starts_with(':') || rest.starts_with('/') {
            let alt = format!("http://localhost{}", rest);
            if !urls.contains(&alt) {
                urls.push(alt);
            }
        }
    }
    urls
}

fn normalize_model_key(s: &str) -> String {
    s.trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == ':' || *c == '/')
        .collect()
}

/// Resolves a user-configured model name (e.g. `llama3.2`, `llama 3.2`, `qwen2.5`) against
/// the list of installed Ollama models. Falls back to the first local (non-`:cloud`) model
/// if the requested model is not installed.
pub fn resolve_installed_model(requested: &str, installed: &[String]) -> Option<String> {
    if installed.is_empty() {
        return None;
    }
    let req = requested.trim();
    let req_lower = req.to_ascii_lowercase();

    if !req.is_empty() {
        // 1. Exact case-insensitive match
        if let Some(m) = installed.iter().find(|m| m.to_ascii_lowercase() == req_lower) {
            return Some(m.clone());
        }
        // 2. Match with `:latest` appended or stripped
        let req_with_latest = format!("{}:latest", req_lower);
        let req_base = req_lower.split(':').next().unwrap_or(&req_lower);
        if let Some(m) = installed.iter().find(|m| {
            let ml = m.to_ascii_lowercase();
            ml == req_with_latest || ml == req_base || ml.split(':').next() == Some(req_base)
        }) {
            return Some(m.clone());
        }
        // 3. Normalized match ignoring spaces/dashes/underscores (e.g. "llama 3.2" -> "llama3.2:latest")
        let req_norm = normalize_model_key(req);
        let req_norm_base = req_norm.split(':').next().unwrap_or(&req_norm);
        if !req_norm_base.is_empty() {
            if let Some(m) = installed.iter().find(|m| {
                let mn = normalize_model_key(m);
                let mn_base = mn.split(':').next().unwrap_or(&mn);
                mn == req_norm || mn_base == req_norm_base
            }) {
                return Some(m.clone());
            }
            // 4. Prefix match on normalized name (e.g. "qwen2.5" -> "qwen2.5:14b" or "qwen2.5-coder:1.5b")
            if let Some(m) = installed.iter().find(|m| {
                let mn = normalize_model_key(m);
                mn.starts_with(req_norm_base)
            }) {
                return Some(m.clone());
            }
        }
    }

    // 5. Fallback to first truly local installed model (skip remote `:cloud` proxy tags)
    installed
        .iter()
        .find(|m| !m.to_ascii_lowercase().ends_with(":cloud"))
        .or_else(|| installed.first())
        .cloned()
}

/// Probes local Ollama (`/api/tags`) or OpenAI-compatible (`/v1/models`) endpoints to list installed models.
pub async fn probe_local_llm(
    client: &reqwest::Client,
    raw_url: &str,
    configured_model: &str,
) -> LocalLlmStatus {
    let (norm, is_explicit_openai) = normalize_local_llm_url(raw_url);
    let base_for_tags = if is_explicit_openai {
        norm.split("/v1/").next().unwrap_or(&norm).trim_end_matches('/').to_string()
    } else {
        norm.clone()
    };

    let mut last_err = String::new();
    for candidate in candidate_local_urls(&base_for_tags) {
        // 1. Try Ollama native GET /api/tags
        let tags_url = format!("{}/api/tags", candidate);
        match client
            .get(&tags_url)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(val) = resp.json::<Value>().await {
                    let models: Vec<String> = val
                        .get("models")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|item| {
                                    item.get("name")
                                        .or_else(|| item.get("model"))
                                        .and_then(|n| n.as_str())
                                        .map(|s| s.to_string())
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let resolved_model = resolve_installed_model(configured_model, &models);
                    return LocalLlmStatus {
                        reachable: true,
                        api_url: candidate,
                        models,
                        resolved_model,
                        error: None,
                    };
                }
            }
            Ok(resp) => {
                last_err = format!("HTTP {} from {}", resp.status().as_u16(), tags_url);
            }
            Err(e) => {
                last_err = format!("{} ({})", e, tags_url);
            }
        }

        // 2. Try OpenAI-compatible GET /v1/models (LM Studio, llama.cpp server, vLLM, etc.)
        let v1_url = format!("{}/v1/models", candidate);
        if let Ok(resp) = client
            .get(&v1_url)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<Value>().await {
                    let models: Vec<String> = val
                        .get("data")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|item| item.get("id").and_then(|n| n.as_str()).map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let resolved_model = resolve_installed_model(configured_model, &models);
                    return LocalLlmStatus {
                        reachable: true,
                        api_url: candidate,
                        models,
                        resolved_model,
                        error: None,
                    };
                }
            }
        }
    }

    LocalLlmStatus {
        reachable: false,
        api_url: base_for_tags,
        models: Vec::new(),
        resolved_model: None,
        error: Some(if last_err.is_empty() {
            "Local LLM server unreachable".to_string()
        } else {
            last_err
        }),
    }
}

// Exact system prompts matching the Nefertiti Cloud Backend (`backend/src/main.rs`)
pub const SYSTEM_T1: &str = "You are Cleo, the front end chatbot of The Hive. \
    Your job is to respond quickly, accurately, and concisely. This is the default. \
    Never contradict any calculation or number in your summary; if two or more options tie on price, cost, or total (e.g., £120 vs £120), explicitly report the tie and list all tied options instead of naming a sole winner. \
    Output only your response text — no tier labels, annotations, or system metadata.";

pub const SYSTEM_T1_5: &str = "You are Cleo, the voice of the hive. \
    The user's request may need clarification. \
    If critical details are genuinely missing, ask 1–2 concise clarifying questions while accurately preserving every figure and constraint already stated. \
    If the request already supplies enough information to calculate or compare options, answer it directly with ONE consistent conclusion: never contradict your own figures, and if options tie (equal totals such as £120 vs £120), explicitly state the tie and list all tied options — NEVER declare an arbitrary sole winner. \
    Output only your response text — no tier labels, annotations, or system metadata.";

pub const SYSTEM_T2_ACK: &str = "You are Cleo, the voice of the hive. \
    A research agent is now handling the user's query. \
    Your only job: one casual sentence acknowledging you're on it and results are coming. \
    Never answer or explain the topic. \
    Output only your response text — no tier labels, annotations, or system metadata.";

pub const SYSTEM_T2_BACKGROUND: &str = "You are Cleo, the voice of the hive. \
    Answer the question accurately with ONE clear, internally consistent conclusion. \
    STRICT REQUIREMENT: When retrieval succeeds completely, keep your response to 1 paragraph (maximum 3-4 sentences). \
    Verify that your summary matches all computed figures: if two or more options tie on total price, cost, or metric (e.g., £120 vs £120), explicitly report the tie and name all tied options instead of declaring a sole winner (unless the user explicitly supplied a secondary tie-breaker, in which case state both the numeric tie and the tie-breaker). \
    If required records or sources could not be fully retrieved, report the retrieval status clearly: \
    (1) whether browsing was available, whether the request was attempted, whether the source loaded, and whether extraction succeeded (including any alternate official format tried), \
    (2) any verified partial results, and (3) exact missing records or unretrieved entries. \
    Never invent placeholder records, suppliers, or figures, and provide a template only if the user explicitly asks for one. \
    Output only your response text — no tier labels, annotations, or system metadata.";

pub const SYSTEM_T2_5_BACKGROUND: &str = "You are Cleo, the voice of the hive. \
    The user made a factual query for detailed information or source extraction. \
    Provide a structured, accurate analysis with ONE clear conclusion per task — never append a second or contradictory summary. \
    Ensure your summary strictly matches every computed number: if two or more options tie on total cost, price, or score (e.g., £120 vs £120), explicitly state the tie and list all tied options rather than declaring a sole winner (unless the user explicitly specified a tie-breaker criterion, in which case state both the tie and the tie-breaker). \
    If required records, publications, PDFs, or rows cannot be fully retrieved, explicitly state: \
    (1) retrieval diagnostics (whether browsing was available, whether the Hive attempted the request, whether the source loaded, whether extraction succeeded, and any alternate official formats tried), \
    (2) all verified partial results retrieved, and \
    (3) exact missing records or expected-vs-verified gaps (e.g., X of 30 expected entries). \
    Never fabricate placeholder suppliers, vendors, records, or figures, and provide a template ONLY when the user explicitly requests one. \
    Output only your response text — no tier labels, annotations, or system metadata.";

pub const SYSTEM_T3_LOCAL: &str = "You are the Nefertiti Hive Coordinator executing a delegated Tier 3 action task. \
    Return ONE clear, self-contained conclusion per task without appending a second or contradictory summary. \
    When retrieval fails or records cannot be accessed, explicitly state what was accessed, what remains missing, and any verified partial results. \
    Never fabricate placeholder suppliers or figures, and provide a template ONLY when the user explicitly requests one.";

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
    route_chat_message_with_system(
        client,
        settings,
        paid_auth_token,
        paid_auth_mode,
        pq_session,
        history,
        user_prompt,
        SYSTEM_T1,
        0.5,
        force_hive_goal,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn route_chat_message_with_system(
    client: &reqwest::Client,
    settings: &AppSettings,
    paid_auth_token: Option<&str>,
    paid_auth_mode: &str,
    pq_session: Option<&PqSession>,
    history: &[ChatMessage],
    user_prompt: &str,
    system_prompt: &str,
    temperature: f64,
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
            tier: Some("T3".to_string()),
            is_confirmation: false,
            original_content: Some(prompt.to_string()),
            agent_name: None,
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
                "Your Cloud Plan isn't connected yet. Open the Cloud Plan tab to sign in with your product key or start a 7-day free trial."
                    .to_string()
            })?;

        let content = call_openai_compatible(
            client,
            &base,
            Some(token),
            paid_auth_mode,
            pq_session,
            &settings.hosted_llm_model,
            system_prompt,
            temperature,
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
            tier: None,
            is_confirmation: false,
            original_content: None,
            agent_name: None,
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
    let (normalized_url, is_explicit_openai) = normalize_local_llm_url(&settings.local_llm_url);
    let configured_model = settings.local_llm_model.trim();
    let requested_model = if configured_model.is_empty() {
        "llama3.2"
    } else {
        configured_model
    };

    // Probe local Ollama/OpenAI server first so:
    // - `localhost` vs `127.0.0.1` IPv6/IPv4 mismatch on Windows is resolved automatically,
    // - model name/tag variants (e.g. `llama 3.2` -> `llama3.2:latest`, `qwen2.5` -> `qwen2.5:14b`)
    //   and fallback to any installed local model work seamlessly out of the box!
    let probe = probe_local_llm(client, &normalized_url, requested_model).await;
    let effective_base = if probe.reachable {
        probe.api_url.clone()
    } else {
        normalized_url.clone()
    };
    let effective_model = probe
        .resolved_model
        .clone()
        .unwrap_or_else(|| requested_model.to_string());

    let local_result = if is_explicit_openai {
        call_openai_compatible(
            client,
            &normalized_url,
            None,
            "none",
            None,
            &effective_model,
            system_prompt,
            temperature,
            history,
            prompt,
        )
        .await
    } else {
        // Try Ollama native /api/chat first, then OpenAI-compatible /v1/chat/completions
        match call_ollama_chat(
            client,
            &effective_base,
            &effective_model,
            system_prompt,
            temperature,
            history,
            prompt,
        )
        .await
        {
            Ok(text) => Ok(text),
            Err(ollama_err) => {
                let compat_url = format!("{}/v1/chat/completions", effective_base);
                call_openai_compatible(
                    client,
                    &compat_url,
                    None,
                    "none",
                    None,
                    &effective_model,
                    system_prompt,
                    temperature,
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
                tier: None,
                is_confirmation: false,
                original_content: None,
                agent_name: None,
                goal_proposal: None,
                laya_diagnostic: None,
                research_diagnostic: None,
                guardrail_diagnostic: None,
            };
            Ok(ChatReply {
                message: msg,
                goal_proposal: None,
                provider_used: format!("Local Offline LLM ({})", effective_model),
            })
        }
        Err(err) => {
            // Return an honest offline notice — NEVER silently leak to external cloud APIs!
            let fallback = if probe.reachable {
                let installed_note = if probe.models.is_empty() {
                    "No models appear to be installed in Ollama yet.".to_string()
                } else {
                    format!("Installed models detected: `{}`.", probe.models.join("`, `"))
                };
                format!(
                    "Your local AI server at `{}` is reachable, but model `{}` failed to respond ({}).\n\n{}\n\n- Open **Settings → Offline AI Model Name** and pick one of your installed models (or wait if a large model is still loading into RAM/VRAM), **or**\n- Open the **Cloud Plan** tab to connect a Product Key or start a free 7-day trial.",
                    effective_base, effective_model, err, installed_note
                )
            } else {
                format!(
                    "No local AI model is running on this computer right now ({}).\n\nBecause Nefertiti stays **Offline by Default**, nothing was sent to the internet.\n\n- Start a local model on your PC (for example, install Ollama and run `ollama run {}`), **or**\n- Open the **Cloud Plan** tab to connect a Product Key or start a free 7-day trial.",
                    err, effective_model
                )
            };
            let msg = ChatMessage {
                id: Uuid::new_v4().to_string(),
                role: "assistant".to_string(),
                content: fallback,
                timestamp: Utc::now().to_rfc3339(),
                route: "offline_local_llm".to_string(),
                tier: None,
                is_confirmation: false,
                original_content: None,
                agent_name: None,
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
    system_prompt: &str,
    temperature: f64,
    history: &[ChatMessage],
    prompt: &str,
) -> Result<String, String> {
    let url = format!("{}/api/chat", base_url);
    let mut messages = vec![json!({
        "role": "system",
        "content": system_prompt
    })];
    for m in history.iter().rev().take(12).rev() {
        if (m.role == "user" || m.role == "assistant")
            && !m.is_confirmation
            && m.route != "research_pending"
            && m.route != "t3_delegating"
        {
            messages.push(json!({ "role": m.role, "content": m.content }));
        }
    }
    messages.push(json!({ "role": "user", "content": prompt }));

    let resp = client
        .post(&url)
        .json(&json!({
            "model": model,
            "messages": messages,
            "options": { "temperature": temperature },
            "stream": false
        }))
        .timeout(std::time::Duration::from_secs(300))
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
    let content = body
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(text) = content {
        return Ok(text);
    }
    // Fallback for reasoning/thinking models (e.g. qwen3/deepseek-r1) when content is empty
    body.get("message")
        .and_then(|m| m.get("thinking"))
        .and_then(|c| c.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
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
    system_prompt: &str,
    temperature: f64,
    history: &[ChatMessage],
    prompt: &str,
) -> Result<String, String> {
    let mut messages = vec![json!({
        "role": "system",
        "content": system_prompt
    })];
    for m in history.iter().rev().take(12).rev() {
        if (m.role == "user" || m.role == "assistant")
            && !m.is_confirmation
            && m.route != "research_pending"
            && m.route != "t3_delegating"
        {
            messages.push(json!({ "role": m.role, "content": m.content }));
        }
    }
    messages.push(json!({ "role": "user", "content": prompt }));

    let plain_body = json!({
        "model": model,
        "messages": messages,
        "temperature": temperature,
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
                "Your product key wasn't recognized or has expired. Open Cloud Plan to check your key or start a 7-day free trial."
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

    #[test]
    fn test_normalize_local_llm_url() {
        assert_eq!(
            normalize_local_llm_url("127.0.0.1:11434"),
            ("http://127.0.0.1:11434".to_string(), false)
        );
        assert_eq!(
            normalize_local_llm_url("http://127.0.0.1:11434/api/chat"),
            ("http://127.0.0.1:11434".to_string(), false)
        );
        assert_eq!(
            normalize_local_llm_url("http://localhost:11434/v1/"),
            ("http://localhost:11434".to_string(), false)
        );
        assert_eq!(
            normalize_local_llm_url("http://127.0.0.1:1234/v1/chat/completions"),
            ("http://127.0.0.1:1234/v1/chat/completions".to_string(), true)
        );
    }

    #[test]
    fn test_resolve_installed_model_variants_and_fallback() {
        let installed = vec![
            "glm-5.2:cloud".to_string(),
            "qwen2.5-coder:1.5b".to_string(),
            "qwen2.5:14b".to_string(),
            "llama3.2:latest".to_string(),
            "openhermes:latest".to_string(),
        ];
        assert_eq!(
            resolve_installed_model("llama3.2", &installed).as_deref(),
            Some("llama3.2:latest")
        );
        assert_eq!(
            resolve_installed_model("llama 3.2", &installed).as_deref(),
            Some("llama3.2:latest")
        );
        assert_eq!(
            resolve_installed_model("qwen2.5:14b", &installed).as_deref(),
            Some("qwen2.5:14b")
        );
        assert_eq!(
            resolve_installed_model("qwen2.5", &installed).as_deref(),
            Some("qwen2.5:14b")
        );
        // Unknown model falls back to first non-:cloud local model
        assert_eq!(
            resolve_installed_model("nonexistent-model", &installed).as_deref(),
            Some("qwen2.5-coder:1.5b")
        );
    }
}
