//! Polar.sh Payment Integration, Webhook Verification & 3-Stage Entitlement Engine.
//!
//! Stages:
//! 1. `trial_nocard` — 1-click 14-day free trial (no card, no Polar call, non-commercial).
//!    Mints one personal Product Key (`NFRT-KEY-...`) saved in the user's Vault.
//! 2. `trial_card`   — 14-day free trial with card on file via Polar `"beta"` product
//!    (`allow_trial: true`, Polar status `trialing`, non-commercial).
//! 3. `active_paid`  — Auto-billed monthly MRR (or Early Upgrade via `allow_trial: false`
//!    from Stage 1 or `PATCH /v1/subscriptions/{id}` `{ "trial_end": "now" }` from Stage 2).
//!    `commercial_use_allowed` is `true` strictly when `polar_status == "active"` AND
//!    at least one verified paid order (`order.paid`, `total_amount > 0`) has cleared.

use axum::http::HeaderMap;
use base64::{engine::general_purpose::STANDARD as BASE64_STD, Engine as _};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use deadpool_postgres::Pool as PgPool;
use hmac::{Hmac, Mac};
use r2d2_sqlite::SqliteConnectionManager;
use rand::RngCore;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

pub const WEBHOOK_TIMESTAMP_TOLERANCE_SECS: i64 = 300; // 5-minute replay window
pub const STAGE1_TRIAL_DAYS: i64 = 14;

/// Common disposable email domains blocked from claiming Stage 1 no-card trials.
const DISPOSABLE_EMAIL_DOMAINS: &[&str] = &[
    "mailinator.com",
    "guerrillamail.com",
    "guerrillamail.info",
    "guerrillamail.net",
    "guerrillamail.org",
    "sharklasers.com",
    "grr.la",
    "10minutemail.com",
    "10minutemail.net",
    "temp-mail.org",
    "tempmail.com",
    "tempmail.net",
    "throwawaymail.com",
    "yopmail.com",
    "yopmail.fr",
    "yopmail.net",
    "dispostable.com",
    "getnada.com",
    "maildrop.cc",
    "trashmail.com",
    "fakeinbox.com",
    "mintemail.com",
    "mohmal.com",
    "emailondeck.com",
    "burnermail.io",
    "mailnesia.com",
    "spamgourmet.com",
    "getairmail.com",
    "harakirimail.com",
    "discard.email",
];

#[derive(Debug, Clone)]
pub struct PolarConfig {
    pub access_token: String,
    pub organization_id: String,
    pub organization_slug: String,
    pub beta_product_id: String,
    pub api_base_url: String,
    pub webhook_secret: String,
    pub success_url: String,
}

