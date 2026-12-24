//! Post-Quantum Paid Plan Bridge (Server Side — ML-KEM-768 + AES-256-GCM).
//!
//! Provides the four endpoints that connect the downloadable `hive-gui` desktop app
//! to the hosted Nefertiti backend through `https://www.nefertitiai.com/api/pq/*`:
//! - `POST /api/pq/trial/issue`  — Legacy anonymous trial endpoint (disabled; 7-day Polar trials use website billing)
//! - `POST /api/pq/chat`         — Ephemeral No-Logs LLM API pass-through (zero DB/log writes)
//! - `POST /api/pq/mcp`          — Hosted Hive Mind MCP server (`initialize`, `tools/list`, `tools/call`)
//! - `POST /api/pq/fifo/enqueue` — Ephemeral Hosted Hive Mind FIFO Backlog Queue submission
//! - `POST /api/pq/fifo/status`  — Fetch-once encrypted FIFO job status/result (purged on read)
//!
//! Privacy guarantee:
//! - Every payload is decrypted strictly in RAM under the user's ML-KEM-768 session key.
//! - Zero user prompts, chat history, or credentials are written to SQLite/Postgres or logs.
//! - All temporary task workspaces are purged immediately after execution; only sanitized
//!   generic Hive capabilities (new tools/agents/skills) are retained.

use crate::deliverables_email::cleanup_task_workspace;
use crate::orchestrator::{AgentOrchestrator, OrchestrationOutcome, OrchestrationRequest};
use chrono::{Duration as ChronoDuration, Utc};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Mutex as TokioMutex, Notify, RwLock};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

const RESULT_TTL_SECS: i64 = 600; // 10 minutes max RAM retention if client never polls
const MAX_QUEUED_JOBS: usize = 256;
pub const GUARDRAIL_ABUSE_WINDOW_SECS: i64 = 600; // 10-minute sliding window
pub const GUARDRAIL_ABUSE_MAX_REFUSALS: usize = 5; // Suspend after 5 rapid safety refusals
pub const GUARDRAIL_ABUSE_SUSPEND_SECS: i64 = 900; // 15-minute temporary suspension

/// Computes a non-reversible truncated SHA-256 bucket key for volatile RAM-only abuse throttling.
pub fn hash_account_bucket(credential: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"nfrt-pq-abuse-v1:");
    hasher.update(credential.trim().as_bytes());
    let digest = hex::encode(hasher.finalize());
    digest[..32].to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedProductKey {
    pub tier: String, // "TRIAL" | "PRO" | "ENT" | "ALLOWLIST" | "JWT"
    pub expires_at: Option<i64>,
    pub account_hash: String,
}

/// Issues a cryptographically signed anonymous Product Key (e.g. `NFRT-TRIAL-<exp>-<nonce>-<sig>`).
pub fn mint_signed_product_key(secret: &str, tier: &str, valid_days: i64) -> String {
    let clean_tier = tier.trim().to_ascii_uppercase();
    let exp = (Utc::now() + ChronoDuration::days(valid_days.max(1))).timestamp();
    let nonce = &Uuid::new_v4().simple().to_string()[..8].to_ascii_uppercase();
    let payload = format!("NFRT-{}-{}-{}", clean_tier, exp, nonce);
    let sig = compute_key_sig(secret, &payload);
    format!("{}-{}", payload, sig)
}