impl PolarConfig {
    pub fn from_env(hive_base_url: &str) -> Self {
        let access_token = std::env::var("POLAR_ACCESS_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                std::env::var("POLAR_SANDBOX_TOKEN")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_default();

        let organization_id = std::env::var("POLAR_ORGANIZATION_ID").unwrap_or_default();
        let organization_slug = std::env::var("POLAR_ORGANIZATION_SLUG").unwrap_or_default();
        let beta_product_id = std::env::var("POLAR_BETA_PRODUCT_ID").unwrap_or_default();

        let api_base_url = std::env::var("POLAR_API_BASE_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "https://sandbox-api.polar.sh/v1".to_string())
            .trim_end_matches('/')
            .to_string();

        let webhook_secret = std::env::var("POLAR_WEBHOOK_SECRET").unwrap_or_default();

        let default_success = format!(
            "{}/billing/success?checkout_id={{CHECKOUT_ID}}",
            hive_base_url.trim_end_matches('/')
        );
        let success_url = std::env::var("POLAR_SUCCESS_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default_success);

        Self {
            access_token,
            organization_id,
            organization_slug,
            beta_product_id,
            api_base_url,
            webhook_secret,
            success_url,
        }
    }

    pub fn is_api_configured(&self) -> bool {
        !self.access_token.trim().is_empty() && !self.beta_product_id.trim().is_empty()
    }

    pub fn is_webhook_configured(&self) -> bool {
        !self.webhook_secret.trim().is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserEntitlement {
    pub user_id: String,
    pub entitlement_state: String, // none | trial_nocard | trial_card | active_paid | past_due | expired | revoked
    pub commercial_use_allowed: bool,
    pub polar_customer_id: Option<String>,
    pub polar_subscription_id: Option<String>,
    pub polar_status: Option<String>,
    pub trial_started_at: Option<i64>,
    pub trial_ends_at: Option<i64>,
    pub current_period_end: Option<i64>,
    pub product_key_hash: Option<String>,
    pub product_key_prefix: Option<String>,
    pub has_paid_order: bool,
    pub updated_at: i64,
}

impl UserEntitlement {
    pub fn empty_for(user_id: &str) -> Self {
        Self {
            user_id: user_id.to_string(),
            entitlement_state: "none".to_string(),
            commercial_use_allowed: false,
            polar_customer_id: None,
            polar_subscription_id: None,
            polar_status: None,
            trial_started_at: None,
            trial_ends_at: None,
            current_period_end: None,
            product_key_hash: None,
            product_key_prefix: None,
            has_paid_order: false,
            updated_at: Utc::now().timestamp(),
        }
    }

    /// Computes effective entitlement state taking current clock expiration into account.
    pub fn effective_state(&self, now_ts: i64) -> &'static str {
        match self.entitlement_state.as_str() {
            "trial_nocard" => {
                if let Some(end) = self.trial_ends_at {
                    if now_ts > end {
                        return "expired";
                    }
                }
                "trial_nocard"
            }
            "trial_card" => {
                // Allow a small 1-hour buffer for webhook delivery around trial conversion
                if let Some(end) = self.trial_ends_at {
                    if now_ts > end + 3600 {
                        return "expired";
                    }
                }
                "trial_card"
            }
            "active_paid" => "active_paid",
            "past_due" => "past_due",
            "revoked" => "revoked",
            "expired" => "expired",
            _ => "none",
        }
    }

    /// Whether hosted server access (`/api/pq/*`) is currently permitted.
    pub fn has_hosted_access(&self, now_ts: i64) -> bool {
        matches!(
            self.effective_state(now_ts),
            "trial_nocard" | "trial_card" | "active_paid"
        )
    }

    /// Whether commercial server use is permitted (strictly active paid only).
    pub fn is_commercial_allowed(&self, now_ts: i64) -> bool {
        self.effective_state(now_ts) == "active_paid"
            && self.commercial_use_allowed
            && self.has_paid_order
    }
}

// ── Email Canonicalization & Stage 1 Abuse Prevention ─────────────────────────

/// Normalizes an email address to catch case, whitespace, `+alias`, and Gmail dot tricks.
pub fn canonicalize_email(email: &str) -> String {
    let trimmed = email.trim().to_ascii_lowercase();
    let Some((local, domain)) = trimmed.split_once('@') else {
        return trimmed;
    };
    let domain = if domain == "googlemail.com" {
        "gmail.com"
    } else {
        domain
    };
    let local_no_tag = local.split('+').next().unwrap_or(local);
    let clean_local = if domain == "gmail.com" {
        local_no_tag.replace('.', "")
    } else {
        local_no_tag.to_string()
    };
    format!("{}@{}", clean_local, domain)
}

pub fn hash_canonical_email(email: &str) -> String {
    let canonical = canonicalize_email(email);
    let mut hasher = Sha256::new();
    hasher.update(b"nfrt-trial-claim-v1:");
    hasher.update(canonical.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn is_disposable_email_domain(email: &str) -> bool {
    let Some((_, domain)) = email.trim().split_once('@') else {
        return true;
    };
    let d = domain.to_ascii_lowercase();
    DISPOSABLE_EMAIL_DOMAINS
        .iter()
        .any(|blocked| d == *blocked || d.ends_with(&format!(".{}", blocked)))
}

// ── Personal DB-Backed Product Keys ───────────────────────────────────────────

/// Mints a high-entropy personal Product Key (`NFRT-KEY-<32 hex chars>`).
pub fn mint_personal_product_key() -> String {
    let mut bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    format!("NFRT-KEY-{}", hex::encode_upper(bytes))
}

pub fn hash_product_key(key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"nfrt-product-key-v1:");
    hasher.update(key.trim().as_bytes());
    hex::encode(hasher.finalize())
}

pub fn product_key_prefix(key: &str) -> String {
    let clean = key.trim();
    if clean.len() <= 16 {
        clean.to_string()
    } else {
        format!("{}…{}", &clean[..13], &clean[clean.len() - 4..])
    }
}

// ── Standard Webhooks HMAC-SHA256 Verification ────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedWebhookHeaders {
    pub webhook_id: String,
    pub webhook_timestamp: i64,
}

/// Derives candidate HMAC keys from a Polar webhook secret.
/// - `whsec_<base64>` (Standard Webhooks spec, `uses_standard_webhook_signature: true`):
///   strips `whsec_` and base64-decodes the remainder.
/// - `polar_whs_...` (legacy Polar format): uses the raw UTF-8 secret bytes directly.
fn derive_webhook_hmac_keys(secret: &str) -> Result<Vec<Vec<u8>>, String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return Err("Polar webhook secret is not configured".to_string());
    }
    let mut keys: Vec<Vec<u8>> = Vec::new();
    if let Some(b64_part) = trimmed.strip_prefix("whsec_") {
        let decoded = BASE64_STD
            .decode(b64_part.trim())
            .map_err(|_| "Failed to base64-decode whsec_ webhook secret".to_string())?;
        keys.push(decoded);
        // Also allow raw UTF-8 fallback in case a legacy whsec_ endpoint signs with raw bytes
        keys.push(trimmed.as_bytes().to_vec());
    } else {
        // polar_whs_... or custom raw secret
        keys.push(trimmed.as_bytes().to_vec());
        if let Ok(decoded) = BASE64_STD.decode(trimmed) {
            keys.push(decoded);
        }
    }
    Ok(keys)
}

/// Computes a Standard Webhooks `v1,<base64>` signature for testing or verification.
pub fn compute_standard_webhook_signature(
    webhook_id: &str,
    webhook_timestamp: i64,
    raw_body: &[u8],
    secret: &str,
) -> Result<String, String> {
    let keys = derive_webhook_hmac_keys(secret)?;
    let primary_key = &keys[0];
    let sig_b64 = compute_hmac_b64(primary_key, webhook_id, &webhook_timestamp.to_string(), raw_body)?;
    Ok(format!("v1,{}", sig_b64))
}

fn compute_hmac_b64(
    key: &[u8],
    webhook_id: &str,
    webhook_timestamp: &str,
    raw_body: &[u8],
) -> Result<String, String> {
    let mut mac =
        HmacSha256::new_from_slice(key).map_err(|_| "Invalid HMAC key length".to_string())?;
    mac.update(webhook_id.as_bytes());
    mac.update(b".");
    mac.update(webhook_timestamp.as_bytes());
    mac.update(b".");
    mac.update(raw_body);
    let digest = mac.finalize().into_bytes();
    Ok(BASE64_STD.encode(digest))
}

/// Verifies Polar Standard Webhooks headers (`webhook-id`, `webhook-timestamp`, `webhook-signature`)
/// against the exact raw HTTP body bytes.
pub fn verify_polar_webhook_signature(
    raw_body: &[u8],
    headers: &HeaderMap,
    secret: &str,
    now_ts: i64,
    tolerance_secs: i64,
) -> Result<VerifiedWebhookHeaders, String> {
    let webhook_id = headers
        .get("webhook-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing webhook-id header".to_string())?;

    let webhook_timestamp_str = headers
        .get("webhook-timestamp")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing webhook-timestamp header".to_string())?;

    let webhook_signature = headers
        .get("webhook-signature")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing webhook-signature header".to_string())?;

    let ts_val = webhook_timestamp_str
        .parse::<i64>()
        .map_err(|_| "Invalid webhook-timestamp header".to_string())?;

    if (now_ts - ts_val).abs() > tolerance_secs {
        return Err("Webhook timestamp outside allowed replay window".to_string());
    }

    let candidate_keys = derive_webhook_hmac_keys(secret)?;
    let mut expected_sigs: Vec<String> = Vec::with_capacity(candidate_keys.len());
    for key in &candidate_keys {
        expected_sigs.push(compute_hmac_b64(
            key,
            webhook_id,
            webhook_timestamp_str,
            raw_body,
        )?);
    }

    let matched = webhook_signature.split_whitespace().any(|entry| {
        let Some(provided_b64) = entry.strip_prefix("v1,") else {
            return false;
        };
        expected_sigs.iter().any(|expected| {
            provided_b64.len() == expected.len()
                && bool::from(provided_b64.as_bytes().ct_eq(expected.as_bytes()))
        })
    });

    if !matched {
        return Err("Invalid Polar webhook signature".to_string());
    }

    Ok(VerifiedWebhookHeaders {
        webhook_id: webhook_id.to_string(),
        webhook_timestamp: ts_val,
    })
}

// ── Polar REST API Client ─────────────────────────────────────────────────────

pub async fn create_polar_checkout(
    http_client: &reqwest::Client,
    config: &PolarConfig,
    user_id: &str,
    user_email: Option<&str>,
    allow_trial: bool,
    success_url_override: Option<&str>,
) -> Result<Value, String> {
    if !config.is_api_configured() {
        return Err("Polar API is not configured (missing token or POLAR_BETA_PRODUCT_ID)".to_string());
    }

    let success_url = success_url_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&config.success_url);

    let mut body = json!({
        "products": [config.beta_product_id],
        "external_customer_id": user_id,
        "allow_trial": allow_trial,
        "success_url": success_url,
        "metadata": {
            "nefertiti_user_id": user_id,
            "requested_stage": if allow_trial { "stage2_card_trial" } else { "early_upgrade_paid" }
        }
    });

    if let Some(email) = user_email.map(str::trim).filter(|e| !e.is_empty()) {
        if let Some(obj) = body.as_object_mut() {
            obj.insert("customer_email".to_string(), json!(email));
        }
    }

    let url = format!("{}/checkouts/", config.api_base_url);
    let resp = http_client
        .post(&url)
        .bearer_auth(&config.access_token)
        .header("Accept", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Polar checkout request failed: {}", e))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading Polar checkout response: {}", e))?;