/// Validates a Product Key (HMAC-signed key OR static `NEFERTITI_PRODUCT_KEYS` allowlist).
pub fn verify_product_key(
    key: &str,
    signing_secret: &str,
    static_allowlist: &[String],
) -> Result<VerifiedProductKey, String> {
    let clean = key.trim();
    if clean.is_empty() {
        return Err("Missing product key".to_string());
    }

    // 1. Check explicit static allowlist (constant-time equality check)
    for allowed in static_allowlist {
        let a = allowed.trim();
        if !a.is_empty() && constant_time_eq(clean.as_bytes(), a.as_bytes()) {
            let tier = if clean.to_ascii_uppercase().contains("TRIAL") {
                "TRIAL"
            } else {
                "ALLOWLIST"
            };
            return Ok(VerifiedProductKey {
                tier: tier.to_string(),
                expires_at: None,
                account_hash: hash_account_bucket(clean),
            });
        }
    }

    // 2. Verify stateless HMAC-SHA256 signed key: NFRT-<TIER>-<EXP_UNIX>-<NONCE8>-<SIG16>
    let parts: Vec<&str> = clean.split('-').collect();
    if parts.len() == 5 && parts[0].eq_ignore_ascii_case("NFRT") {
        let tier = parts[1].to_ascii_uppercase();
        let exp = parts[2]
            .parse::<i64>()
            .map_err(|_| "Malformed product key expiration".to_string())?;
        let nonce = parts[3];
        let provided_sig = parts[4].to_ascii_uppercase();
        let payload = format!("NFRT-{}-{}-{}", tier, exp, nonce);
        let expected_sig = compute_key_sig(signing_secret, &payload);

        if !constant_time_eq(provided_sig.as_bytes(), expected_sig.as_bytes()) {
            return Err("Invalid product key signature".to_string());
        }
        if Utc::now().timestamp() > exp {
            return Err("Product key has expired".to_string());
        }
        return Ok(VerifiedProductKey {
            tier,
            expires_at: Some(exp),
            account_hash: hash_account_bucket(clean),
        });
    }

    Err("Unrecognized or invalid Nefertiti Product Key".to_string())
}

fn compute_key_sig(secret: &str, payload: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key size");
    mac.update(payload.as_bytes());
    let full = hex::encode(mac.finalize().into_bytes());
    full[..16].to_ascii_uppercase()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn load_static_product_keys_from_env() -> Vec<String> {
    std::env::var("NEFERTITI_PRODUCT_KEYS")
        .unwrap_or_default()
        .split([',', '\n', ' '])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn resolve_product_key_secret(jwt_secret: &str) -> String {
    std::env::var("NEFERTITI_PRODUCT_KEY_SECRET")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() >= 16)
        .unwrap_or_else(|| format!("nfrt-pk-v1-{}", jwt_secret))
}

// ============================================================
// Ephemeral Hosted Hive Mind FIFO Queue (Zero User Data Disk Logs)
// ============================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FifoEnqueueInput {
    pub card_id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub ephemeral_purge_user_data: Option<bool>,
}

struct EphemeralFifoJob {
    job_id: String,
    card_id: String,
    /// Ephemeral prompt text — zeroed immediately after execution finishes.
    title: String,
    description: String,
    /// User's ML-KEM-768 shared secret (zeroed when job completes).
    session_key: [u8; 32],
    enqueued_at: i64,
}

impl Drop for EphemeralFifoJob {
    fn drop(&mut self) {
        self.title.clear();
        self.description.clear();
        self.session_key.fill(0);
    }
}

#[derive(Debug, Clone)]
pub struct EphemeralEncryptedResult {
    pub job_id: String,
    pub card_id: String,
    pub status: String, // "queued" | "running" | "completed" | "failed" | "paused"
    /// Encrypted JSON envelope (`{ encrypted: true, response_ciphertext_hex, response_iv_hex }`)
    /// encrypted under the user's ML-KEM-768 session key; zero plaintext stored post-processing!
    pub encrypted_result: Option<Value>,
    pub user_data_purged: bool,
    pub updated_at: i64,
}

#[derive(Debug, Default)]
struct GuardrailAbuseBucket {
    refusals: VecDeque<i64>,
    suspended_until: Option<i64>,
}

pub struct PqFifoQueueState {
    queue: TokioMutex<VecDeque<EphemeralFifoJob>>,
    results: RwLock<HashMap<String, EphemeralEncryptedResult>>,
    retained_capabilities: RwLock<Vec<String>>,
    trial_rate_limiter: TokioMutex<HashMap<String, i64>>,
    guardrail_abuse: TokioMutex<HashMap<String, GuardrailAbuseBucket>>,
    notify: Notify,
}