    if !status.is_success() {
        return Err(format!("Polar checkout error (HTTP {}): {}", status.as_u16(), text));
    }

    serde_json::from_str::<Value>(&text)
        .map_err(|e| format!("Failed parsing Polar checkout JSON: {}", e))
}

pub async fn end_polar_trial_early(
    http_client: &reqwest::Client,
    config: &PolarConfig,
    polar_subscription_id: &str,
) -> Result<Value, String> {
    if config.access_token.trim().is_empty() {
        return Err("Polar access token is not configured".to_string());
    }

    let url = format!(
        "{}/subscriptions/{}",
        config.api_base_url,
        polar_subscription_id.trim()
    );
    let resp = http_client
        .patch(&url)
        .bearer_auth(&config.access_token)
        .header("Accept", "application/json")
        .json(&json!({ "trial_end": "now" }))
        .send()
        .await
        .map_err(|e| format!("Polar early upgrade request failed: {}", e))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading Polar subscription response: {}", e))?;

    if !status.is_success() {
        return Err(format!(
            "Polar early upgrade error (HTTP {}): {}",
            status.as_u16(),
            text
        ));
    }

    serde_json::from_str::<Value>(&text)
        .map_err(|e| format!("Failed parsing Polar subscription JSON: {}", e))
}

pub async fn create_polar_customer_portal_session(
    http_client: &reqwest::Client,
    config: &PolarConfig,
    user_id: &str,
    polar_customer_id: Option<&str>,
) -> Result<Value, String> {
    if config.access_token.trim().is_empty() {
        return Err("Polar access token is not configured".to_string());
    }

    let body = if let Some(cid) = polar_customer_id.map(str::trim).filter(|s| !s.is_empty()) {
        json!({ "customer_id": cid })
    } else {
        json!({ "external_customer_id": user_id })
    };

    let url = format!("{}/customer-sessions/", config.api_base_url);
    let resp = http_client
        .post(&url)
        .bearer_auth(&config.access_token)
        .header("Accept", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Polar customer portal request failed: {}", e))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading Polar customer portal response: {}", e))?;

    if !status.is_success() {
        return Err(format!(
            "Polar customer portal error (HTTP {}): {}",
            status.as_u16(),
            text
        ));
    }

    serde_json::from_str::<Value>(&text)
        .map_err(|e| format!("Failed parsing Polar customer portal JSON: {}", e))
}

pub async fn get_polar_checkout(
    http_client: &reqwest::Client,
    config: &PolarConfig,
    checkout_id: &str,
) -> Result<Value, String> {
    if config.access_token.trim().is_empty() {
        return Err("Polar access token is not configured".to_string());
    }

    let url = format!("{}/checkouts/{}", config.api_base_url, checkout_id.trim());
    let resp = http_client
        .get(&url)
        .bearer_auth(&config.access_token)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Polar get checkout request failed: {}", e))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading Polar checkout response: {}", e))?;

    if !status.is_success() {
        return Err(format!(
            "Polar get checkout error (HTTP {}): {}",
            status.as_u16(),
            text
        ));
    }

    serde_json::from_str::<Value>(&text)
        .map_err(|e| format!("Failed parsing Polar checkout JSON: {}", e))
}

pub async fn get_polar_subscription(
    http_client: &reqwest::Client,
    config: &PolarConfig,
    subscription_id: &str,
) -> Result<Value, String> {
    if config.access_token.trim().is_empty() {
        return Err("Polar access token is not configured".to_string());
    }

    let url = format!(
        "{}/subscriptions/{}",
        config.api_base_url,
        subscription_id.trim()
    );
    let resp = http_client
        .get(&url)
        .bearer_auth(&config.access_token)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Polar get subscription request failed: {}", e))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading Polar subscription response: {}", e))?;

    if !status.is_success() {
        return Err(format!(
            "Polar get subscription error (HTTP {}): {}",
            status.as_u16(),
            text
        ));
    }

    serde_json::from_str::<Value>(&text)
        .map_err(|e| format!("Failed parsing Polar subscription JSON: {}", e))
}

// ── Database Persistence Helpers (PostgreSQL & SQLite) ────────────────────────

pub fn init_sqlite_tables(conn: &rusqlite::Connection) -> Result<(), rusqlite::Error> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS user_entitlements (
            user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
            entitlement_state TEXT NOT NULL DEFAULT 'none',
            commercial_use_allowed INTEGER NOT NULL DEFAULT 0,
            polar_customer_id TEXT,
            polar_subscription_id TEXT,
            polar_status TEXT,
            trial_started_at INTEGER,
            trial_ends_at INTEGER,
            current_period_end INTEGER,
            product_key_hash TEXT UNIQUE,
            product_key_prefix TEXT,
            has_paid_order INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL
        );",
        [],
    )?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_user_entitlements_sub ON user_entitlements(polar_subscription_id);",
        [],
    )?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_user_entitlements_key ON user_entitlements(product_key_hash);",
        [],
    )?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS polar_webhook_events (
            webhook_id TEXT PRIMARY KEY,
            event_type TEXT NOT NULL,
            polar_object_id TEXT,
            processed_at INTEGER NOT NULL
        );",
        [],
    )?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS trial_claims (
            email_hash TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            claimed_at INTEGER NOT NULL
        );",
        [],
    )?;
    Ok(())
}

pub async fn record_webhook_idempotent(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    webhook_id: &str,
    event_type: &str,
    polar_object_id: Option<&str>,
) -> Result<bool, String> {
    let now = Utc::now().timestamp();
    if let Some(pg) = pg_pool {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        let rows = client
            .execute(
                "INSERT INTO polar_webhook_events (webhook_id, event_type, polar_object_id, processed_at)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (webhook_id) DO NOTHING",
                &[&webhook_id, &event_type, &polar_object_id, &now],
            )
            .await
            .map_err(|e| format!("PG insert polar_webhook_events failed: {}", e))?;
        return Ok(rows > 0);
    }
    if let Some(db) = sqlite_pool {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        let rows = conn
            .execute(
                "INSERT OR IGNORE INTO polar_webhook_events (webhook_id, event_type, polar_object_id, processed_at)
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![webhook_id, event_type, polar_object_id, now],
            )
            .map_err(|e| format!("SQLite insert polar_webhook_events failed: {}", e))?;
        return Ok(rows > 0);
    }
    Err("No database configured".to_string())
}

pub async fn get_entitlement_by_user(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    user_id: &str,
) -> Result<Option<UserEntitlement>, String> {
    if let Some(pg) = pg_pool {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        let row = client
            .query_opt(
                "SELECT user_id, entitlement_state, commercial_use_allowed, polar_customer_id,
                        polar_subscription_id, polar_status, trial_started_at, trial_ends_at,
                        current_period_end, product_key_hash, product_key_prefix, has_paid_order, updated_at
                 FROM user_entitlements WHERE user_id = $1",
                &[&user_id],
            )
            .await
            .map_err(|e| format!("PG query user_entitlements failed: {}", e))?;
        return Ok(row.map(|r| UserEntitlement {
            user_id: r.get(0),
            entitlement_state: r.get(1),
            commercial_use_allowed: r.get(2),
            polar_customer_id: r.get(3),
            polar_subscription_id: r.get(4),
            polar_status: r.get(5),
            trial_started_at: r.get(6),
            trial_ends_at: r.get(7),
            current_period_end: r.get(8),
            product_key_hash: r.get(9),
            product_key_prefix: r.get(10),
            has_paid_order: r.get(11),
            updated_at: r.get(12),
        }));
    }
    if let Some(db) = sqlite_pool {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        let row = conn
            .query_row(
                "SELECT user_id, entitlement_state, commercial_use_allowed, polar_customer_id,
                        polar_subscription_id, polar_status, trial_started_at, trial_ends_at,
                        current_period_end, product_key_hash, product_key_prefix, has_paid_order, updated_at
                 FROM user_entitlements WHERE user_id = ?1",
                [user_id],
                sqlite_row_to_entitlement,
            )
            .optional()
            .map_err(|e| format!("SQLite query user_entitlements failed: {}", e))?;
        return Ok(row);
    }
    Err("No database configured".to_string())
}

pub async fn get_entitlement_by_key_hash(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    key_hash: &str,
) -> Result<Option<UserEntitlement>, String> {
    if let Some(pg) = pg_pool {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        let row = client
            .query_opt(
                "SELECT user_id, entitlement_state, commercial_use_allowed, polar_customer_id,
                        polar_subscription_id, polar_status, trial_started_at, trial_ends_at,
                        current_period_end, product_key_hash, product_key_prefix, has_paid_order, updated_at
                 FROM user_entitlements WHERE product_key_hash = $1",
                &[&key_hash],
            )
            .await
            .map_err(|e| format!("PG query user_entitlements by key failed: {}", e))?;
        return Ok(row.map(|r| UserEntitlement {
            user_id: r.get(0),
            entitlement_state: r.get(1),
            commercial_use_allowed: r.get(2),
            polar_customer_id: r.get(3),
            polar_subscription_id: r.get(4),
            polar_status: r.get(5),
            trial_started_at: r.get(6),
            trial_ends_at: r.get(7),
            current_period_end: r.get(8),
            product_key_hash: r.get(9),
            product_key_prefix: r.get(10),
            has_paid_order: r.get(11),
            updated_at: r.get(12),
        }));
    }
    if let Some(db) = sqlite_pool {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        let row = conn
            .query_row(
                "SELECT user_id, entitlement_state, commercial_use_allowed, polar_customer_id,
                        polar_subscription_id, polar_status, trial_started_at, trial_ends_at,
                        current_period_end, product_key_hash, product_key_prefix, has_paid_order, updated_at
                 FROM user_entitlements WHERE product_key_hash = ?1",
                [key_hash],
                sqlite_row_to_entitlement,
            )
            .optional()
            .map_err(|e| format!("SQLite query user_entitlements by key failed: {}", e))?;
        return Ok(row);
    }
    Err("No database configured".to_string())
}

pub async fn get_entitlement_by_polar_subscription(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    polar_subscription_id: &str,
) -> Result<Option<UserEntitlement>, String> {
    if let Some(pg) = pg_pool {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        let row = client
            .query_opt(
                "SELECT user_id, entitlement_state, commercial_use_allowed, polar_customer_id,
                        polar_subscription_id, polar_status, trial_started_at, trial_ends_at,
                        current_period_end, product_key_hash, product_key_prefix, has_paid_order, updated_at
                 FROM user_entitlements WHERE polar_subscription_id = $1",
                &[&polar_subscription_id],
            )
            .await
            .map_err(|e| format!("PG query user_entitlements by sub failed: {}", e))?;
        return Ok(row.map(|r| UserEntitlement {
            user_id: r.get(0),
            entitlement_state: r.get(1),
            commercial_use_allowed: r.get(2),
            polar_customer_id: r.get(3),
            polar_subscription_id: r.get(4),
            polar_status: r.get(5),
            trial_started_at: r.get(6),
            trial_ends_at: r.get(7),
            current_period_end: r.get(8),
            product_key_hash: r.get(9),
            product_key_prefix: r.get(10),
            has_paid_order: r.get(11),
            updated_at: r.get(12),
        }));
    }
    if let Some(db) = sqlite_pool {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        let row = conn
            .query_row(
                "SELECT user_id, entitlement_state, commercial_use_allowed, polar_customer_id,
                        polar_subscription_id, polar_status, trial_started_at, trial_ends_at,
                        current_period_end, product_key_hash, product_key_prefix, has_paid_order, updated_at
                 FROM user_entitlements WHERE polar_subscription_id = ?1",
                [polar_subscription_id],
                sqlite_row_to_entitlement,
            )
            .optional()
            .map_err(|e| format!("SQLite query user_entitlements by sub failed: {}", e))?;
        return Ok(row);
    }
    Err("No database configured".to_string())
}

fn sqlite_row_to_entitlement(row: &rusqlite::Row<'_>) -> Result<UserEntitlement, rusqlite::Error> {
    let comm: i64 = row.get(2)?;
    let paid: i64 = row.get(11)?;
    Ok(UserEntitlement {
        user_id: row.get(0)?,
        entitlement_state: row.get(1)?,
        commercial_use_allowed: comm != 0,
        polar_customer_id: row.get(3)?,
        polar_subscription_id: row.get(4)?,
        polar_status: row.get(5)?,
        trial_started_at: row.get(6)?,
        trial_ends_at: row.get(7)?,
        current_period_end: row.get(8)?,
        product_key_hash: row.get(9)?,
        product_key_prefix: row.get(10)?,
        has_paid_order: paid != 0,
        updated_at: row.get(12)?,
    })
}