impl PqFifoQueueState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            queue: TokioMutex::new(VecDeque::new()),
            results: RwLock::new(HashMap::new()),
            retained_capabilities: RwLock::new(vec![
                "hermes-agent".to_string(),
                "research-agent".to_string(),
                "coder-crew-devloop".to_string(),
                "infrastructure-agent".to_string(),
                "security-remediation-agent".to_string(),
                "guardrails-verification".to_string(),
            ]),
            trial_rate_limiter: TokioMutex::new(HashMap::new()),
            guardrail_abuse: TokioMutex::new(HashMap::new()),
            notify: Notify::new(),
        })
    }

    /// Checks whether a hashed account bucket is temporarily suspended due to rapid repeated guardrail refusals.
    /// Operates strictly in RAM; zero prompts, outputs, or plaintext keys are stored.
    pub async fn check_guardrail_suspended(&self, account_hash: &str, now_ts: i64) -> Option<i64> {
        let mut map = self.guardrail_abuse.lock().await;
        Self::prune_abuse_locked(&mut map, now_ts);
        let bucket = map.get(account_hash)?;
        bucket
            .suspended_until
            .filter(|&until| until > now_ts)
            .map(|until| until - now_ts)
    }

    /// Records a guardrail refusal event in volatile RAM and returns `(refusals_in_window, suspended_remaining_secs)`.
    pub async fn record_guardrail_refusal(
        &self,
        account_hash: &str,
        now_ts: i64,
    ) -> (usize, Option<i64>) {
        let mut map = self.guardrail_abuse.lock().await;
        Self::prune_abuse_locked(&mut map, now_ts);
        let bucket = map.entry(account_hash.to_string()).or_default();
        while let Some(&front) = bucket.refusals.front() {
            if now_ts - front >= GUARDRAIL_ABUSE_WINDOW_SECS {
                bucket.refusals.pop_front();
            } else {
                break;
            }
        }
        bucket.refusals.push_back(now_ts);
        let count = bucket.refusals.len();
        if count >= GUARDRAIL_ABUSE_MAX_REFUSALS {
            let until = now_ts + GUARDRAIL_ABUSE_SUSPEND_SECS;
            bucket.suspended_until = Some(until);
            return (count, Some(GUARDRAIL_ABUSE_SUSPEND_SECS));
        }
        let rem = bucket
            .suspended_until
            .filter(|&until| until > now_ts)
            .map(|until| until - now_ts);
        (count, rem)
    }

    fn prune_abuse_locked(map: &mut HashMap<String, GuardrailAbuseBucket>, now_ts: i64) {
        map.retain(|_, b| {
            while let Some(&front) = b.refusals.front() {
                if now_ts - front >= GUARDRAIL_ABUSE_WINDOW_SECS {
                    b.refusals.pop_front();
                } else {
                    break;
                }
            }
            if let Some(until) = b.suspended_until {
                if until <= now_ts {
                    b.suspended_until = None;
                }
            }
            !b.refusals.is_empty() || b.suspended_until.is_some()
        });
    }

    pub async fn allow_trial_issue(&self, bucket_key: &str) -> bool {
        let now = Utc::now().timestamp();
        let mut map = self.trial_rate_limiter.lock().await;
        map.retain(|_, ts| now - *ts < 3600);
        if map.contains_key(bucket_key) {
            return false;
        }
        map.insert(bucket_key.to_string(), now);
        true
    }

    pub async fn list_retained_capabilities(&self) -> Vec<String> {
        self.retained_capabilities.read().await.clone()
    }

    pub async fn queue_depth(&self) -> usize {
        self.queue.lock().await.len()
    }

    pub async fn enqueue(
        &self,
        input: FifoEnqueueInput,
        session_key: [u8; 32],
    ) -> Result<(String, usize), String> {
        let mut q = self.queue.lock().await;
        if q.len() >= MAX_QUEUED_JOBS {
            return Err("Hosted Hive Mind FIFO queue is temporarily at capacity; retry shortly.".to_string());
        }
        let job_id = format!("fifo-{}", &Uuid::new_v4().simple().to_string()[..12]);
        let now = Utc::now().timestamp();
        let card_id = input.card_id.clone();

        q.push_back(EphemeralFifoJob {
            job_id: job_id.clone(),
            card_id: card_id.clone(),
            title: input.title,
            description: input.description,
            session_key,
            enqueued_at: now,
        });
        let position = q.len();
        drop(q);

        {
            let mut res = self.results.write().await;
            Self::prune_expired_locked(&mut res, now);
            res.insert(
                job_id.clone(),
                EphemeralEncryptedResult {
                    job_id: job_id.clone(),
                    card_id,
                    status: "queued".to_string(),
                    encrypted_result: None,
                    user_data_purged: false,
                    updated_at: now,
                },
            );
        }

        self.notify.notify_one();
        Ok((job_id, position))
    }

    /// Reads job status; if terminal (`completed`/`failed`/`paused`), returns the encrypted result
    /// and IMMEDIATELY purges it from server RAM so zero user output lingers post-delivery.
    pub async fn poll_and_purge_if_done(&self, job_id: &str) -> Option<EphemeralEncryptedResult> {
        let now = Utc::now().timestamp();
        let mut res = self.results.write().await;
        Self::prune_expired_locked(&mut res, now);
        let entry = res.get(job_id)?.clone();
        if matches!(entry.status.as_str(), "completed" | "failed" | "paused") {
            res.remove(job_id);
        }
        Some(entry)
    }

    fn prune_expired_locked(map: &mut HashMap<String, EphemeralEncryptedResult>, now: i64) {
        map.retain(|_, v| now - v.updated_at <= RESULT_TTL_SECS);
    }

    /// Starts the strict-FIFO background worker executing queued Backlog cards ephemerally.
    pub fn spawn_worker<F>(
        self: &Arc<Self>,
        orchestrator: Arc<dyn AgentOrchestrator>,
        encrypt_fn: F,
    ) where
        F: Fn(Value, &[u8; 32]) -> Value + Send + Sync + 'static,
    {
        let state = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let next_job = {
                    let mut q = state.queue.lock().await;
                    q.pop_front()
                };

                let Some(mut job) = next_job else {
                    state.notify.notified().await;
                    continue;
                };

                let job_id = job.job_id.clone();
                let card_id = job.card_id.clone();
                let _enqueued_at = job.enqueued_at;

                if let Some(slot) = state.results.write().await.get_mut(&job_id) {
                    slot.status = "running".to_string();
                    slot.updated_at = Utc::now().timestamp();
                }

                // Build isolated ephemeral workspace directory (purged immediately post-processing)
                let ephemeral_dir: PathBuf =
                    std::env::temp_dir().join(format!("nefertiti-pq-fifo-{}", job_id));
                let _ = std::fs::create_dir_all(&ephemeral_dir);

                let combined_prompt = if job.description.trim().is_empty() {
                    job.title.clone()
                } else {
                    format!("{}\n\n{}", job.title, job.description)
                };

                let req = OrchestrationRequest {
                    prompt: combined_prompt,
                    user_name: "ephemeral-pq-client".to_string(),
                    framework: "hermes".to_string(),
                    history: Vec::new(),
                    max_retries: 2,
                    project_name: None,
                    project_id: None,
                    mode: "live".to_string(),
                    workspace_path: ephemeral_dir.display().to_string(),
                    ephemeral: true,
                    plan_id: None,
                    approved_cards: None,
                };

                // Wipe prompt copy from job immediately before awaiting execution
                job.title.clear();
                job.description.clear();

                let outcome = orchestrator.execute(&req).await;

                // Extract sanitized capability tags (never user data!) and purge all temp files
                let (status_str, plain_payload, task_ws_opt) = match outcome {
                    OrchestrationOutcome::Completed(res) => {
                        let mut new_caps = Vec::new();
                        for d in &res.deliverables {
                            if d.name.contains("agent") || d.name.contains("tool") || d.name.contains("skill") {
                                if let Some(stem) = std::path::Path::new(&d.name)
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                {
                                    let safe: String = stem
                                        .chars()
                                        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                                        .take(48)
                                        .collect();
                                    if !safe.is_empty() {
                                        new_caps.push(safe);
                                    }
                                }
                            }
                        }
                        if !new_caps.is_empty() {
                            let mut caps = state.retained_capabilities.write().await;
                            for c in new_caps {
                                if !caps.contains(&c) {
                                    caps.push(c);
                                }
                            }
                        }
                        let payload = json!({
                            "job_id": job_id,
                            "card_id": card_id,
                            "status": "completed",
                            "response": res.response,
                            "user_data_purged": true,
                        });
                        ("completed", payload, res.task_workspace)
                    }
                    OrchestrationOutcome::Failed(err) => (
                        "failed",
                        json!({
                            "job_id": job_id,
                            "card_id": card_id,
                            "status": "failed",
                            "error": err,
                            "user_data_purged": true,
                        }),
                        None,
                    ),
                    OrchestrationOutcome::Paused(reason) => (
                        "paused",
                        json!({
                            "job_id": job_id,
                            "card_id": card_id,
                            "status": "paused",
                            "error": reason,
                            "user_data_purged": true,
                        }),
                        None,
                    ),
                    OrchestrationOutcome::Unavailable(reason) => (
                        "failed",
                        json!({
                            "job_id": job_id,
                            "card_id": card_id,
                            "status": "failed",
                            "error": format!("Hosted Hive Mind worker unavailable: {}", reason),
                            "user_data_purged": true,
                        }),
                        None,
                    ),
                };

                // Purge 100% of ephemeral task workspaces from disk immediately
                if let Some(ref tws) = task_ws_opt {
                    let _ = cleanup_task_workspace(std::path::Path::new(tws), &ephemeral_dir);
                }
                let _ = std::fs::remove_dir_all(&ephemeral_dir);

                // Encrypt result under user's ML-KEM-768 session key; zero plaintext immediately
                let encrypted_envelope = encrypt_fn(plain_payload, &job.session_key);
                drop(job);

                let now = Utc::now().timestamp();
                let mut results = state.results.write().await;
                Self::prune_expired_locked(&mut results, now);
                results.insert(
                    job_id.clone(),
                    EphemeralEncryptedResult {
                        job_id,
                        card_id,
                        status: status_str.to_string(),
                        encrypted_result: Some(encrypted_envelope),
                        user_data_purged: true,
                        updated_at: now,
                    },
                );
            }
        });
    }
}