pub async fn upsert_entitlement(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    ent: &UserEntitlement,
) -> Result<(), String> {
    if let Some(pg) = pg_pool {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        client
            .execute(
                "INSERT INTO user_entitlements (
                    user_id, entitlement_state, commercial_use_allowed, polar_customer_id,
                    polar_subscription_id, polar_status, trial_started_at, trial_ends_at,
                    current_period_end, product_key_hash, product_key_prefix, has_paid_order, updated_at
                ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
                ON CONFLICT (user_id) DO UPDATE SET
                    entitlement_state = EXCLUDED.entitlement_state,
                    commercial_use_allowed = EXCLUDED.commercial_use_allowed,
                    polar_customer_id = EXCLUDED.polar_customer_id,
                    polar_subscription_id = EXCLUDED.polar_subscription_id,
                    polar_status = EXCLUDED.polar_status,
                    trial_started_at = EXCLUDED.trial_started_at,
                    trial_ends_at = EXCLUDED.trial_ends_at,
                    current_period_end = EXCLUDED.current_period_end,
                    product_key_hash = EXCLUDED.product_key_hash,
                    product_key_prefix = EXCLUDED.product_key_prefix,
                    has_paid_order = EXCLUDED.has_paid_order,
                    updated_at = EXCLUDED.updated_at",
                &[
                    &ent.user_id,
                    &ent.entitlement_state,
                    &ent.commercial_use_allowed,
                    &ent.polar_customer_id,
                    &ent.polar_subscription_id,
                    &ent.polar_status,
                    &ent.trial_started_at,
                    &ent.trial_ends_at,
                    &ent.current_period_end,
                    &ent.product_key_hash,
                    &ent.product_key_prefix,
                    &ent.has_paid_order,
                    &ent.updated_at,
                ],
            )
            .await
            .map_err(|e| format!("PG upsert user_entitlements failed: {}", e))?;
        return Ok(());
    }
    if let Some(db) = sqlite_pool {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        conn.execute(
            "INSERT INTO user_entitlements (
                user_id, entitlement_state, commercial_use_allowed, polar_customer_id,
                polar_subscription_id, polar_status, trial_started_at, trial_ends_at,
                current_period_end, product_key_hash, product_key_prefix, has_paid_order, updated_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
            ON CONFLICT(user_id) DO UPDATE SET
                entitlement_state = excluded.entitlement_state,
                commercial_use_allowed = excluded.commercial_use_allowed,
                polar_customer_id = excluded.polar_customer_id,
                polar_subscription_id = excluded.polar_subscription_id,
                polar_status = excluded.polar_status,
                trial_started_at = excluded.trial_started_at,
                trial_ends_at = excluded.trial_ends_at,
                current_period_end = excluded.current_period_end,
                product_key_hash = excluded.product_key_hash,
                product_key_prefix = excluded.product_key_prefix,
                has_paid_order = excluded.has_paid_order,
                updated_at = excluded.updated_at",
            rusqlite::params![
                ent.user_id,
                ent.entitlement_state,
                if ent.commercial_use_allowed { 1i64 } else { 0i64 },
                ent.polar_customer_id,
                ent.polar_subscription_id,
                ent.polar_status,
                ent.trial_started_at,
                ent.trial_ends_at,
                ent.current_period_end,
                ent.product_key_hash,
                ent.product_key_prefix,
                if ent.has_paid_order { 1i64 } else { 0i64 },
                ent.updated_at,
            ],
        )
        .map_err(|e| format!("SQLite upsert user_entitlements failed: {}", e))?;
        return Ok(());
    }
    Err("No database configured".to_string())
}

pub async fn has_claimed_stage1_trial(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    email_hash: &str,
) -> Result<bool, String> {
    if let Some(pg) = pg_pool {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        let row = client
            .query_opt(
                "SELECT 1 FROM trial_claims WHERE email_hash = $1",
                &[&email_hash],
            )
            .await
            .map_err(|e| format!("PG query trial_claims failed: {}", e))?;
        return Ok(row.is_some());
    }
    if let Some(db) = sqlite_pool {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        let row: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM trial_claims WHERE email_hash = ?1",
                [email_hash],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("SQLite query trial_claims failed: {}", e))?;
        return Ok(row.is_some());
    }
    Err("No database configured".to_string())
}

pub async fn record_stage1_trial_claim(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    email_hash: &str,
    user_id: &str,
) -> Result<bool, String> {
    let now = Utc::now().timestamp();
    if let Some(pg) = pg_pool {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        let rows = client
            .execute(
                "INSERT INTO trial_claims (email_hash, user_id, claimed_at)
                 VALUES ($1, $2, $3)
                 ON CONFLICT (email_hash) DO NOTHING",
                &[&email_hash, &user_id, &now],
            )
            .await
            .map_err(|e| format!("PG insert trial_claims failed: {}", e))?;
        return Ok(rows > 0);
    }
    if let Some(db) = sqlite_pool {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        let rows = conn
            .execute(
                "INSERT OR IGNORE INTO trial_claims (email_hash, user_id, claimed_at)
                 VALUES (?1, ?2, ?3)",
                rusqlite::params![email_hash, user_id, now],
            )
            .map_err(|e| format!("SQLite insert trial_claims failed: {}", e))?;
        return Ok(rows > 0);
    }
    Err("No database configured".to_string())
}

pub async fn find_user_id_by_email(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    email: &str,
) -> Result<Option<String>, String> {
    let lower = email.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return Ok(None);
    }
    if let Some(pg) = pg_pool {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        let row = client
            .query_opt("SELECT id FROM users WHERE LOWER(email) = $1", &[&lower])
            .await
            .map_err(|e| format!("PG lookup user by email failed: {}", e))?;
        return Ok(row.map(|r| r.get(0)));
    }
    if let Some(db) = sqlite_pool {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        let row: Option<String> = conn
            .query_row(
                "SELECT id FROM users WHERE LOWER(email) = ?1",
                [&lower],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("SQLite lookup user by email failed: {}", e))?;
        return Ok(row);
    }
    Err("No database configured".to_string())
}

pub async fn user_exists(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    user_id: &str,
) -> Result<bool, String> {
    if let Some(pg) = pg_pool {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        let row = client
            .query_opt("SELECT 1 FROM users WHERE id = $1", &[&user_id])
            .await
            .map_err(|e| format!("PG user_exists failed: {}", e))?;
        return Ok(row.is_some());
    }
    if let Some(db) = sqlite_pool {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        let row: Option<i64> = conn
            .query_row("SELECT 1 FROM users WHERE id = ?1", [user_id], |r| r.get(0))
            .optional()
            .map_err(|e| format!("SQLite user_exists failed: {}", e))?;
        return Ok(row.is_some());
    }
    Err("No database configured".to_string())
}

// ── Polar Webhook Event Processor ─────────────────────────────────────────────

fn parse_iso_timestamp(val: Option<&Value>) -> Option<i64> {
    let s = val?.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|dt| dt.timestamp())
}

fn extract_str(val: &Value, path: &[&str]) -> Option<String> {
    let mut cur = val;
    for key in path {
        cur = cur.get(*key)?;
    }
    cur.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

#[derive(Debug, Clone)]
pub struct WebhookApplyResult {
    pub event_type: String,
    pub duplicate: bool,
    pub user_id: Option<String>,
    pub new_state: Option<String>,
    pub commercial_use_allowed: Option<bool>,
    pub newly_minted_product_key: Option<String>,
}

/// Applies a verified Polar webhook payload idempotently to `user_entitlements`.
///
/// Supported events:
/// - `subscription.created`, `subscription.updated`, `subscription.active`, `subscription.cycled`
/// - `subscription.canceled`, `subscription.revoked`
/// - `order.paid`, `order.refunded`
pub async fn apply_polar_webhook_event(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    webhook_id: &str,
    payload: &Value,
) -> Result<WebhookApplyResult, String> {
    let event_type = payload
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing 'type' field in Polar webhook payload".to_string())?
        .to_string();

    let data = payload
        .get("data")
        .ok_or_else(|| "Missing 'data' field in Polar webhook payload".to_string())?;

    let object_id = extract_str(data, &["id"]);

    // 1. Idempotency check
    let inserted = record_webhook_idempotent(
        pg_pool,
        sqlite_pool,
        webhook_id,
        &event_type,
        object_id.as_deref(),
    )
    .await?;

    if !inserted {
        return Ok(WebhookApplyResult {
            event_type,
            duplicate: true,
            user_id: None,
            new_state: None,
            commercial_use_allowed: None,
            newly_minted_product_key: None,
        });
    }

    // 2. Resolve internal user_id (external_id -> metadata -> subscription_id -> email)
    let subscription_id_hint = if event_type.starts_with("subscription.") {
        extract_str(data, &["id"])
    } else {
        extract_str(data, &["subscription_id"])
            .or_else(|| extract_str(data, &["subscription", "id"]))
    };

    let external_id_candidate = extract_str(data, &["customer", "external_id"])
        .or_else(|| extract_str(data, &["external_customer_id"]))
        .or_else(|| extract_str(data, &["metadata", "nefertiti_user_id"]));

    let mut resolved_user_id: Option<String> = None;
    if let Some(ext) = external_id_candidate {
        if user_exists(pg_pool, sqlite_pool, &ext).await? {
            resolved_user_id = Some(ext);
        }
    }
    if resolved_user_id.is_none() {
        if let Some(sub_id) = subscription_id_hint.as_deref() {
            if let Some(existing) =
                get_entitlement_by_polar_subscription(pg_pool, sqlite_pool, sub_id).await?
            {
                resolved_user_id = Some(existing.user_id);
            }
        }
    }
    if resolved_user_id.is_none() {
        if let Some(email) = extract_str(data, &["customer", "email"])
            .or_else(|| extract_str(data, &["customer_email"]))
        {
            resolved_user_id = find_user_id_by_email(pg_pool, sqlite_pool, &email).await?;
        }
    }

    let Some(user_id) = resolved_user_id else {
        tracing::warn!(
            "⚠️ Polar webhook '{}' (id={}) could not be matched to a local user; recorded for idempotency",
            event_type,
            webhook_id
        );
        return Ok(WebhookApplyResult {
            event_type,
            duplicate: false,
            user_id: None,
            new_state: None,
            commercial_use_allowed: None,
            newly_minted_product_key: None,
        });
    };

    let mut ent = get_entitlement_by_user(pg_pool, sqlite_pool, &user_id)
        .await?
        .unwrap_or_else(|| UserEntitlement::empty_for(&user_id));

    let now = Utc::now().timestamp();
    let mut newly_minted_product_key: Option<String> = None;

    if let Some(cust_id) =
        extract_str(data, &["customer_id"]).or_else(|| extract_str(data, &["customer", "id"]))
    {
        ent.polar_customer_id = Some(cust_id);
    }

    match event_type.as_str() {
        "subscription.created"
        | "subscription.updated"
        | "subscription.active"
        | "subscription.cycled" => {
            if let Some(sub_id) = extract_str(data, &["id"]) {
                ent.polar_subscription_id = Some(sub_id);
            }
            let status = extract_str(data, &["status"]).unwrap_or_else(|| {
                if event_type == "subscription.active" {
                    "active".to_string()
                } else {
                    "unknown".to_string()
                }
            });
            ent.polar_status = Some(status.clone());

            if let Some(ts) = parse_iso_timestamp(data.get("trial_start")) {
                ent.trial_started_at = Some(ts);
            }
            if let Some(te) = parse_iso_timestamp(data.get("trial_end")) {
                ent.trial_ends_at = Some(te);
            }
            if let Some(cpe) = parse_iso_timestamp(data.get("current_period_end")) {
                ent.current_period_end = Some(cpe);
            }

            match status.as_str() {
                "trialing" => {
                    ent.entitlement_state = "trial_card".to_string();
                    ent.commercial_use_allowed = false;
                    // Ensure the user has a personal Product Key even if they skipped Stage 1
                    if ent.product_key_hash.is_none() {
                        let key = mint_personal_product_key();
                        ent.product_key_hash = Some(hash_product_key(&key));
                        ent.product_key_prefix = Some(product_key_prefix(&key));
                        newly_minted_product_key = Some(key);
                    }
                }
                "active" => {
                    // Only grant commercial use if a paid order (>0) has already cleared.
                    // If `order.paid` arrives right after `subscription.active`/`cycled`,
                    // `order.paid` will immediately flip `has_paid_order` and `commercial_use_allowed`.
                    ent.entitlement_state = "active_paid".to_string();
                    ent.commercial_use_allowed = ent.has_paid_order;
                    if ent.product_key_hash.is_none() {
                        let key = mint_personal_product_key();
                        ent.product_key_hash = Some(hash_product_key(&key));
                        ent.product_key_prefix = Some(product_key_prefix(&key));
                        newly_minted_product_key = Some(key);
                    }
                }
                "past_due" | "unpaid" => {
                    ent.entitlement_state = "past_due".to_string();
                    ent.commercial_use_allowed = false;
                }
                "canceled" => {
                    // If Polar marks status canceled directly (not just cancel_at_period_end),
                    // disable commercial use immediately if period already ended.
                    let period_still_valid = ent
                        .current_period_end
                        .map(|end| now < end)
                        .unwrap_or(false);
                    if !period_still_valid {
                        ent.entitlement_state = "revoked".to_string();
                        ent.commercial_use_allowed = false;
                    }
                }
                "revoked" | "incomplete_expired" => {
                    ent.entitlement_state = "revoked".to_string();
                    ent.commercial_use_allowed = false;
                }
                _ => {}
            }
        }
        "subscription.canceled" => {
            if let Some(sub_id) = extract_str(data, &["id"]) {
                ent.polar_subscription_id = Some(sub_id);
            }
            let cancel_at_period_end = data
                .get("cancel_at_period_end")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if let Some(cpe) = parse_iso_timestamp(data.get("current_period_end")) {
                ent.current_period_end = Some(cpe);
            }
            ent.polar_status = Some("canceled".to_string());
            if !cancel_at_period_end {
                ent.entitlement_state = "revoked".to_string();
                ent.commercial_use_allowed = false;
            }
        }
        "subscription.revoked" => {
            if let Some(sub_id) = extract_str(data, &["id"]) {
                ent.polar_subscription_id = Some(sub_id);
            }
            ent.polar_status = Some("revoked".to_string());
            ent.entitlement_state = "revoked".to_string();
            ent.commercial_use_allowed = false;
        }
        "order.paid" => {
            if let Some(sub_id) = extract_str(data, &["subscription_id"])
                .or_else(|| extract_str(data, &["subscription", "id"]))
            {
                ent.polar_subscription_id = Some(sub_id);
            }
            let total_amount = data
                .get("total_amount")
                .or_else(|| data.get("amount"))
                .or_else(|| data.get("net_amount"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);

            if total_amount > 0 {
                ent.has_paid_order = true;
                ent.polar_status = Some("active".to_string());
                ent.entitlement_state = "active_paid".to_string();
                ent.commercial_use_allowed = true;
                if let Some(cpe) = parse_iso_timestamp(data.get("subscription").and_then(|s| s.get("current_period_end"))) {
                    ent.current_period_end = Some(cpe);
                }
                if ent.product_key_hash.is_none() {
                    let key = mint_personal_product_key();
                    ent.product_key_hash = Some(hash_product_key(&key));
                    ent.product_key_prefix = Some(product_key_prefix(&key));
                    newly_minted_product_key = Some(key);
                }
            } else {
                // $0 invoice generated at start of 14-day card trial: NEVER unlocks commercial use!
                if ent.entitlement_state != "active_paid" {
                    ent.entitlement_state = "trial_card".to_string();
                    ent.commercial_use_allowed = false;
                }
            }
        }
        "order.refunded" => {
            ent.commercial_use_allowed = false;
            ent.has_paid_order = false;
            ent.entitlement_state = "revoked".to_string();
            ent.polar_status = Some("refunded".to_string());
        }
        _ => {
            tracing::info!("ℹ️ Ignored Polar webhook event type '{}'", event_type);
        }
    }

    ent.updated_at = now;
    upsert_entitlement(pg_pool, sqlite_pool, &ent).await?;

    Ok(WebhookApplyResult {
        event_type,
        duplicate: false,
        user_id: Some(user_id),
        new_state: Some(ent.entitlement_state),
        commercial_use_allowed: Some(ent.commercial_use_allowed),
        newly_minted_product_key,
    })
}

/// Applies a fetched Polar subscription object (e.g. after `sync_polar_checkout` or `end_polar_trial_early`).
pub async fn sync_entitlement_from_polar_subscription(
    pg_pool: Option<&PgPool>,
    sqlite_pool: Option<&r2d2::Pool<SqliteConnectionManager>>,
    user_id: &str,
    sub: &Value,
    confirmed_paid_order: bool,
) -> Result<(UserEntitlement, Option<String>), String> {
    let mut ent = get_entitlement_by_user(pg_pool, sqlite_pool, user_id)
        .await?
        .unwrap_or_else(|| UserEntitlement::empty_for(user_id));

    if let Some(sub_id) = extract_str(sub, &["id"]) {
        ent.polar_subscription_id = Some(sub_id);
    }
    if let Some(cust_id) =
        extract_str(sub, &["customer_id"]).or_else(|| extract_str(sub, &["customer", "id"]))
    {
        ent.polar_customer_id = Some(cust_id);
    }

    let status = extract_str(sub, &["status"]).unwrap_or_else(|| "unknown".to_string());
    ent.polar_status = Some(status.clone());
    if let Some(ts) = parse_iso_timestamp(sub.get("trial_start")) {
        ent.trial_started_at = Some(ts);
    }
    if let Some(te) = parse_iso_timestamp(sub.get("trial_end")) {
        ent.trial_ends_at = Some(te);
    }
    if let Some(cpe) = parse_iso_timestamp(sub.get("current_period_end")) {
        ent.current_period_end = Some(cpe);
    }

    if confirmed_paid_order {
        ent.has_paid_order = true;
    }

    let mut newly_minted_key = None;
    match status.as_str() {
        "trialing" => {
            ent.entitlement_state = "trial_card".to_string();
            ent.commercial_use_allowed = false;
            if ent.product_key_hash.is_none() {
                let key = mint_personal_product_key();
                ent.product_key_hash = Some(hash_product_key(&key));
                ent.product_key_prefix = Some(product_key_prefix(&key));
                newly_minted_key = Some(key);
            }
        }
        "active" => {
            ent.entitlement_state = "active_paid".to_string();
            ent.commercial_use_allowed = ent.has_paid_order;
            if ent.product_key_hash.is_none() {
                let key = mint_personal_product_key();
                ent.product_key_hash = Some(hash_product_key(&key));
                ent.product_key_prefix = Some(product_key_prefix(&key));
                newly_minted_key = Some(key);
            }
        }
        "past_due" | "unpaid" => {
            ent.entitlement_state = "past_due".to_string();
            ent.commercial_use_allowed = false;
        }
        "revoked" | "canceled" => {
            ent.entitlement_state = "revoked".to_string();
            ent.commercial_use_allowed = false;
        }
        _ => {}
    }

    ent.updated_at = Utc::now().timestamp();
    upsert_entitlement(pg_pool, sqlite_pool, &ent).await?;
    Ok((ent, newly_minted_key))
}

/// Helper to build the initial Stage 1 14-day no-card trial entitlement.
pub fn build_stage1_entitlement(
    existing: Option<UserEntitlement>,
    user_id: &str,
) -> (UserEntitlement, String) {
    let now = Utc::now().timestamp();
    let ends_at = (Utc::now() + ChronoDuration::days(STAGE1_TRIAL_DAYS)).timestamp();
    let mut ent = existing.unwrap_or_else(|| UserEntitlement::empty_for(user_id));
    let key = mint_personal_product_key();
    ent.entitlement_state = "trial_nocard".to_string();
    ent.commercial_use_allowed = false;
    ent.trial_started_at = Some(now);
    ent.trial_ends_at = Some(ends_at);
    ent.product_key_hash = Some(hash_product_key(&key));
    ent.product_key_prefix = Some(product_key_prefix(&key));
    ent.updated_at = now;
    (ent, key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn make_headers(id: &str, ts: i64, sig: &str) -> HeaderMap {
        let mut map = HeaderMap::new();
        map.insert("webhook-id", HeaderValue::from_str(id).unwrap());
        map.insert("webhook-timestamp", HeaderValue::from_str(&ts.to_string()).unwrap());
        map.insert("webhook-signature", HeaderValue::from_str(sig).unwrap());
        map
    }

    #[test]
    fn verifies_whsec_standard_webhook_signature_and_rejects_tampering() {
        // Real 32-byte base64 key with whsec_ prefix (same format as Polar uses_standard_webhook_signature=true)
        let secret = format!("whsec_{}", BASE64_STD.encode([42u8; 32]));
        let body = br#"{"type":"subscription.created","data":{"id":"sub_1","status":"trialing"}}"#;
        let now = 1_765_000_000;
        let sig = compute_standard_webhook_signature("msg_abc123", now, body, &secret).unwrap();
        let headers = make_headers("msg_abc123", now, &sig);

        let verified = verify_polar_webhook_signature(body, &headers, &secret, now + 5, 300)
            .expect("valid whsec_ signature must pass");
        assert_eq!(verified.webhook_id, "msg_abc123");

        // Tampered body must fail
        let tampered = br#"{"type":"subscription.created","data":{"id":"sub_1","status":"active"}}"#;
        assert!(verify_polar_webhook_signature(tampered, &headers, &secret, now + 5, 300).is_err());

        // Stale timestamp (>300s) must fail
        assert!(verify_polar_webhook_signature(body, &headers, &secret, now + 600, 300).is_err());

        // Wrong secret must fail
        let wrong_secret = format!("whsec_{}", BASE64_STD.encode([99u8; 32]));
        assert!(verify_polar_webhook_signature(body, &headers, &wrong_secret, now + 5, 300).is_err());
    }

    #[test]
    fn verifies_legacy_polar_whs_raw_secret() {
        let secret = "polar_whs_test_legacy_secret_value_123456";
        let body = br#"{"type":"order.paid","data":{"id":"ord_1","total_amount":1900}}"#;
        let now = 1_765_000_000;
        let sig = compute_standard_webhook_signature("msg_legacy", now, body, secret).unwrap();
        let headers = make_headers("msg_legacy", now, &sig);

        assert!(verify_polar_webhook_signature(body, &headers, secret, now, 300).is_ok());
    }

    #[test]
    fn canonicalizes_email_aliases_and_detects_disposable_domains() {
        assert_eq!(
            canonicalize_email("J.Doe+trial1@googlemail.com"),
            "jdoe@gmail.com"
        );
        assert_eq!(
            hash_canonical_email("jane.doe+foo@gmail.com"),
            hash_canonical_email("JANEDOE@gmail.com")
        );
        assert!(is_disposable_email_domain("test@mailinator.com"));
        assert!(!is_disposable_email_domain("founder@nefertitiai.com"));
    }

    #[tokio::test]
    async fn full_webhook_lifecycle_and_commercial_use_gating() {
        let manager = SqliteConnectionManager::memory();
        let pool = r2d2::Pool::new(manager).unwrap();
        {
            let conn = pool.get().unwrap();
            conn.execute(
                "CREATE TABLE users (id TEXT PRIMARY KEY, email TEXT NOT NULL UNIQUE);",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO users (id, email) VALUES ('user_1', 'alice@nefertitiai.com');",
                [],
            )
            .unwrap();
            init_sqlite_tables(&conn).unwrap();
        }

        // 1. Stage 2: subscription.created with status=trialing -> trial_card, commercial=false
        let ev_trial = json!({
            "type": "subscription.created",
            "data": {
                "id": "sub_beta_1",
                "status": "trialing",
                "customer_id": "cust_1",
                "trial_start": "2026-12-16T00:00:00Z",
                "trial_end": "2026-12-30T00:00:00Z",
                "current_period_end": "2026-12-30T00:00:00Z",
                "customer": {
                    "id": "cust_1",
                    "external_id": "user_1",
                    "email": "alice@nefertitiai.com"
                }
            }
        });
        let r1 = apply_polar_webhook_event(None, Some(&pool), "wh_1", &ev_trial)
            .await
            .unwrap();
        assert!(!r1.duplicate);
        assert_eq!(r1.new_state.as_deref(), Some("trial_card"));
        assert_eq!(r1.commercial_use_allowed, Some(false));
        assert!(r1.newly_minted_product_key.is_some());

        // 2. Duplicate webhook-id must be ignored idempotently
        let r1_dup = apply_polar_webhook_event(None, Some(&pool), "wh_1", &ev_trial)
            .await
            .unwrap();
        assert!(r1_dup.duplicate);

        // 3. $0 trial invoice (order.paid total_amount=0) must NOT unlock commercial use
        let ev_zero_order = json!({
            "type": "order.paid",
            "data": {
                "id": "ord_zero",
                "subscription_id": "sub_beta_1",
                "total_amount": 0,
                "customer": { "external_id": "user_1" }
            }
        });
        let r2 = apply_polar_webhook_event(None, Some(&pool), "wh_2", &ev_zero_order)
            .await
            .unwrap();
        assert_eq!(r2.new_state.as_deref(), Some("trial_card"));
        assert_eq!(r2.commercial_use_allowed, Some(false));

        // 4. Stage 3 conversion: subscription.updated (status=active) before order.paid
        let ev_active = json!({
            "type": "subscription.updated",
            "data": {
                "id": "sub_beta_1",
                "status": "active",
                "current_period_end": "2027-01-30T00:00:00Z",
                "customer": { "external_id": "user_1" }
            }
        });
        let r3 = apply_polar_webhook_event(None, Some(&pool), "wh_3", &ev_active)
            .await
            .unwrap();
        assert_eq!(r3.new_state.as_deref(), Some("active_paid"));
        // Still false until paid order (>0) clears!
        assert_eq!(r3.commercial_use_allowed, Some(false));

        // 5. Real $19.00 order.paid arrives -> commercial_use_allowed flips TRUE, same Product Key preserved
        let ev_paid = json!({
            "type": "order.paid",
            "data": {
                "id": "ord_paid_19",
                "subscription_id": "sub_beta_1",
                "total_amount": 1900,
                "customer": { "external_id": "user_1" }
            }
        });
        let r4 = apply_polar_webhook_event(None, Some(&pool), "wh_4", &ev_paid)
            .await
            .unwrap();
        assert_eq!(r4.new_state.as_deref(), Some("active_paid"));
        assert_eq!(r4.commercial_use_allowed, Some(true));
        assert!(r4.newly_minted_product_key.is_none(), "must preserve existing product key");

        // 6. Revocation disables access & commercial use immediately
        let ev_revoked = json!({
            "type": "subscription.revoked",
            "data": {
                "id": "sub_beta_1",
                "status": "revoked",
                "customer": { "external_id": "user_1" }
            }
        });
        let r5 = apply_polar_webhook_event(None, Some(&pool), "wh_5", &ev_revoked)
            .await
            .unwrap();
        assert_eq!(r5.new_state.as_deref(), Some("revoked"));
        assert_eq!(r5.commercial_use_allowed, Some(false));
    }
}