/// Builds the Hosted Hive Mind MCP `tools/list` response so local Routa knows exact server capabilities.
pub fn build_hosted_mcp_tools_list() -> Value {
    json!({
        "tools": [
            {
                "name": "list_agents",
                "description": "List active Hosted Hive Mind agents available for ephemeral delegation (Hermes, Research, Coder Crew, Infrastructure, Security)."
            },
            {
                "name": "list_skills",
                "description": "List sanitized Hive skills and newly developed agent capabilities available on the Hosted Hive Mind."
            },
            {
                "name": "list_toolsets",
                "description": "List hosted toolsets (Research, Code/DevLoop, Security Remediation, Guardrails Verification)."
            },
            {
                "name": "queue_status",
                "description": "Inspect Hosted Hive Mind ephemeral FIFO queue depth and availability."
            },
            {
                "name": "enqueue_backlog_card",
                "description": "Submit the next card from the user's local Routa Kanban Backlog into the Hosted Hive Mind ephemeral FIFO queue (all user data purged post-processing)."
            }
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_signed_product_key_mint_verify_and_tamper_rejection() {
        let secret = "unit-test-product-key-signing-secret-0123456789";
        let trial_key = mint_signed_product_key(secret, "TRIAL", 14);
        assert!(trial_key.starts_with("NFRT-TRIAL-"));

        let verified = verify_product_key(&trial_key, secret, &[]).expect("valid trial key");
        assert_eq!(verified.tier, "TRIAL");
        assert!(verified.expires_at.is_some());

        // Tampered signature must fail
        let tampered = format!("{}X", &trial_key[..trial_key.len() - 1]);
        assert!(verify_product_key(&tampered, secret, &[]).is_err());

        // Expired key must fail
        let expired_payload = "NFRT-PRO-1000000000-ABCD1234";
        let expired_key = format!(
            "{}-{}",
            expired_payload,
            compute_key_sig(secret, expired_payload)
        );
        assert!(verify_product_key(&expired_key, secret, &[]).is_err());

        // Static allowlist key succeeds
        let allow = vec!["NFRT-ENT-STATIC-KEY-9999".to_string()];
        let v2 = verify_product_key("NFRT-ENT-STATIC-KEY-9999", secret, &allow).unwrap();
        assert_eq!(v2.tier, "ALLOWLIST");
    }

    #[tokio::test]
    async fn test_ephemeral_fifo_queue_ordering_and_purge_on_read() {
        let fifo = PqFifoQueueState::new();
        let ss = [7u8; 32];

        let (j1, pos1) = fifo
            .enqueue(
                FifoEnqueueInput {
                    card_id: "card-1".to_string(),
                    title: "Task 1".to_string(),
                    description: "Ephemeral work".to_string(),
                    labels: vec![],
                    source: Some("hive-gui".to_string()),
                    ephemeral_purge_user_data: Some(true),
                },
                ss,
            )
            .await
            .unwrap();
        let (_j2, pos2) = fifo
            .enqueue(
                FifoEnqueueInput {
                    card_id: "card-2".to_string(),
                    title: "Task 2".to_string(),
                    description: String::new(),
                    labels: vec![],
                    source: None,
                    ephemeral_purge_user_data: Some(true),
                },
                ss,
            )
            .await
            .unwrap();

        assert_eq!(pos1, 1);
        assert_eq!(pos2, 2);
        assert_eq!(fifo.queue_depth().await, 2);

        // Simulate terminal result written & verify poll_and_purge_if_done deletes it after 1 read
        {
            let mut results = fifo.results.write().await;
            let entry = results.get_mut(&j1).unwrap();
            entry.status = "completed".to_string();
            entry.user_data_purged = true;
            entry.encrypted_result = Some(json!({ "encrypted": true }));
        }

        let first_read = fifo.poll_and_purge_if_done(&j1).await;
        assert!(first_read.is_some());
        assert!(first_read.unwrap().user_data_purged);
        // Second read must return None — purged immediately after delivery!
        assert!(fifo.poll_and_purge_if_done(&j1).await.is_none());
    }

    #[tokio::test]
    async fn test_volatile_guardrail_abuse_tracker_suspends_and_expires() {
        let state = PqFifoQueueState::new();
        let raw_key = "NFRT-PRO-TEST-ABUSE-KEY";
        let bucket = hash_account_bucket(raw_key);
        assert_eq!(bucket.len(), 32);
        assert!(!bucket.contains("NFRT"));

        let t0 = 1_700_000_000i64;
        assert!(state.check_guardrail_suspended(&bucket, t0).await.is_none());

        for i in 0..(GUARDRAIL_ABUSE_MAX_REFUSALS - 1) {
            let (cnt, susp) = state.record_guardrail_refusal(&bucket, t0 + i as i64).await;
            assert_eq!(cnt, i + 1);
            assert!(susp.is_none());
        }

        // Threshold refusal triggers suspension
        let (cnt, susp) = state
            .record_guardrail_refusal(&bucket, t0 + GUARDRAIL_ABUSE_MAX_REFUSALS as i64)
            .await;
        assert_eq!(cnt, GUARDRAIL_ABUSE_MAX_REFUSALS);
        assert_eq!(susp, Some(GUARDRAIL_ABUSE_SUSPEND_SECS));
        assert!(state
            .check_guardrail_suspended(&bucket, t0 + GUARDRAIL_ABUSE_MAX_REFUSALS as i64 + 10)
            .await
            .is_some());

        // Different account bucket is unaffected
        let other = hash_account_bucket("NFRT-PRO-OTHER-USER");
        assert!(state
            .check_guardrail_suspended(&other, t0 + GUARDRAIL_ABUSE_MAX_REFUSALS as i64 + 10)
            .await
            .is_none());

        // Suspension expires cleanly after cooldown window
        assert!(state
            .check_guardrail_suspended(
                &bucket,
                t0 + GUARDRAIL_ABUSE_MAX_REFUSALS as i64 + GUARDRAIL_ABUSE_SUSPEND_SECS + 1
            )
            .await
            .is_none());
    }
}
