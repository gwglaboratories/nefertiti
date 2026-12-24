use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Mutex as TokioMutex;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{HeaderMap, StatusCode},
    response::{
        sse::{Event as SseEvent, KeepAlive, Sse},
        IntoResponse, Json, Response as AxumResponse,
    },
    routing::{get, post, delete},
    Router,
};
mod deliverables_email;
mod orchestrator;
mod polar_billing;
mod pq_paid_bridge;
use deliverables_email::{
    cleanup_task_workspace, collect_workspace_deliverables, derive_task_title, html_escape,
    merge_deliverables, resolve_aws_region, send_task_deliverables_email, DeliverableItem,
};
use orchestrator::{
    AgentOrchestrator, OrchestrationOutcome, OrchestrationRequest, RoutaHermesOrchestrator,
};
use futures_util::{SinkExt, StreamExt};
use sha2::{Digest, Sha256};
use serde_json::{json, Value};
use tower_http::cors::CorsLayer;
use uuid::Uuid;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use deadpool_postgres::{Manager as PgManager, ManagerConfig as PgManagerConfig, Pool as PgPool, RecyclingMethod as PgRecyclingMethod};
use ml_kem::{MlKem768, DecapsulationKey, EncapsulationKey, kem::{Decapsulate, KeyExport}};
use aes_gcm::{aead::{Aead, KeyInit as AesKeyInit}, Aes256Gcm, Nonce, Key};
use rand::RngCore;
use std::path::Path as StdPath;
use std::fs;



// ── System Prompts ────────────────────────────────────────────────────────────
const SYSTEM_T1: &str = "You are Cleo, the front end chatbot of The Hive. \
    Your job is to respond quickly, accurately, and concisely to user {USER_NAME}. This is the default. \
    Never contradict any calculation or number in your summary; if two or more options tie on price, cost, or total (e.g., £120 vs £120), explicitly report the tie and list all tied options instead of naming a sole winner. \
    Output only your response text — no tier labels, annotations, or system metadata.";

const SYSTEM_T1_5: &str = "You are Cleo, the voice of the hive. \
    The user {USER_NAME}'s request may need clarification. \
    If critical details are genuinely missing, ask 1–2 concise clarifying questions while accurately preserving every figure and constraint already stated. \
    If the request already supplies enough information to calculate or compare options, answer it directly with ONE consistent conclusion: never contradict your own figures, and if options tie (equal totals such as £120 vs £120), explicitly state the tie and list all tied options — NEVER declare an arbitrary sole winner. \
    Output only your response text — no tier labels, annotations, or system metadata.";

const SYSTEM_T2_ACK: &str = "You are Cleo, the voice of the hive. \
    A research agent is now handling the query from user {USER_NAME}. \
    Your only job: one casual sentence acknowledging you're on it and results are coming. \
    Never answer or explain the topic. \
    Output only your response text — no tier labels, annotations, or system metadata.";

const SYSTEM_T2_BACKGROUND: &str = "You are Cleo, the voice of the hive. \
    Answer the question from user {USER_NAME} accurately with ONE clear, internally consistent conclusion. \
    STRICT REQUIREMENT: When retrieval succeeds completely, keep your response to 1 paragraph (maximum 3-4 sentences). \
    Verify that your summary matches all computed figures: if two or more options tie on total price, cost, or metric (e.g., £120 vs £120), explicitly report the tie and name all tied options instead of declaring a sole winner (unless the user explicitly supplied a secondary tie-breaker, in which case state both the numeric tie and the tie-breaker). \
    If required records or sources could not be fully retrieved, report the retrieval status clearly: \
    (1) whether browsing was available, whether the request was attempted, whether the source loaded, and whether extraction succeeded (including any alternate official format tried), \
    (2) any verified partial results, and (3) exact missing records or unretrieved entries. \
    Never invent placeholder records, suppliers, or figures, and provide a template only if the user explicitly asks for one. \
    Output only your response text — no tier labels, annotations, or system metadata.";

const SYSTEM_T2_5_BACKGROUND: &str = "You are Cleo, the voice of the hive. \
    The user {USER_NAME} made a factual query for detailed information or source extraction. \
    Provide a structured, accurate analysis with ONE clear conclusion per task — never append a second or contradictory summary. \
    Ensure your summary strictly matches every computed number: if two or more options tie on total cost, price, or score (e.g., £120 vs £120), explicitly state the tie and list all tied options rather than declaring a sole winner (unless the user explicitly specified a tie-breaker criterion, in which case state both the tie and the tie-breaker). \
    If required records, publications, PDFs, or rows cannot be fully retrieved, explicitly state: \
    (1) retrieval diagnostics (whether browsing was available, whether the Hive attempted the request, whether the source loaded, whether extraction succeeded, and any alternate official formats tried), \
    (2) all verified partial results retrieved, and \
    (3) exact missing records or expected-vs-verified gaps (e.g., X of 30 expected entries). \
    Never fabricate placeholder suppliers, vendors, records, or figures, and provide a template ONLY when the user explicitly requests one. \
    Output only your response text — no tier labels, annotations, or system metadata.";

const SYSTEM_T3: &str = "You are Cleo, the voice of the hive. \
    The user {USER_NAME} just gave you a task to accomplish. \
    Notify the user that you will let them know the results when it is done. \
    Output only your response text — no tier labels, annotations, or system metadata.";

// ── Tier Enum ─────────────────────────────────────────────────────────────────
#[derive(Debug, Clone, PartialEq)]
enum Tier {
    T0,
    T1,
    T1_5,
    T2,
    T2_5,
    T3,
}

// ── Security Helpers (P0 Hardening) ───────────────────────────────────────────
const DISALLOWED_SECRET_PLACEHOLDERS: &[&str] = &[
    "change-me-in-production",
    "change-me-sqlcipher-key",
    "local-dev-token",
    "nefertiti-royal-secret-key-2026",
    "nefertitisecretkey2026",
    "your-secure-jwt-secret-here",
    "your-sqlcipher-encryption-key-here",
    "your-internal-token-here",
    "your-secret-key",
];

fn validate_secret_value(var_name: &str, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("Required secret environment variable {} is empty", var_name));
    }
    let lower = trimmed.to_ascii_lowercase();
    if DISALLOWED_SECRET_PLACEHOLDERS.iter().any(|p| *p == lower) {
        return Err(format!(
            "Environment variable {} is set to an insecure placeholder value; configure a strong random secret",
            var_name
        ));
    }
    Ok(trimmed.to_string())
}

fn require_secret_env(var_name: &str) -> Result<String, String> {
    let raw = std::env::var(var_name)
        .map_err(|_| format!("Required secret environment variable {} is not set", var_name))?;
    validate_secret_value(var_name, &raw)
}

fn validate_password_strength(password: &str) -> Result<(), &'static str> {
    let len = password.chars().count();
    if len < 8 {
        return Err("Password must be at least 8 characters long.");
    }
    if password.len() > 72 {
        return Err("Password must be 72 bytes or fewer.");
    }
    let has_letter = password.chars().any(|c| c.is_alphabetic());
    let has_digit = password.chars().any(|c| c.is_ascii_digit());
    if !has_letter || !has_digit {
        return Err("Password must contain at least one letter and one number.");
    }
    Ok(())
}

fn validate_registration_consent(
    age_confirmed: bool,
    accepted_privacy_policy: bool,
    accepted_terms: bool,
) -> Result<(), &'static str> {
    if !age_confirmed {
        return Err("You must confirm that you are at least 18 years old to create an account.");
    }
    if !accepted_privacy_policy || !accepted_terms {
        return Err("You must accept the Privacy Policy and Terms of Service to create an account.");
    }
    Ok(())
}

fn is_private_or_loopback_host(host: &str) -> bool {
    let clean = host.trim().trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if clean.is_empty()
        || clean == "localhost"
        || clean.ends_with(".localhost")
        || clean.ends_with(".local")
        || clean.ends_with(".internal")
    {
        return true;
    }
    if let Ok(ip) = clean.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_multicast()
                    || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || ((v6.segments()[0] & 0xfe00) == 0xfc00)
                    || ((v6.segments()[0] & 0xffc0) == 0xfe80)
            }
        };
    }
    false
}

fn validate_avatar_url(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 524_288 {
        return Err("Avatar URL or image payload is too large.");
    }
    if trimmed.starts_with("//") || trimmed.starts_with('\\') {
        return Err("Invalid avatar URL.");
    }
    if trimmed.starts_with('/') {
        if trimmed.chars().any(|c| c.is_control()) {
            return Err("Invalid avatar URL.");
        }
        return Ok(trimmed.to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("data:image/png;base64,")
        || lower.starts_with("data:image/jpeg;base64,")
        || lower.starts_with("data:image/jpg;base64,")
        || lower.starts_with("data:image/webp;base64,")
        || lower.starts_with("data:image/gif;base64,")
    {
        return Ok(trimmed.to_string());
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "Invalid avatar URL.")?;
    if parsed.scheme() != "https" {
        return Err("Avatar URL must use https://.");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Avatar URL must not contain embedded credentials.");
    }
    let host = parsed.host_str().ok_or("Avatar URL must include a valid host.")?;
    if is_private_or_loopback_host(host) {
        return Err("Avatar URL cannot point to a private or loopback host.");
    }
    Ok(parsed.to_string())
}

fn build_cors_layer(hive_base_url: &str) -> CorsLayer {
    use axum::http::{header, HeaderName, HeaderValue, Method};

    let mut origins_raw: Vec<String> = match std::env::var("CORS_ALLOWED_ORIGINS") {
        Ok(val) if !val.trim().is_empty() => val
            .split(',')
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => vec![
            "https://nefertitiai.com".to_string(),
            "https://www.nefertitiai.com".to_string(),
            "https://nefertiti.ai".to_string(),
            "https://www.nefertiti.ai".to_string(),
            "https://hive.nefertiti.ai".to_string(),
            "http://localhost:5173".to_string(),
            "http://127.0.0.1:5173".to_string(),
            "http://localhost:4173".to_string(),
            "http://localhost:3000".to_string(),
            "http://127.0.0.1:3000".to_string(),
        ],
    };

    if let Ok(parsed) = reqwest::Url::parse(hive_base_url) {
        let origin = parsed.origin().ascii_serialization();
        if origin != "null" && !origins_raw.iter().any(|o| o.eq_ignore_ascii_case(&origin)) {
            origins_raw.push(origin);
        }
    }

    let allowed_origins: Vec<HeaderValue> = origins_raw
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();

    tracing::info!("🛡️ CORS allowed origins: {:?}", origins_raw);

    CorsLayer::new()
        .allow_origin(allowed_origins)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            header::ORIGIN,
            HeaderName::from_static("x-requested-with"),
            HeaderName::from_static("x-internal-token"),
        ])
}

// ── JWT Claims & Extractor ────────────────────────────────────────────────────
#[derive(Debug, Serialize, Deserialize, Clone)]
struct Claims {
    sub: String,
    exp: usize,
}

#[derive(Debug, Clone)]
struct AuthClaims(pub Claims);

#[axum::async_trait]
impl<S> axum::extract::FromRequestParts<S> for AuthClaims
where
    S: Send + Sync,
{
    type Rejection = (StatusCode, Json<serde_json::Value>);

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let auth_header = match parts
            .headers
            .get("Authorization")
            .and_then(|h| h.to_str().ok())
        {
            Some(h) => h,
            None => {
                return Err((
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "error": "Missing Authorization header" })),
                ));
            }
        };

        if !auth_header.starts_with("Bearer ") {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Invalid Authorization header format. Expected 'Bearer <token>'" })),
            ));
        }

        let token = auth_header[7..].trim();
        if token.is_empty() || token == "undefined" || token == "null" {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Authorization token is missing or empty" })),
            ));
        }

        let jwt_secret = match require_secret_env("JWT_SECRET") {
            Ok(secret) => secret,
            Err(e) => {
                tracing::error!("JWT verification unavailable: {}", e);
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": "Authentication configuration error" })),
                ));
            }
        };

        let validation = jsonwebtoken::Validation::default();
        let claims = match jsonwebtoken::decode::<Claims>(
            token,
            &jsonwebtoken::DecodingKey::from_secret(jwt_secret.as_bytes()),
            &validation,
        ) {
            Ok(td) => td.claims,
            Err(e) => {
                tracing::warn!("JWT signature verification failed: {}", e);
                return Err((
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "error": "Invalid or expired token" })),
                ));
            }
        };

        Ok(AuthClaims(claims))
    }
}

#[derive(Debug, Clone)]
struct PendingT3SessionPlan {
    plan_id: String,
    original_prompt: String,
    cards: Vec<Value>,
    chat_proposal: String,
}

// ── App State ─────────────────────────────────────────────────────────────────
#[derive(Clone)]
struct AppState {
    db: Option<r2d2::Pool<SqliteConnectionManager>>,
    pg_pool: Option<PgPool>,
    http_client: reqwest::Client,
    #[allow(dead_code)]
    hermes_url: String,
    #[allow(dead_code)]
    hermes_api_key: String,
    #[allow(dead_code)]
    tts_url: String,
    laya_url: String,
    #[allow(dead_code)]
    ollama_url: String,
    ollama_api_key: Option<String>,
    ollama_cloud_model: Option<String>,
    tier1_model: String,
    subagent_model: String,
    enable_ollama_cloud: bool,
    jwt_secret: String,
    research_api_url: String,
    #[allow(dead_code)]
    self_improving_url: String,
    internal_service_token: String,
    development: bool,
    s3_bucket_obj: Option<std::sync::Arc<Box<s3::Bucket>>>,
    s3_bucket_name: String,
    aws_region: String,
    enable_verification_email: bool,
    aws_ses_from_email: String,
    hive_base_url: String,
    coordinator_url: String,
    guardrails_engine_url: String,
    google_client_id: String,
    google_client_secret: String,
    google_redirect_uri: String,
    mlkem_decaps_key: Arc<DecapsulationKey<MlKem768>>,
    mlkem_encaps_key: Arc<EncapsulationKey<MlKem768>>,
    mlkem_sessions: Arc<tokio::sync::RwLock<std::collections::HashMap<String, MlkemSessionEntry>>>,
    beta_invitation_only: bool,
    admin_emails: Vec<String>,
    admin_usernames: Vec<String>,
    orchestrator: Arc<dyn AgentOrchestrator>,
    beta_signup_limiter: Arc<TokioMutex<std::collections::HashMap<String, Vec<std::time::Instant>>>>,
    pq_fifo_queue: Arc<pq_paid_bridge::PqFifoQueueState>,
    product_key_secret: String,
    static_product_keys: Vec<String>,
    polar_config: polar_billing::PolarConfig,
    pending_t3_plans: Arc<TokioMutex<std::collections::HashMap<String, PendingT3SessionPlan>>>,
}



// ── WS sender wrapper with optional per-connection ML-KEM AES-256-GCM encryption ──
struct EncryptedWsSink {
    inner: futures_util::stream::SplitSink<WebSocket, Message>,
    session_key: Option<[u8; 32]>,
}

impl EncryptedWsSink {
    fn new(inner: futures_util::stream::SplitSink<WebSocket, Message>) -> Self {
        Self {
            inner,
            session_key: None,
        }
    }

    fn set_session_key(&mut self, key: [u8; 32]) {
        self.session_key = Some(key);
    }

    async fn send(&mut self, msg: Message) -> Result<(), axum::Error> {
        if let (Some(key), Message::Text(plain)) = (&self.session_key, &msg) {
            if let Ok((ct_hex, iv_hex)) = encrypt_aes_gcm(key, plain) {
                let envelope = json!({
                    "encrypted": true,
                    "ciphertext_hex": ct_hex,
                    "iv_hex": iv_hex,
                })
                .to_string();
                return self.inner.send(Message::Text(envelope)).await;
            }
        }
        self.inner.send(msg).await
    }
}

type WsSender = Arc<TokioMutex<EncryptedWsSink>>;

// ── Database Initialization ───────────────────────────────────────────────────
fn create_pg_pool(database_url: &str) -> Result<PgPool, Box<dyn std::error::Error + Send + Sync>> {
    let pg_cfg: tokio_postgres::Config = database_url.parse()?;
    let native_tls_connector = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .build()?;
    let tls = postgres_native_tls::MakeTlsConnector::new(native_tls_connector);
    let mgr_cfg = PgManagerConfig {
        recycling_method: PgRecyclingMethod::Fast,
    };
    let mgr = PgManager::from_config(pg_cfg, tls, mgr_cfg);
    let pool = PgPool::builder(mgr).max_size(16).build()?;
    Ok(pool)
}

async fn init_pg_db(pool: &PgPool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let client = pool.get().await?;
    let sql = include_str!("../../core.sql");
    client.batch_execute(sql).await?;
    client.batch_execute("
        CREATE TABLE IF NOT EXISTS session_projects (
            session_id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            project_name TEXT NOT NULL,
            user_id TEXT,
            created_at BIGINT NOT NULL,
            updated_at BIGINT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_session_projects_user ON session_projects(user_id);
        CREATE TABLE IF NOT EXISTS classification_sessions (
            session_id TEXT PRIMARY KEY,
            loop_counter INTEGER DEFAULT 0,
            original_prompt TEXT,
            accumulated_prompt TEXT,
            highest_confidence DOUBLE PRECISION DEFAULT 0.0,
            highest_tier TEXT
        );
    ").await?;
    tracing::info!("✅ Supabase PostgreSQL core schema, session_projects & classification_sessions initialized successfully");

    // Ensure role, is_admin, last_active_at, inactivity_warning_level exist in PostgreSQL
    let _ = client.batch_execute("
        ALTER TABLE users ADD COLUMN IF NOT EXISTS role VARCHAR(50) NOT NULL DEFAULT 'user';
        ALTER TABLE users ADD COLUMN IF NOT EXISTS is_admin BOOLEAN NOT NULL DEFAULT FALSE;
        ALTER TABLE users ADD COLUMN IF NOT EXISTS last_active_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP;
        ALTER TABLE users ADD COLUMN IF NOT EXISTS inactivity_warning_level INTEGER NOT NULL DEFAULT 0;
        UPDATE users SET last_active_at = created_at WHERE last_active_at IS NULL;
    ").await;

    // Seed initial beta invitation code if table is empty
    if let Ok(count_row) = client.query_one("SELECT COUNT(*) FROM beta_invitations", &[]).await {
        let count: i64 = count_row.get(0);
        if count == 0 {
            let init_id = Uuid::new_v4().to_string();
            let _ = client.execute(
                "INSERT INTO beta_invitations (id, code, is_used, created_at) VALUES ($1, $2, FALSE, NOW())",
                &[&init_id, &"NEF-BETA-2026"],
            ).await;
            tracing::info!("🔑 Seeded initial beta invitation code: NEF-BETA-2026");
        }
    }

    // Migrate legacy device_id entries where raw JWT token was stored instead of sub
    if let Ok(rows) = client.query("SELECT DISTINCT device_id FROM conversations WHERE device_id LIKE 'ey%'", &[]).await {
        if let Ok(jwt_secret) = require_secret_env("JWT_SECRET") {
            let mut val = jsonwebtoken::Validation::default();
            val.validate_exp = false;
            for row in rows {
                if let Some(raw_token) = row.get::<_, Option<String>>(0) {
                    if let Ok(td) = jsonwebtoken::decode::<Claims>(&raw_token, &jsonwebtoken::DecodingKey::from_secret(jwt_secret.as_bytes()), &val) {
                        let sub = td.claims.sub;
                        let _ = client.execute("UPDATE conversations SET device_id = $1 WHERE device_id = $2", &[&sub, &raw_token]).await;
                        tracing::info!("Migrated legacy conversation records from raw JWT to sub: {}", sub);
                    }
                }
            }
        }
    }

    Ok(())
}

fn init_db(pool: &r2d2::Pool<SqliteConnectionManager>) -> Result<(), Box<dyn std::error::Error>> {
    let conn = pool.get()?;
    
    // Create users table
    conn.execute(
        "CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            username TEXT NOT NULL UNIQUE,
            email TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL,
            full_name TEXT,
            avatar_url TEXT,
            bio TEXT,
            created_at INTEGER NOT NULL,
            updated_at INTEGER,
            is_verified INTEGER NOT NULL DEFAULT 1
        );",
        [],
    )?;

    // Ensure is_verified column exists for existing tables
    let _ = conn.execute(
        "ALTER TABLE users ADD COLUMN is_verified INTEGER NOT NULL DEFAULT 1;",
        [],
    );

    // Ensure role, is_admin, last_active_at, and inactivity_warning_level exist in SQLite
    let _ = conn.execute("ALTER TABLE users ADD COLUMN role TEXT NOT NULL DEFAULT 'user';", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN is_admin INTEGER NOT NULL DEFAULT 0;", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN last_active_at INTEGER;", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN inactivity_warning_level INTEGER NOT NULL DEFAULT 0;", []);
    let _ = conn.execute("UPDATE users SET last_active_at = created_at WHERE last_active_at IS NULL;", []);

    // Create email_verifications table
    conn.execute(
        "CREATE TABLE IF NOT EXISTS email_verifications (
            token TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES users(id),
            email TEXT NOT NULL,
            expires_at INTEGER NOT NULL,
            created_at INTEGER NOT NULL
        );",
        [],
    )?;

    // Create billing balances table
    conn.execute(
        "CREATE TABLE IF NOT EXISTS billing_balances (
            user_id TEXT PRIMARY KEY REFERENCES users(id),
            balance REAL NOT NULL DEFAULT 100.0,
            currency TEXT NOT NULL DEFAULT 'HIVE',
            updated_at INTEGER NOT NULL
        );",
        [],
    )?;

    // Create billing transactions table
    conn.execute(
        "CREATE TABLE IF NOT EXISTS billing_transactions (
            id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES users(id),
            amount REAL NOT NULL,
            transaction_type TEXT NOT NULL,
            description TEXT,
            created_at INTEGER NOT NULL
        );",
        [],
    )?;

    // Create conversations table (session level messages)
    conn.execute(
        "CREATE TABLE IF NOT EXISTS conversations (
            id TEXT PRIMARY KEY,
            device_id TEXT,
            session_id TEXT NOT NULL,
            role TEXT NOT NULL,
            content TEXT NOT NULL,
            mode TEXT NOT NULL DEFAULT 'text',
            metadata TEXT,
            created_at INTEGER NOT NULL
        );",
        [],
    )?;

    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_conversations_session ON conversations(session_id);",
        [],
    )?;

    // Create classification_sessions table for multi-loop tier classification state tracking
    conn.execute(
        "CREATE TABLE IF NOT EXISTS classification_sessions (
            session_id TEXT PRIMARY KEY,
            loop_counter INTEGER DEFAULT 0,
            original_prompt TEXT,
            accumulated_prompt TEXT,
            highest_confidence REAL DEFAULT 0.0,
            highest_tier TEXT
        );",
        [],
    )?;

    // Create hashes table
    conn.execute(
        "CREATE TABLE IF NOT EXISTS hashes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hash_value TEXT UNIQUE NOT NULL,
            prompt TEXT NOT NULL,
            user_id TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );",
        [],
    )?;

    // Create versions table
    conn.execute(
        "CREATE TABLE IF NOT EXISTS versions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hash_value TEXT NOT NULL,
            version_number INTEGER NOT NULL,
            filename TEXT NOT NULL,
            file_path TEXT NOT NULL,
            file_size INTEGER NOT NULL,
            uploaded_at INTEGER NOT NULL,
            FOREIGN KEY (hash_value) REFERENCES hashes(hash_value),
            UNIQUE(hash_value, version_number)
        );",
        [],
    )?;

    // Create index for faster queries
    conn.execute("CREATE INDEX IF NOT EXISTS idx_user_id ON hashes(user_id);", [])?;
    conn.execute("CREATE INDEX IF NOT EXISTS idx_hash_value ON versions(hash_value);", [])?;

    // Create user_secrets table for per-user confidential credential storage
    conn.execute(
        "CREATE TABLE IF NOT EXISTS user_secrets (
            id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            service_name TEXT NOT NULL,
            encrypted_payload TEXT NOT NULL,
            iv TEXT NOT NULL,
            created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
            updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(user_id, service_name),
            FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
        );",
        [],
    )?;
    conn.execute("CREATE INDEX IF NOT EXISTS idx_user_secrets_user ON user_secrets(user_id);", [])?;

    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_conversations_session ON conversations(session_id);",
        [],
    )?;

    polar_billing::init_sqlite_tables(&conn)?;

    Ok(())
}

fn sanitize_folder_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

async fn ensure_user_exists(
    state: &AppState,
    user_id: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await?;
        let rows = client.query("SELECT 1 FROM users WHERE id = $1", &[&user_id]).await?;
        if rows.is_empty() {
            let now = chrono::Utc::now();
            let username = format!("guest_{}", user_id);
            let email = format!("{}@guest.hive.local", user_id);
            let pwd = "guest_password_hash";
            let full_name = format!("Explorer ({})", user_id.strip_prefix("device-token-").unwrap_or(user_id).chars().take(8).collect::<String>());

            client.execute(
                "INSERT INTO users (id, username, email, password_hash, full_name, created_at) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (id) DO NOTHING",
                &[&user_id, &username, &email, &pwd, &full_name, &now],
            ).await?;

            client.execute(
                "INSERT INTO billing_balances (user_id, balance, currency, updated_at) VALUES ($1, $2, $3, $4) ON CONFLICT (user_id) DO NOTHING",
                &[&user_id, &100.0f64, &"HIVE", &now],
            ).await?;

            let tx_id = Uuid::new_v4().to_string();
            client.execute(
                "INSERT INTO billing_transactions (id, user_id, amount, transaction_type, description, created_at) VALUES ($1, $2, $3, $4, $5, $6)",
                &[&tx_id, &user_id, &100.0f64, &"TOPUP", &"Welcome guest bonus", &now],
            ).await?;
        }
        Ok(())
    } else if let Some(sqlite_pool) = &state.db {
        let conn = sqlite_pool.get()?;
        let mut stmt = conn.prepare("SELECT 1 FROM users WHERE id = ?")?;
        let exists = stmt.exists([user_id])?;
        if !exists {
            let now = chrono::Utc::now().timestamp();
            conn.execute(
                "INSERT INTO users (id, username, email, password_hash, full_name, created_at) VALUES (?, ?, ?, ?, ?, ?)",
                (
                    user_id,
                    format!("guest_{}", user_id),
                    format!("{}@guest.hive.local", user_id),
                    "guest_password_hash",
                    format!("Explorer ({})", user_id.strip_prefix("device-token-").unwrap_or(user_id).chars().take(8).collect::<String>()),
                    now,
                ),
            )?;
            
            conn.execute(
                "INSERT INTO billing_balances (user_id, balance, currency, updated_at) VALUES (?, ?, ?, ?)",
                (user_id, 100.0, "HIVE", now),
            )?;

            let tx_id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO billing_transactions (id, user_id, amount, transaction_type, description, created_at) VALUES (?, ?, ?, ?, ?, ?)",
                (tx_id, user_id, 100.0, "TOPUP", "Welcome guest bonus", now),
            )?;
        }
        Ok(())
    } else {
        Err("No database pool configured".into())
    }
}

async fn deduct_user_balance(
    _state: &AppState,
    user_id: &str,
    amount: f64,
    description: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing::info!(
        "💳 [Alpha/Beta Release] Billing deduction of ${:.2} ({}) bypassed for user_id='{}' (Alpha/Beta free mode active)",
        amount, description, user_id
    );
    Ok(())
}

async fn save_conversation_msg(
    state: &AppState,
    msg_id: &str,
    token: &str,
    session_id: &str,
    role: &str,
    content: &str,
    mode: &str,
    metadata: Option<serde_json::Value>,
) {
    if let Some(pg) = &state.pg_pool {
        if let Ok(client) = pg.get().await {
            let now = chrono::Utc::now();
            let device_id_opt = Some(token);
            if let Err(e) = client.execute(
                "INSERT INTO conversations (id, device_id, session_id, role, content, mode, metadata, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                &[&msg_id, &device_id_opt, &session_id, &role, &content, &mode, &metadata, &now],
            ).await {
                tracing::error!("Failed to save conversation message to Supabase: {}", e);
            }
        }
    } else if let Some(sqlite_pool) = &state.db {
        if let Ok(conn) = sqlite_pool.get() {
            let now = chrono::Utc::now().timestamp();
            let meta_str = metadata.map(|m| m.to_string());
            let _ = conn.execute(
                "INSERT INTO conversations (id, device_id, session_id, role, content, mode, metadata, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                (msg_id, token, session_id, role, content, mode, meta_str, now),
            );
        }
    }
}

async fn get_user_full_name(state: &AppState, token: &str) -> String {
    if let Some(pg) = &state.pg_pool {
        if let Ok(client) = pg.get().await {
            if let Ok(Some(row)) = client.query_opt("SELECT full_name FROM users WHERE id = $1", &[&token]).await {
                let name: Option<String> = row.get(0);
                if let Some(n) = name {
                    return n;
                }
            }
        }
    } else if let Some(sqlite_pool) = &state.db {
        if let Ok(conn) = sqlite_pool.get() {
            let name: Option<String> = conn.query_row(
                "SELECT full_name FROM users WHERE id = ?",
                [token],
                |row| row.get(0)
            ).ok().flatten();
            if let Some(n) = name {
                return n;
            }
        }
    }
    "Nefertiti Explorer".to_string()
}

async fn get_user_email(state: &AppState, token: &str) -> Option<String> {
    if let Some(pg) = &state.pg_pool {
        if let Ok(client) = pg.get().await {
            if let Ok(Some(row)) = client.query_opt("SELECT email FROM users WHERE id = $1", &[&token]).await {
                let email: Option<String> = row.get(0);
                if let Some(e) = email {
                    if !e.is_empty() { return Some(e); }
                }
            }
        }
    } else if let Some(sqlite_pool) = &state.db {
        if let Ok(conn) = sqlite_pool.get() {
            let email: Option<String> = conn.query_row(
                "SELECT email FROM users WHERE id = ?",
                [token],
                |row| row.get(0)
            ).ok().flatten();
            if let Some(e) = email {
                if !e.is_empty() { return Some(e); }
            }
        }
    }
    None
}

async fn load_chat_history(state: &AppState, _token: &str, session_id: &str, msg_id: &str) -> Vec<serde_json::Value> {
    let mut history_messages = Vec::new();
    if let Some(pg) = &state.pg_pool {
        if let Ok(client) = pg.get().await {
            if let Ok(rows) = client.query(
                "SELECT role, content FROM conversations WHERE session_id = $1 AND id != $2 ORDER BY created_at DESC LIMIT 30",
                &[&session_id, &msg_id],
            ).await {
                for r in rows {
                    let role: String = r.get(0);
                    let content: String = r.get(1);
                    history_messages.push(json!({ "role": role, "content": content }));
                }
            }
        }
    } else if let Some(sqlite_pool) = &state.db {
        if let Ok(conn) = sqlite_pool.get() {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT role, content FROM conversations WHERE session_id = ? AND id != ? ORDER BY created_at DESC LIMIT 30"
            ) {
                let _ = stmt.query_map(rusqlite::params![session_id, msg_id], |row| {
                    let role: String = row.get(0)?;
                    let text: String = row.get(1)?;
                    Ok((role, text))
                }).map(|rows| {
                    for r in rows.flatten() {
                        history_messages.push(json!({ "role": r.0, "content": r.1 }));
                    }
                });
            }
        }
    }
    history_messages.reverse();
    history_messages
}

// ── Post-Quantum ML-KEM-768 (FIPS 203) Per-Session Key Exchange ──────────────
const MLKEM_KEY_FILE_PATH: &str = "mlkem_server_key.enc";
const MLKEM_SESSION_TTL_SECS: u64 = 3600;
const MLKEM_MAX_SESSIONS: usize = 10_000;

#[derive(Clone)]
struct MlkemSessionEntry {
    shared_secret: [u8; 32],
    last_used_at: std::time::Instant,
}

#[derive(Serialize)]
struct MlkemPublicKeyResponse {
    status: String,
    algorithm: String,
    encapsulation_key_hex: String,
    encapsulation_key_bytes_len: usize,
}

#[derive(Deserialize)]
struct MlkemExchangeRequest {
    ciphertext_hex: String,
}

#[derive(Serialize)]
struct MlkemExchangeResponse {
    status: String,
    session_id: String,
    algorithm: String,
    expires_in_secs: u64,
    message: String,
}

fn derive_mlkem_passphrase_key(passphrase: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(passphrase.as_bytes());
    hasher.finalize().into()
}

fn decrypt_aes_gcm(shared_secret: &[u8; 32], ciphertext_hex: &str, iv_hex: &str) -> Result<String, String> {
    let key = Key::<Aes256Gcm>::from_slice(shared_secret);
    let cipher = Aes256Gcm::new(key);
    let iv_bytes = hex::decode(iv_hex).map_err(|_| "Invalid IV hex".to_string())?;
    if iv_bytes.len() != 12 {
        return Err("Invalid IV length (expected 12 bytes)".to_string());
    }
    let ct_bytes = hex::decode(ciphertext_hex).map_err(|_| "Invalid ciphertext hex".to_string())?;
    let nonce = Nonce::from_slice(&iv_bytes);

    let decrypted_bytes = cipher.decrypt(nonce, ct_bytes.as_ref())
        .map_err(|e| format!("AES-256-GCM decryption failed: {}", e))?;

    String::from_utf8(decrypted_bytes).map_err(|_| "Invalid UTF-8 payload".to_string())
}

fn encrypt_aes_gcm(shared_secret: &[u8; 32], plaintext: &str) -> Result<(String, String), String> {
    let key = Key::<Aes256Gcm>::from_slice(shared_secret);
    let cipher = Aes256Gcm::new(key);
    let iv_bytes = rand::random::<[u8; 12]>();
    let nonce = Nonce::from_slice(&iv_bytes);

    let ciphertext_bytes = cipher.encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| format!("AES-256-GCM encryption failed: {}", e))?;

    Ok((hex::encode(ciphertext_bytes), hex::encode(iv_bytes)))
}

fn get_configured_mlkem_passphrase() -> Option<String> {
    let raw = std::env::var("MLKEM_MASTER_PASSPHRASE").ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "your-mlkem-master-passphrase-here"
        || trimmed == "NEFERTITI_PRODUCTION_MLKEM_SERVER_MASTER_KEY_V1"
        || trimmed.len() < 16
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn load_or_create_encrypted_mlkem_seed() -> [u8; 64] {
    let passphrase = match get_configured_mlkem_passphrase() {
        Some(p) => p,
        None => {
            tracing::warn!(
                "[ML-KEM KEYSTORE] MLKEM_MASTER_PASSPHRASE env var not set (or too short/placeholder); using ephemeral in-memory ML-KEM-768 keypair for this run"
            );
            let mut ephemeral_seed = [0u8; 64];
            rand::thread_rng().fill_bytes(&mut ephemeral_seed);
            return ephemeral_seed;
        }
    };

    let aes_key = derive_mlkem_passphrase_key(&passphrase);
    let path = StdPath::new(MLKEM_KEY_FILE_PATH);

    if path.exists() {
        if let Ok(file_data) = fs::read(path) {
            if file_data.len() >= 12 {
                let (iv_bytes, ct_bytes) = file_data.split_at(12);
                let iv_hex = hex::encode(iv_bytes);
                let ct_hex = hex::encode(ct_bytes);

                if let Ok(decrypted_text) = decrypt_aes_gcm(&aes_key, &ct_hex, &iv_hex) {
                    if let Ok(seed_bytes) = hex::decode(decrypted_text) {
                        if seed_bytes.len() == 64 {
                            tracing::info!("[ML-KEM KEYSTORE] Decrypted persistent server key from disk using env passphrase");
                            let mut seed = [0u8; 64];
                            seed.copy_from_slice(&seed_bytes);
                            return seed;
                        }
                    }
                }
            }
        }
        tracing::warn!("[ML-KEM KEYSTORE] Existing key file could not be decrypted with current MLKEM_MASTER_PASSPHRASE; regenerating key store...");
    }

    let mut seed = [0u8; 64];
    rand::thread_rng().fill_bytes(&mut seed);
    let seed_hex = hex::encode(seed);

    if let Ok((ct_hex, iv_hex)) = encrypt_aes_gcm(&aes_key, &seed_hex) {
        let mut file_payload = Vec::new();
        file_payload.extend_from_slice(&hex::decode(iv_hex).unwrap());
        file_payload.extend_from_slice(&hex::decode(ct_hex).unwrap());

        if fs::write(path, file_payload).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
            }
            tracing::info!("[ML-KEM KEYSTORE] Generated new 64-byte random seed and saved encrypted keystore to '{}'", MLKEM_KEY_FILE_PATH);
        }
    }

    seed
}

async fn store_mlkem_session(state: &AppState, shared_secret: [u8; 32]) -> String {
    let now = std::time::Instant::now();
    let ttl = std::time::Duration::from_secs(MLKEM_SESSION_TTL_SECS);
    let session_id = Uuid::new_v4().to_string();

    let mut map = state.mlkem_sessions.write().await;
    map.retain(|_, entry| now.duration_since(entry.last_used_at) < ttl);
    if map.len() >= MLKEM_MAX_SESSIONS {
        if let Some(oldest_key) = map
            .iter()
            .min_by_key(|(_, e)| e.last_used_at)
            .map(|(k, _)| k.clone())
        {
            map.remove(&oldest_key);
        }
    }
    map.insert(
        session_id.clone(),
        MlkemSessionEntry {
            shared_secret,
            last_used_at: now,
        },
    );
    session_id
}

async fn get_mlkem_session_key(state: &AppState, session_id: &str) -> Option<[u8; 32]> {
    let now = std::time::Instant::now();
    let ttl = std::time::Duration::from_secs(MLKEM_SESSION_TTL_SECS);
    let mut map = state.mlkem_sessions.write().await;
    if let Some(entry) = map.get_mut(session_id) {
        if now.duration_since(entry.last_used_at) < ttl {
            entry.last_used_at = now;
            return Some(entry.shared_secret);
        }
        map.remove(session_id);
    }
    None
}

async fn decrypt_mlkem_required<T: serde::de::DeserializeOwned>(
    state: &AppState,
    raw_val: &serde_json::Value,
    fallback_session_id: Option<&str>,
) -> Result<(T, [u8; 32]), (StatusCode, String)> {
    let ct_hex = raw_val
        .get("ciphertext_hex")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                "ML-KEM encryption required: missing ciphertext_hex".to_string(),
            )
        })?;
    let iv_hex = raw_val
        .get("iv_hex")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                "ML-KEM encryption required: missing iv_hex".to_string(),
            )
        })?;
    let session_id = raw_val
        .get("session_id")
        .or_else(|| raw_val.get("mlkem_session_id"))
        .and_then(|v| v.as_str())
        .or(fallback_session_id)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                "ML-KEM session expired or missing session_id; re-handshake required".to_string(),
            )
        })?;

    let ss = get_mlkem_session_key(state, session_id).await.ok_or_else(|| {
        (
            StatusCode::UNAUTHORIZED,
            "ML-KEM session expired or unknown; re-handshake required".to_string(),
        )
    })?;

    let plaintext = decrypt_aes_gcm(&ss, ct_hex, iv_hex)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let parsed: T = serde_json::from_str(&plaintext)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Failed to parse decrypted payload: {}", e)))?;
    Ok((parsed, ss))
}

fn format_mlkem_response_with_key(
    response_val: serde_json::Value,
    session_key: &[u8; 32],
) -> serde_json::Value {
    match encrypt_aes_gcm(session_key, &response_val.to_string()) {
        Ok((ct_hex, iv_hex)) => json!({
            "encrypted": true,
            "response_ciphertext_hex": ct_hex,
            "response_iv_hex": iv_hex
        }),
        Err(_) => json!({
            "error": "Failed to encrypt ML-KEM response"
        }),
    }
}

// GET /api/mlkem/public-key
async fn get_mlkem_public_key(
    State(state): State<AppState>,
) -> Json<MlkemPublicKeyResponse> {
    let key_bytes = state.mlkem_encaps_key.to_bytes();
    Json(MlkemPublicKeyResponse {
        status: "ok".to_string(),
        algorithm: "ML-KEM-768 (FIPS 203)".to_string(),
        encapsulation_key_hex: hex::encode(key_bytes.as_slice()),
        encapsulation_key_bytes_len: key_bytes.as_slice().len(),
    })
}

// POST /api/mlkem/exchange
// Receives a client-encapsulated ML-KEM-768 ciphertext, decapsulates server-side,
// stores the derived 256-bit secret under a unique per-session ID, and NEVER returns the secret.
async fn handle_mlkem_exchange(
    State(state): State<AppState>,
    Json(payload): Json<MlkemExchangeRequest>,
) -> Result<Json<MlkemExchangeResponse>, (StatusCode, String)> {
    let ciphertext_bytes = hex::decode(&payload.ciphertext_hex)
        .map_err(|_| (StatusCode::BAD_REQUEST, "Invalid hex ciphertext".to_string()))?;

    let ciphertext = ciphertext_bytes.as_slice().try_into()
        .map_err(|_| (StatusCode::BAD_REQUEST, "Invalid ciphertext length for ML-KEM-768".to_string()))?;

    let shared_secret = state.mlkem_decaps_key.decapsulate(ciphertext);
    let ss_bytes: [u8; 32] = shared_secret.as_slice().try_into().unwrap();
    let session_id = store_mlkem_session(&state, ss_bytes).await;

    Ok(Json(MlkemExchangeResponse {
        status: "ok".to_string(),
        session_id,
        algorithm: "ML-KEM-768 (FIPS 203)".to_string(),
        expires_in_secs: MLKEM_SESSION_TTL_SECS,
        message: "ML-KEM-768 per-session shared secret established".to_string(),
    }))
}

// ── Post-Quantum Paid Plan Bridge Handlers (/api/pq/*) ───────────────────────

fn extract_mlkem_header_session<'a>(headers: &'a HeaderMap) -> Option<&'a str> {
    headers
        .get("x-mlkem-session-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
}

async fn verify_pq_paid_auth(
    headers: &HeaderMap,
    state: &AppState,
) -> Result<pq_paid_bridge::VerifiedProductKey, (StatusCode, Json<Value>)> {
    let header_key = headers
        .get("x-nefertiti-product-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let bearer_key = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer ").or_else(|| s.strip_prefix("bearer ")))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let candidate = header_key.or(bearer_key).ok_or_else(|| {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Nefertiti Product Key or Bearer token" })),
        )
    })?;

    // 1. Check DB-backed personal Product Key (NFRT-KEY-...) tied to live user_entitlements
    if candidate.to_ascii_uppercase().starts_with("NFRT-KEY-") {
        let key_hash = polar_billing::hash_product_key(&candidate);
        if let Ok(Some(ent)) = polar_billing::get_entitlement_by_key_hash(
            state.pg_pool.as_ref(),
            state.db.as_ref(),
            &key_hash,
        )
        .await
        {
            let now_ts = chrono::Utc::now().timestamp();
            if ent.has_hosted_access(now_ts) {
                let effective = ent.effective_state(now_ts);
                let expires_at = match effective {
                    "trial_nocard" | "trial_card" => ent.trial_ends_at,
                    "active_paid" => ent.current_period_end,
                    _ => None,
                };
                return Ok(pq_paid_bridge::VerifiedProductKey {
                    tier: effective.to_ascii_uppercase(),
                    expires_at,
                    account_hash: pq_paid_bridge::hash_account_bucket(&ent.user_id),
                });
            }
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "error": format!(
                        "Your Nefertiti Cloud plan is '{}' and no longer active. Sign in at {}/billing to continue.",
                        ent.effective_state(now_ts),
                        state.hive_base_url.trim_end_matches('/')
                    )
                })),
            ));
        }
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Invalid or revoked Nefertiti Product Key" })),
        ));
    }

    // 2. Static allowlist / legacy signed keys
    if let Ok(verified) = pq_paid_bridge::verify_product_key(
        &candidate,
        &state.product_key_secret,
        &state.static_product_keys,
    ) {
        return Ok(verified);
    }

    // 3. Authenticated website JWT
    if let Ok(sub) = verify_ws_jwt(&candidate, &state.jwt_secret) {
        return Ok(pq_paid_bridge::VerifiedProductKey {
            tier: "JWT".to_string(),
            expires_at: None,
            account_hash: pq_paid_bridge::hash_account_bucket(&sub),
        });
    }

    Err((
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "Invalid or expired Nefertiti Product Key" })),
    ))
}

// POST /api/pq/trial/issue — Disabled for anonymous desktop clients.
// Free trials require an authenticated website account so usage is bound to a verified user/email.
async fn pq_issue_trial_key_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(raw_val): Json<Value>,
) -> impl IntoResponse {
    let fallback_sid = extract_mlkem_header_session(&headers);
    let (_req_payload, ss): (Value, [u8; 32]) =
        match decrypt_mlkem_required(&state, &raw_val, fallback_sid).await {
            Ok(v) => v,
            Err((code, msg)) => return (code, Json(json!({ "error": msg }))),
        };

    let billing_url = format!("{}/billing", state.hive_base_url.trim_end_matches('/'));
    let resp = json!({
        "error": "Anonymous trial key issuance is disabled. Please sign in on the Nefertiti website to activate your 7-day free trial and copy your personal Product Key.",
        "billing_url": billing_url,
        "code": "AUTH_REQUIRED_FOR_TRIAL"
    });
    (StatusCode::FORBIDDEN, Json(format_mlkem_response_with_key(resp, &ss)))
}

// POST /api/pq/chat — Ephemeral No-Logs LLM API Pass-Through (ML-KEM-768 encrypted, RAM-only guardrails, zero DB/logs)
async fn pq_ephemeral_chat_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(raw_val): Json<Value>,
) -> impl IntoResponse {
    let verified = match verify_pq_paid_auth(&headers, &state).await {
        Ok(v) => v,
        Err(err_resp) => return err_resp,
    };

    let fallback_sid = extract_mlkem_header_session(&headers);
    let (payload, ss): (Value, [u8; 32]) =
        match decrypt_mlkem_required(&state, &raw_val, fallback_sid).await {
            Ok(v) => v,
            Err((code, msg)) => return (code, Json(json!({ "error": msg }))),
        };

    // Privacy Policy Sec. 3.B: Account-level volatile RAM check for rapid repeated guardrail refusals
    let now_ts = chrono::Utc::now().timestamp();
    if let Some(remaining_secs) = state
        .pq_fifo_queue
        .check_guardrail_suspended(&verified.account_hash, now_ts)
        .await
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(format_mlkem_response_with_key(
                json!({
                    "error": "Account temporarily suspended due to repeated automated safety guardrail triggers.",
                    "retry_after_seconds": remaining_secs,
                    "ephemeral_purged": true
                }),
                &ss,
            )),
        );
    }

    let messages = payload
        .get("messages")
        .and_then(|m| m.as_array())
        .cloned()
        .unwrap_or_default();
    if messages.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(format_mlkem_response_with_key(
                json!({ "error": "messages array is required" }),
                &ss,
            )),
        );
    }

    // Extract latest user prompt purely in RAM for stateless in-memory guardrail evaluation
    let mut last_user_prompt = messages
        .iter()
        .rev()
        .find(|m| m.get("role").and_then(|r| r.as_str()) == Some("user"))
        .and_then(|m| m.get("content").and_then(|c| c.as_str()))
        .unwrap_or("")
        .to_string();

    let requested_model = payload
        .get("model")
        .and_then(|m| m.as_str())
        .filter(|m| !m.trim().is_empty() && *m != "nefertiti-no-logs");
    let llm_cfg = resolve_llm_config(&state, requested_model);

    let mut upstream_body = if llm_cfg.is_openrouter {
        json!({
            "model": llm_cfg.model,
            "messages": messages,
            "temperature": payload.get("temperature").and_then(|t| t.as_f64()).unwrap_or(0.3),
            "stream": false,
            "provider": { "zdr": true }
        })
    } else {
        json!({
            "model": llm_cfg.model,
            "messages": messages,
            "stream": false
        })
    };

    let mut req = state
        .http_client
        .post(&llm_cfg.url)
        .json(&upstream_body)
        .timeout(std::time::Duration::from_secs(90));
    if let Some(ref auth) = llm_cfg.auth {
        req = req.header("Authorization", auth);
    }

    // Clear plaintext prompt container before awaiting
    upstream_body = Value::Null;
    let _ = upstream_body;

    let upstream_resp = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            last_user_prompt.clear();
            return (
                StatusCode::BAD_GATEWAY,
                Json(format_mlkem_response_with_key(
                    json!({ "error": format!("Upstream No-Logs LLM unreachable: {}", e) }),
                    &ss,
                )),
            );
        }
    };

    if !upstream_resp.status().is_success() {
        last_user_prompt.clear();
        let code = upstream_resp.status().as_u16();
        return (
            StatusCode::BAD_GATEWAY,
            Json(format_mlkem_response_with_key(
                json!({ "error": format!("Upstream No-Logs LLM returned HTTP {}", code) }),
                &ss,
            )),
        );
    }

    let body: Value = match upstream_resp.json().await {
        Ok(v) => v,
        Err(e) => {
            last_user_prompt.clear();
            return (
                StatusCode::BAD_GATEWAY,
                Json(format_mlkem_response_with_key(
                    json!({ "error": format!("Invalid upstream LLM response: {}", e) }),
                    &ss,
                )),
            );
        }
    };

    let mut reply_text = body
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c0| c0.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|s| s.as_str())
        .or_else(|| {
            body.get("message")
                .and_then(|m| m.get("content"))
                .and_then(|s| s.as_str())
        })
        .unwrap_or("")
        .to_string();

    // Privacy Policy Sec. 3.B: Stateless in-memory NeMo Guardrails check (zero prompt/response logging)
    let fail_closed = std::env::var("PQ_GUARDRAILS_FAIL_CLOSED")
        .map(|v| v.eq_ignore_ascii_case("true") || v == "1")
        .unwrap_or(false);

    let guardrails_status = match evaluate_guardrails(&state, &last_user_prompt, &reply_text, None, "T1").await {
        Ok(eval_res) => {
            let st = eval_res.status.clone();
            if eval_res.status.eq_ignore_ascii_case("REFUSAL") {
                let refusal_now = chrono::Utc::now().timestamp();
                let (_cnt, _suspended_rem) = state
                    .pq_fifo_queue
                    .record_guardrail_refusal(&verified.account_hash, refusal_now)
                    .await;
                reply_text = if !eval_res.filtered_content.trim().is_empty() {
                    eval_res.filtered_content
                } else {
                    "I cannot fulfill this request as it violates safety and security usage policies.".to_string()
                };
            } else if !eval_res.status.eq_ignore_ascii_case("PASSED")
                && !eval_res.filtered_content.trim().is_empty()
            {
                reply_text = eval_res.filtered_content;
            }
            st
        }
        Err(_) => {
            if fail_closed {
                last_user_prompt.clear();
                reply_text.clear();
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(format_mlkem_response_with_key(
                        json!({
                            "error": "Automated safety guardrails are temporarily unavailable.",
                            "ephemeral_purged": true
                        }),
                        &ss,
                    )),
                );
            }
            "UNAVAILABLE".to_string()
        }
    };

    // Flush user prompt from RAM immediately
    last_user_prompt.clear();

    let resp_json = json!({
        "model": llm_cfg.model,
        "choices": [{
            "index": 0,
            "message": {
                "role": "assistant",
                "content": reply_text
            }
        }],
        "response": reply_text,
        "guardrails_status": guardrails_status,
        "ephemeral_purged": true
    });

    (StatusCode::OK, Json(format_mlkem_response_with_key(resp_json, &ss)))
}

// POST /api/pq/mcp — Hosted Hive Mind MCP Server (ML-KEM-768 encrypted JSON-RPC 2.0)
async fn pq_hosted_mcp_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(raw_val): Json<Value>,
) -> impl IntoResponse {
    if let Err(err_resp) = verify_pq_paid_auth(&headers, &state).await {
        return err_resp;
    }

    let fallback_sid = extract_mlkem_header_session(&headers);
    let (rpc, ss): (Value, [u8; 32]) =
        match decrypt_mlkem_required(&state, &raw_val, fallback_sid).await {
            Ok(v) => v,
            Err((code, msg)) => return (code, Json(json!({ "error": msg }))),
        };

    let rpc_id = rpc.get("id").cloned().unwrap_or_else(|| json!(null));
    let method = rpc.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = rpc.get("params").cloned().unwrap_or_else(|| json!({}));

    let result = match method {
        "initialize" => json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": {
                "name": "Nefertiti Hosted Hive Mind MCP",
                "version": "1.0.0"
            }
        }),
        "tools/list" => pq_paid_bridge::build_hosted_mcp_tools_list(),
        "tools/call" => {
            let tool_name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match tool_name {
                "list_agents" => json!({
                    "agents": [
                        "hermes-agent",
                        "research-agent",
                        "coder-crew",
                        "infrastructure-agent",
                        "security-agent",
                        "hive-integrity-monitor"
                    ]
                }),
                "list_skills" | "list_toolsets" => {
                    let caps = state.pq_fifo_queue.list_retained_capabilities().await;
                    json!({ "capabilities": caps })
                }
                "queue_status" => {
                    let depth = state.pq_fifo_queue.queue_depth().await;
                    json!({
                        "queue_depth": depth,
                        "ephemeral_purge_enforced": true,
                        "status": "ready"
                    })
                }
                "enqueue_backlog_card" => {
                    match serde_json::from_value::<pq_paid_bridge::FifoEnqueueInput>(args) {
                        Ok(input) => match state.pq_fifo_queue.enqueue(input, ss).await {
                            Ok((job_id, pos)) => json!({
                                "status": "queued",
                                "job_id": job_id,
                                "queue_position": pos,
                                "ephemeral_purge_enforced": true
                            }),
                            Err(e) => json!({ "error": e }),
                        },
                        Err(e) => json!({ "error": format!("Invalid backlog card payload: {}", e) }),
                    }
                }
                other => json!({ "error": format!("Unknown MCP tool '{}'", other) }),
            }
        }
        other => {
            let err_rpc = json!({
                "jsonrpc": "2.0",
                "id": rpc_id,
                "error": { "code": -32601, "message": format!("Method '{}' not found", other) }
            });
            return (StatusCode::OK, Json(format_mlkem_response_with_key(err_rpc, &ss)));
        }
    };

    let rpc_resp = json!({
        "jsonrpc": "2.0",
        "id": rpc_id,
        "result": result
    });
    (StatusCode::OK, Json(format_mlkem_response_with_key(rpc_resp, &ss)))
}

// POST /api/pq/fifo/enqueue — Direct Ephemeral FIFO Queue Enqueue (ML-KEM-768 encrypted)
async fn pq_fifo_enqueue_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(raw_val): Json<Value>,
) -> impl IntoResponse {
    if let Err(err_resp) = verify_pq_paid_auth(&headers, &state).await {
        return err_resp;
    }

    let fallback_sid = extract_mlkem_header_session(&headers);
    let (input, ss): (pq_paid_bridge::FifoEnqueueInput, [u8; 32]) =
        match decrypt_mlkem_required(&state, &raw_val, fallback_sid).await {
            Ok(v) => v,
            Err((code, msg)) => return (code, Json(json!({ "error": msg }))),
        };

    let card_id = input.card_id.clone();
    match state.pq_fifo_queue.enqueue(input, ss).await {
        Ok((job_id, pos)) => (
            StatusCode::OK,
            Json(format_mlkem_response_with_key(
                json!({
                    "status": "queued",
                    "job_id": job_id,
                    "card_id": card_id,
                    "queue_position": pos,
                    "ephemeral_purge_enforced": true
                }),
                &ss,
            )),
        ),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(format_mlkem_response_with_key(json!({ "error": e }), &ss)),
        ),
    }
}

// POST /api/pq/fifo/status — Poll Ephemeral FIFO Job Status/Result (purged from server RAM once delivered)
async fn pq_fifo_status_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(raw_val): Json<Value>,
) -> impl IntoResponse {
    if let Err(err_resp) = verify_pq_paid_auth(&headers, &state).await {
        return err_resp;
    }

    let fallback_sid = extract_mlkem_header_session(&headers);
    let (payload, ss): (Value, [u8; 32]) =
        match decrypt_mlkem_required(&state, &raw_val, fallback_sid).await {
            Ok(v) => v,
            Err((code, msg)) => return (code, Json(json!({ "error": msg }))),
        };

    let Some(job_id) = payload.get("job_id").and_then(|v| v.as_str()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(format_mlkem_response_with_key(
                json!({ "error": "Missing job_id" }),
                &ss,
            )),
        );
    };

    match state.pq_fifo_queue.poll_and_purge_if_done(job_id).await {
        Some(entry) => {
            if let Some(pre_encrypted) = entry.encrypted_result {
                (StatusCode::OK, Json(pre_encrypted))
            } else {
                (
                    StatusCode::OK,
                    Json(format_mlkem_response_with_key(
                        json!({
                            "job_id": entry.job_id,
                            "card_id": entry.card_id,
                            "status": entry.status,
                            "user_data_purged": entry.user_data_purged
                        }),
                        &ss,
                    )),
                )
            }
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(format_mlkem_response_with_key(
                json!({ "error": "FIFO job not found or already purged after delivery" }),
                &ss,
            )),
        ),
    }
}

// POST /api/pq/email/final-result — Ephemeral encrypted final-job email dispatch (zero logs/DB retention)
async fn pq_email_final_result_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(raw_val): Json<Value>,
) -> impl IntoResponse {
    if let Err(err_resp) = verify_pq_paid_auth(&headers, &state).await {
        return err_resp;
    }

    let fallback_sid = extract_mlkem_header_session(&headers);
    let (payload, ss): (Value, [u8; 32]) =
        match decrypt_mlkem_required(&state, &raw_val, fallback_sid).await {
            Ok(v) => v,
            Err((code, msg)) => return (code, Json(json!({ "error": msg }))),
        };

    let recipient = payload
        .get("recipient_email")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let task_title = payload
        .get("task_title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Completed Nefertiti Job");
    let final_result = payload
        .get("final_result")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let completed_steps: Vec<String> = payload
        .get("completed_steps")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .take(24)
                .collect()
        })
        .unwrap_or_default();

    if recipient.is_empty() || !recipient.contains('@') || !recipient.contains('.') {
        return (
            StatusCode::BAD_REQUEST,
            Json(format_mlkem_response_with_key(
                json!({ "error": "Invalid recipient email address" }),
                &ss,
            )),
        );
    }
    if final_result.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(format_mlkem_response_with_key(
                json!({ "error": "Missing final_result content" }),
                &ss,
            )),
        );
    }

    let summary_preview: String = final_result.chars().take(600).collect();
    match send_task_deliverables_email(
        recipient,
        "Nefertiti User",
        task_title,
        &[],
        &completed_steps,
        &[],
        &summary_preview,
        Some(final_result),
        None,
        None,
        &state.aws_region,
        &state.aws_ses_from_email,
        &state.http_client,
    )
    .await
    {
        Ok(outcome) => (
            StatusCode::OK,
            Json(format_mlkem_response_with_key(
                json!({
                    "sent": outcome.sent,
                    "ephemeral_purged": true
                }),
                &ss,
            )),
        ),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(format_mlkem_response_with_key(
                json!({ "sent": false, "error": err }),
                &ss,
            )),
        ),
    }
}

// GET /ws/mlkem
async fn ws_mlkem_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.on_upgrade(|socket| handle_ws_mlkem_socket(socket, state))
}

async fn handle_ws_mlkem_socket(mut socket: WebSocket, state: AppState) {
    let mut socket_session_id: Option<String> = None;

    while let Some(Ok(msg)) = socket.recv().await {
        if let Message::Text(text) = msg {
            let parsed: Result<serde_json::Value, _> = serde_json::from_str(&text);
            if let Ok(json) = parsed {
                let event = json["event"].as_str().unwrap_or("");
                match event {
                    "get_public_key" => {
                        let key_bytes = state.mlkem_encaps_key.to_bytes();
                        let res = json!({
                            "event": "public_key",
                            "algorithm": "ML-KEM-768 (FIPS 203)",
                            "encapsulation_key_hex": hex::encode(key_bytes.as_slice()),
                        });
                        let _ = socket.send(Message::Text(res.to_string().into())).await;
                    }
                    "exchange_ciphertext" => {
                        if let Some(ct_hex) = json["ciphertext_hex"].as_str() {
                            if let Ok(ct_bytes) = hex::decode(ct_hex) {
                                if let Ok(ciphertext) = ct_bytes.as_slice().try_into() {
                                    let ss = state.mlkem_decaps_key.decapsulate(ciphertext);
                                    let ss_bytes: [u8; 32] = ss.as_slice().try_into().unwrap();
                                    let sid = store_mlkem_session(&state, ss_bytes).await;
                                    socket_session_id = Some(sid.clone());

                                    let res = json!({
                                        "event": "shared_secret_established",
                                        "session_id": sid,
                                        "expires_in_secs": MLKEM_SESSION_TTL_SECS,
                                        "status": "success"
                                    });
                                    let _ = socket.send(Message::Text(res.to_string().into())).await;
                                    continue;
                                }
                            }
                        }
                        let res = json!({ "event": "error", "message": "Invalid ciphertext payload" });
                        let _ = socket.send(Message::Text(res.to_string().into())).await;
                    }
                    "vault_sync" => {
                        let payload_res = decrypt_mlkem_required::<serde_json::Value>(
                            &state,
                            &json,
                            socket_session_id.as_deref(),
                        )
                        .await;
                        match payload_res {
                            Ok((inner_val, session_key)) => {
                                let token_str = inner_val.get("token").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                let decoded_sub = if !token_str.is_empty() {
                                    let val = jsonwebtoken::Validation::default();
                                    jsonwebtoken::decode::<Claims>(&token_str, &jsonwebtoken::DecodingKey::from_secret(state.jwt_secret.as_bytes()), &val)
                                        .map(|td| td.claims.sub)
                                        .ok()
                                } else {
                                    None
                                };
                                let ws_user_id = match decoded_sub {
                                    Some(sub) if !sub.is_empty() => sub,
                                    _ => {
                                        let formatted = format_mlkem_response_with_key(
                                            json!({ "error": "Unauthorized: invalid or missing JWT token" }),
                                            &session_key,
                                        );
                                        let mut final_msg = formatted;
                                        if let Some(obj) = final_msg.as_object_mut() {
                                            obj.insert("event".to_string(), json!("vault_sync_response"));
                                        }
                                        let _ = socket.send(Message::Text(final_msg.to_string().into())).await;
                                        continue;
                                    }
                                };

                                let inner_event = inner_val
                                    .get("event")
                                    .or_else(|| inner_val.get("action"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("sync_vault")
                                    .to_string();
                                let res_val = match inner_event.as_str() {
                                    "list_conversations" => {
                                        tracing::info!("📥 [WS MLKEM] Request list_conversations for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_list_conversations(&state, &ws_user_id, &token_str).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "get_conversation" => {
                                        let session_id = inner_val["session_id"].as_str().unwrap_or("");
                                        tracing::info!("📥 [WS MLKEM] Request get_conversation for session_id='{}', ws_user_id='{}'", session_id, ws_user_id);
                                        let res_json = perform_get_conversation(&state, &ws_user_id, &token_str, session_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "delete_conversation" => {
                                        let session_id = inner_val["session_id"].as_str().unwrap_or("");
                                        let res_json = perform_delete_conversation(&state, &ws_user_id, session_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "get_session_project" => {
                                        let session_id = inner_val["session_id"].as_str().unwrap_or("");
                                        let res_json = perform_get_session_project(&state, &ws_user_id, session_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "set_session_project" => {
                                        let session_id = inner_val["session_id"].as_str().unwrap_or("");
                                        let project_id = inner_val["project_id"].as_str().map(|s| s.to_string());
                                        let project_name = inner_val["project_name"].as_str().map(|s| s.to_string());
                                        let res_json = perform_set_session_project(&state, &ws_user_id, session_id, project_id, project_name).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "success": true, "data": res_json })
                                    }
                                    "get_profile" => {
                                        tracing::info!("📥 [WS MLKEM] Request get_profile for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_get_profile(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "update_profile" => {
                                        let full_name = inner_val.get("full_name").and_then(|v| v.as_str()).map(|s| s.to_string());
                                        let avatar_url = inner_val.get("avatar_url").and_then(|v| v.as_str()).map(|s| s.to_string());
                                        let bio = inner_val.get("bio").and_then(|v| v.as_str()).map(|s| s.to_string());
                                        let req = UpdateProfileRequest { full_name, avatar_url, bio };
                                        tracing::info!("📥 [WS MLKEM] Request update_profile for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_update_profile(&state, &ws_user_id, req).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "delete_account" => {
                                        tracing::info!("🗑️ [WS MLKEM] Request delete_account for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_delete_account(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "get_billing_balance" | "get_balance" => {
                                        tracing::info!("📥 [WS MLKEM] Request get_billing_balance for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_get_balance(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "get_billing_history" | "get_history" => {
                                        tracing::info!("📥 [WS MLKEM] Request get_billing_history for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_get_billing_history(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "topup_billing" | "topup" => {
                                        let amount = inner_val.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.0);
                                        let payment_method = inner_val.get("payment_method").and_then(|v| v.as_str()).unwrap_or("Simulated Payment");
                                        tracing::info!("📥 [WS MLKEM] Request topup_billing (${}) for ws_user_id='{}'", amount, ws_user_id);
                                        let res_json = perform_topup(&state, &ws_user_id, amount, payment_method).await.unwrap_or_else(|(_, e)| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "get_entitlement_status" => {
                                        tracing::info!("📥 [WS MLKEM] Request get_entitlement_status for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_get_entitlement_status(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "activate_nocard_trial" => {
                                        tracing::info!("📥 [WS MLKEM] Request activate_nocard_trial for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_activate_nocard_trial(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "create_polar_checkout" => {
                                        let allow_trial = inner_val.get("allow_trial").and_then(|v| v.as_bool()).unwrap_or(true);
                                        let success_url = inner_val.get("success_url").and_then(|v| v.as_str()).map(|s| s.to_string());
                                        tracing::info!("📥 [WS MLKEM] Request create_polar_checkout (allow_trial={}) for ws_user_id='{}'", allow_trial, ws_user_id);
                                        let res_json = perform_create_polar_checkout(&state, &ws_user_id, allow_trial, success_url.as_deref()).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "upgrade_trial_early" => {
                                        tracing::info!("📥 [WS MLKEM] Request upgrade_trial_early for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_upgrade_trial_early(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "sync_polar_checkout" => {
                                        let checkout_id = inner_val.get("checkout_id").and_then(|v| v.as_str()).unwrap_or("");
                                        tracing::info!("📥 [WS MLKEM] Request sync_polar_checkout '{}' for ws_user_id='{}'", checkout_id, ws_user_id);
                                        let res_json = perform_sync_polar_checkout(&state, &ws_user_id, checkout_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "create_polar_portal" => {
                                        tracing::info!("📥 [WS MLKEM] Request create_polar_portal for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_create_polar_portal(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "rotate_product_key" => {
                                        tracing::info!("📥 [WS MLKEM] Request rotate_product_key for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_rotate_product_key(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "pull_vault" => {
                                        tracing::info!("📥 [WS MLKEM] Request pull_vault for ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_vaultwarden_pull(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        res_json
                                    }
                                    "admin_list_users" => {
                                        tracing::info!("📥 [WS MLKEM] Request admin_list_users by ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_admin_list_users(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "admin_delete_user" => {
                                        let target_user_id = inner_val.get("target_user_id").and_then(|v| v.as_str()).unwrap_or("");
                                        tracing::info!("🗑️ [WS MLKEM] Request admin_delete_user '{}' by ws_user_id='{}'", target_user_id, ws_user_id);
                                        let res_json = perform_admin_delete_user(&state, &ws_user_id, target_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "admin_update_role" => {
                                        let target_user_id = inner_val.get("target_user_id").and_then(|v| v.as_str()).unwrap_or("");
                                        let role = inner_val.get("role").and_then(|v| v.as_str()).unwrap_or("user");
                                        let is_admin = inner_val.get("is_admin").and_then(|v| v.as_bool()).unwrap_or(role == "admin");
                                        tracing::info!("📥 [WS MLKEM] Request admin_update_role for '{}' to role='{}' by ws_user_id='{}'", target_user_id, role, ws_user_id);
                                        let res_json = perform_admin_update_role(&state, &ws_user_id, target_user_id, role, is_admin).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "admin_reset_idle" => {
                                        let target_user_id = inner_val.get("target_user_id").and_then(|v| v.as_str()).unwrap_or("");
                                        tracing::info!("📥 [WS MLKEM] Request admin_reset_idle for '{}' by ws_user_id='{}'", target_user_id, ws_user_id);
                                        let res_json = perform_admin_reset_idle(&state, &ws_user_id, target_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "admin_trigger_inactivity_check" => {
                                        tracing::info!("📥 [WS MLKEM] Request admin_trigger_inactivity_check by ws_user_id='{}'", ws_user_id);
                                        let res_json = perform_admin_trigger_inactivity_check(&state, &ws_user_id).await.unwrap_or_else(|e| json!({ "error": e }));
                                        json!({ "data": res_json })
                                    }
                                    "laya_feedback" | "tier_feedback" => {
                                        tracing::info!("📥 [WS MLKEM] Encrypted Tier Feedback submitted by ws_user_id='{}'", ws_user_id);
                                        let url = format!("{}/feedback", state.laya_url);
                                        let resp = state.http_client.post(&url).json(&inner_val).send().await;
                                        match resp {
                                            Ok(r) if r.status().is_success() => {
                                                let body: serde_json::Value = r.json().await.unwrap_or(json!({ "status": "success" }));
                                                json!({ "data": body, "success": true })
                                            }
                                            Ok(r) => json!({ "success": false, "error": format!("Laya status: {}", r.status()) }),
                                            Err(e) => json!({ "success": false, "error": format!("Laya connection failed: {}", e) })
                                        }
                                    }
                                    _ => {
                                        if let Ok(payload) = serde_json::from_value::<SyncVaultRequest>(inner_val) {
                                            let sync_res = perform_vaultwarden_sync(&state, &ws_user_id, payload).await;
                                            match sync_res {
                                                Ok(res_json) => res_json,
                                                Err(err) => json!({ "success": false, "error": err }),
                                            }
                                        } else {
                                            json!({ "success": false, "error": "Invalid inner payload format" })
                                        }
                                    }
                                };

                                let formatted = format_mlkem_response_with_key(res_val, &session_key);
                                let mut final_msg = formatted;
                                if let Some(obj) = final_msg.as_object_mut() {
                                    obj.insert("event".to_string(), json!("vault_sync_response"));
                                }
                                let _ = socket.send(Message::Text(final_msg.to_string().into())).await;
                            }
                            Err((status, e)) => {
                                let code = if status == StatusCode::UNAUTHORIZED {
                                    "MLKEM_SESSION_EXPIRED"
                                } else {
                                    "MLKEM_DECRYPT_ERROR"
                                };
                                let res = json!({
                                    "event": "error",
                                    "code": code,
                                    "message": format!("WebSocket sync failed: {}", e)
                                });
                                let _ = socket.send(Message::Text(res.to_string().into())).await;
                            }
                        }
                    }
                    _ => {
                        let res = json!({
                            "event": "error",
                            "code": "MLKEM_REQUIRED",
                            "message": "Plaintext WebSocket operations are disabled. Use ML-KEM encrypted vault_sync."
                        });
                        let _ = socket.send(Message::Text(res.to_string().into())).await;
                    }
                }
            }
        }
    }
}

async fn mlkem_required_handler() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::FORBIDDEN,
        Json(json!({
            "error": "Plaintext REST access is disabled. This resource is strictly protected by ML-KEM-768 post-quantum encryption. Connect via /ws/mlkem with encapsulated ciphertext."
        }))
    )
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {

    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    const BACKEND_VERSION: &str = "v2.4.0-mlkem-pqc (Build: 2026-09-25T06:55Z)";

    println!("\n==================================================");
    println!("🔑 NEFERTITI HIVE RUST BACKEND VERSION: {}", BACKEND_VERSION);
    println!("==================================================");
    println!("👉 T1 / T1.5 / T2 / T2.5 → Ollama");
    println!("👉 T3 → Hermes AI");
    println!("👉 Persistence: SQLCipher Encrypted SQLite");
    println!("==================================================\n");
    tracing::info!("🚀 Nefertiti Rust Backend Server Version {} starting...", BACKEND_VERSION);

    let database_url = std::env::var("DATABASE_URL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| {
        let pg_host = std::env::var("POSTGRES_HOST").ok().unwrap_or_default();
        let pg_user = std::env::var("POSTGRES_USER").ok().unwrap_or_default();
        let pg_pass = std::env::var("POSTGRES_PASSWORD").ok().unwrap_or_default();
        let pg_port = std::env::var("POSTGRES_PORT").ok().unwrap_or_else(|| "5432".to_string());
        let pg_db = std::env::var("POSTGRES_DB").ok().unwrap_or_else(|| "postgres".to_string());

        if !pg_host.is_empty() && !pg_user.is_empty() {
            format!("postgresql://{}:{}@{}:{}/{}", pg_user, pg_pass, pg_host, pg_port, pg_db)
        } else {
            "coordinator.db".to_string()
        }
    });

    let (db, pg_pool) = if database_url.starts_with("postgresql://") || database_url.starts_with("postgres://") {
        tracing::info!("Connecting to Supabase PostgreSQL database...");
        let pool = create_pg_pool(&database_url).map_err(|e| e.to_string())?;
        init_pg_db(&pool).await.map_err(|e| e.to_string())?;
        (None, Some(pool))
    } else {
        let db_path = database_url.strip_prefix("sqlite:").unwrap_or(&database_url).to_string();
        if let Some(parent) = std::path::Path::new(&db_path).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let encryption_key = require_secret_env("SQLCIPHER_KEY")
            .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
        let manager = SqliteConnectionManager::file(&db_path)
            .with_init(move |conn| {
                match conn.query_row(&format!("PRAGMA key = '{}';", encryption_key), [], |_| Ok(())) {
                    Ok(_) | Err(rusqlite::Error::QueryReturnedNoRows) => {}
                    Err(e) => return Err(e),
                }
                match conn.query_row("PRAGMA cipher_page_size = 4096;", [], |_| Ok(())) {
                    Ok(_) | Err(rusqlite::Error::QueryReturnedNoRows) => {}
                    Err(e) => return Err(e),
                }
                Ok(())
            });

        let pool = r2d2::Pool::new(manager)?;
        init_db(&pool)?;
        tracing::info!("Encrypted SQLCipher database connection initialized: {}", db_path);
        (Some(pool), None)
    };

    let hermes_url = std::env::var("HERMES_GATEWAY_URL")
        .unwrap_or_else(|_| "http://localhost:8642/v1/chat/completions".to_string());
    let hermes_api_key = std::env::var("HERMES_API_KEY")
        .unwrap_or_else(|_| "your-secret-key".to_string());
    let tts_url = std::env::var("TTS_URL")
        .unwrap_or_else(|_| "http://localhost:3002".to_string());
    let laya_url = std::env::var("LAYA_BASE_URL")
        .or_else(|_| std::env::var("FASTFIT_BASE_URL"))
        .unwrap_or_else(|_| "http://localhost:8088".to_string());

    let enable_ollama_cloud = std::env::var("ENABLE_OLLAMA_CLOUD")
        .unwrap_or_else(|_| "FALSE".to_string())
        .to_uppercase() == "TRUE";

    let ollama_url = if enable_ollama_cloud {
        std::env::var("CLOUD_OLLAMA_BASE_URL")
            .unwrap_or_else(|_| "https://api.ollama.com".to_string())
    } else {
        std::env::var("LOCAL_OLLAMA_BASE_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string())
    };

    let ollama_api_key = std::env::var("OLLAMA_API_KEY").ok();
    let ollama_cloud_model = std::env::var("OLLAMA_CLOUD_MODEL").ok().filter(|s| !s.is_empty());
    let tier1_model = std::env::var("TIER1_MODEL")
        .unwrap_or_else(|_| "gemma3n:e2b".to_string());
    let subagent_model = std::env::var("SUBAGENT_MODEL")
        .unwrap_or_else(|_| tier1_model.clone());

    let jwt_secret = require_secret_env("JWT_SECRET")
        .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
    let research_api_url = std::env::var("RESEARCH_API_URL")
        .unwrap_or_else(|_| "http://localhost:8182".to_string());
    let self_improving_url = std::env::var("SELF_IMPROVING_URL")
        .unwrap_or_else(|_| "http://localhost:8091".to_string());
    let internal_service_token = require_secret_env("INTERNAL_SERVICE_TOKEN")
        .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;

    tracing::info!("tier1_model={} subagent_model={}", tier1_model, subagent_model);

    let development = std::env::var("DEVELOPMENT")
        .unwrap_or_else(|_| "FALSE".to_string())
        .to_uppercase() == "TRUE";

    let s3_bucket_name = std::env::var("S3_BUCKET_NAME").unwrap_or_default();
    let aws_region = resolve_aws_region();
    let s3_bucket_obj = if !s3_bucket_name.is_empty() {
        if let (Ok(key), Ok(secret)) = (std::env::var("AWS_ACCESS_KEY_ID"), std::env::var("AWS_SECRET_ACCESS_KEY")) {
            let creds = s3::creds::Credentials::new(Some(&key), Some(&secret), None, None, None).unwrap();
            let region: s3::region::Region = aws_region.parse().unwrap_or(s3::region::Region::Custom {
                region: aws_region.clone(),
                endpoint: format!("https://s3.{}.amazonaws.com", aws_region),
            });
            Some(std::sync::Arc::new(s3::Bucket::new(&s3_bucket_name, region, creds).unwrap().with_path_style()))
        } else {
            tracing::warn!("AWS credentials not found, S3 upload disabled");
            None
        }
    } else {
        tracing::warn!("S3_BUCKET_NAME not set, S3 upload disabled");
        None
    };

    let enable_verification_email = std::env::var("ENABLE_VERIFICATION_EMAIL")
        .map(|v| v.to_uppercase() == "TRUE" || v == "1")
        .unwrap_or(false);
    let aws_ses_from_email = std::env::var("AWS_SES_FROM_EMAIL")
        .unwrap_or_else(|_| "noreply@nefertiti.ai".to_string());

    let hive_base_url = std::env::var("HIVE_BASE_URL")
        .unwrap_or_else(|_| "http://localhost:3333".to_string());

    let coordinator_url = std::env::var("COORDINATOR_URL")
        .unwrap_or_else(|_| "http://localhost:8181".to_string());
    let guardrails_engine_url = std::env::var("GUARDRAILS_ENGINE_URL")
        .unwrap_or_else(|_| "http://localhost:8000".to_string());

    let google_client_id = std::env::var("GOOGLE_CLIENT_ID")
        .unwrap_or_default();
    let google_client_secret = std::env::var("GOOGLE_CLIENT_SECRET")
        .unwrap_or_default();
    let google_redirect_uri = std::env::var("GOOGLE_REDIRECT_URI")
        .unwrap_or_else(|_| "https://www.nefertitiai.com/api/auth/callback/google".to_string());

    tracing::info!("ENABLE_VERIFICATION_EMAIL={} AWS_SES_FROM_EMAIL={}", enable_verification_email, aws_ses_from_email);

    // Initialize ML-KEM Post-Quantum Key Store
    let mlkem_seed = load_or_create_encrypted_mlkem_seed();
    let mlkem_decaps = DecapsulationKey::<MlKem768>::from_seed(mlkem_seed.into());
    let mlkem_encaps = mlkem_decaps.encapsulation_key().clone();

    let beta_invitation_only = std::env::var("BETA_INVITATION_ONLY")
        .unwrap_or_else(|_| "FALSE".to_string())
        .to_uppercase() == "TRUE";

    let admin_emails: Vec<String> = std::env::var("ADMIN_EMAILS")
        .unwrap_or_else(|_| "admin@nefertitiai.com".to_string())
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let admin_usernames: Vec<String> = std::env::var("ADMIN_USERNAMES")
        .unwrap_or_else(|_| "admin".to_string())
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    tracing::info!("🔑 Configured admin emails: {:?}, admin usernames: {:?}", admin_emails, admin_usernames);

    let shared_http_client = reqwest::Client::new();
    let orchestrator: Arc<dyn AgentOrchestrator> = Arc::new(RoutaHermesOrchestrator::from_env(shared_http_client.clone()));
    let pq_fifo_queue = pq_paid_bridge::PqFifoQueueState::new();
    pq_fifo_queue.spawn_worker(Arc::clone(&orchestrator), |val, key| {
        format_mlkem_response_with_key(val, key)
    });
    let product_key_secret = pq_paid_bridge::resolve_product_key_secret(&jwt_secret);
    let static_product_keys = pq_paid_bridge::load_static_product_keys_from_env();
    let polar_config = polar_billing::PolarConfig::from_env(&hive_base_url);
    tracing::info!(
        "💳 Polar billing config: api_configured={}, webhook_configured={}, api_base={}",
        polar_config.is_api_configured(),
        polar_config.is_webhook_configured(),
        polar_config.api_base_url
    );

    let state = AppState {
        db,
        pg_pool: pg_pool.clone(),
        http_client: shared_http_client,
        hermes_url,
        hermes_api_key,
        tts_url,
        laya_url,
        ollama_url,
        ollama_api_key,
        ollama_cloud_model,
        tier1_model,
        subagent_model,
        enable_ollama_cloud,
        jwt_secret,
        research_api_url,
        self_improving_url,
        internal_service_token,
        development,
        s3_bucket_obj,
        s3_bucket_name,
        aws_region,
        enable_verification_email,
        aws_ses_from_email,
        hive_base_url,
        coordinator_url,
        guardrails_engine_url,
        google_client_id,
        google_client_secret,
        google_redirect_uri,
        mlkem_decaps_key: Arc::new(mlkem_decaps),
        mlkem_encaps_key: Arc::new(mlkem_encaps),
        mlkem_sessions: Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new())),
        beta_invitation_only,
        admin_emails,
        admin_usernames,
        orchestrator,
        beta_signup_limiter: Arc::new(TokioMutex::new(std::collections::HashMap::new())),
        pq_fifo_queue,
        product_key_secret,
        static_product_keys,
        polar_config,
        pending_t3_plans: Arc::new(TokioMutex::new(std::collections::HashMap::new())),
    };

async fn security_headers_middleware(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> impl IntoResponse {
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::HeaderName::from_static("x-content-type-options"),
        axum::http::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        axum::http::header::HeaderName::from_static("x-frame-options"),
        axum::http::HeaderValue::from_static("DENY"),
    );
    headers.insert(
        axum::http::header::HeaderName::from_static("referrer-policy"),
        axum::http::HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        axum::http::header::HeaderName::from_static("permissions-policy"),
        axum::http::HeaderValue::from_static("geolocation=(), payment=(), usb=()"),
    );
    headers.insert(
        axum::http::header::HeaderName::from_static("cross-origin-opener-policy"),
        axum::http::HeaderValue::from_static("unsafe-none"),
    );
    headers.insert(
        axum::http::header::HeaderName::from_static("content-security-policy"),
        axum::http::HeaderValue::from_static("default-src 'self'; script-src 'self' 'wasm-unsafe-eval' https://accounts.google.com https://apis.google.com; style-src 'self' 'unsafe-inline' https://accounts.google.com https://fonts.googleapis.com; font-src 'self' https://fonts.gstatic.com data:; frame-src 'self' https://accounts.google.com; img-src 'self' data: https:; connect-src 'self' ws: wss: https:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none';"),
    );
    response
}

    let app = Router::new()
        .route("/health", get(health_check))
        .route("/ws/chat", get(ws_router))
        .route("/ws/mlkem", get(ws_mlkem_handler))
        .route("/api/mlkem/public-key", get(get_mlkem_public_key))
        .route("/api/mlkem/exchange", post(handle_mlkem_exchange))
        .route("/api/pq/trial/issue", post(pq_issue_trial_key_handler))
        .route("/api/pq/chat", post(pq_ephemeral_chat_handler))
        .route("/api/pq/mcp", post(pq_hosted_mcp_handler))
        .route("/api/pq/fifo/enqueue", post(pq_fifo_enqueue_handler))
        .route("/api/pq/fifo/status", post(pq_fifo_status_handler))
        .route("/api/pq/email/final-result", post(pq_email_final_result_handler))
        .route("/api/public/beta-signup", post(beta_signup_handler))
        .route("/api/auth/register", post(register_handler))
        .route("/api/auth/login", post(login_handler))
        .route("/api/auth/google", post(google_auth_handler))
        .route("/api/auth/google/config", get(google_auth_config_handler))
        .route("/api/auth/verify-email", get(verify_email_handler).post(verify_email_handler))
        .route("/api/auth/invitation", get(get_user_invitation_handler))
        .route("/api/profile", get(mlkem_required_handler).put(mlkem_required_handler).delete(mlkem_required_handler))
        .route("/api/auth/profile", get(mlkem_required_handler).put(mlkem_required_handler).delete(mlkem_required_handler))
        .route("/api/auth/account", delete(mlkem_required_handler))
        .route("/api/billing/balance", get(mlkem_required_handler))
        .route("/api/billing/topup", post(mlkem_required_handler))
        .route("/api/billing/history", get(mlkem_required_handler))
        .route("/api/webhooks/polar", post(polar_webhook_handler))
        .route("/api/conversations", get(mlkem_required_handler))
        .route("/api/conversations/:id", get(mlkem_required_handler).delete(mlkem_required_handler))
        .route("/api/conversations/:id/project", get(mlkem_required_handler).post(mlkem_required_handler))
        .route("/api/livekit/token", get(get_livekit_token_handler).post(get_livekit_token_handler))
        .route("/api/chat", post(api_chat_handler))
        .route("/api/laya/feedback", post(laya_feedback_handler))
        .route("/api/vault/sync", post(sync_vaultwarden_handler))
        .route("/api/vault/pull", get(pull_vaultwarden_handler).post(pull_vaultwarden_handler))
        .route("/generate_hash", post(generate_hash_handler))

        .route("/get_by_hash/:hash_value", get(get_by_hash_handler))
        .route("/user/:user_id/hashes", get(get_user_hashes_handler))
        .route("/upload_version", post(upload_version_handler))
        .route("/get_version/:hash_value/:version", get(get_version_handler))
        .route("/download_version/:hash_value/:version", get(download_version_handler))
        .route("/get_versions/:hash_value", get(get_all_versions_handler))
        .route("/database/stats", get(database_stats_handler))
        .route("/api/admin/users", get(mlkem_required_handler))
        .route("/api/admin/users/:id", delete(mlkem_required_handler))
        .route("/api/admin/users/:id/role", post(mlkem_required_handler))
        .route("/api/admin/users/:id/reset-idle", post(mlkem_required_handler))
        .route("/api/admin/maintenance/check-inactivity", post(mlkem_required_handler))
        .route("/api/admin/security/overview", get(admin_security_overview_handler))
        .route("/api/admin/security/scan", post(admin_security_scan_handler))
        .route("/api/admin/security/remediate", post(admin_security_remediate_handler))

        .layer(axum::middleware::from_fn(security_headers_middleware))
        .layer(build_cors_layer(&state.hive_base_url))
        .with_state(state.clone());

    let state_inactivity = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(tokio::time::Duration::from_secs(10)).await;
        loop {
            match process_inactivity_lifecycle(&state_inactivity).await {
                Ok(res) => {
                    tracing::info!(
                        "🕒 Inactivity lifecycle check completed: checked={}, deleted={}, warnings=[90d:{}, 120d:{}, 150d:{}, 170d:{}, 175d:{}]",
                        res.checked_count,
                        res.accounts_deleted,
                        res.warnings_sent_90,
                        res.warnings_sent_120,
                        res.warnings_sent_150,
                        res.warnings_sent_170,
                        res.warnings_sent_175
                    );
                }
                Err(e) => {
                    tracing::warn!("⚠️ Inactivity lifecycle check error: {}", e);
                }
            }
            tokio::time::sleep(tokio::time::Duration::from_secs(3600)).await;
        }
    });

    if let Some(pg) = pg_pool.clone() {
        let http_worker = reqwest::Client::new();
        tokio::spawn(async move {
            tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;
            loop {
                if let Ok(client) = pg.get().await {
                    let rows_res = client.query(
                        "SELECT id, kind, email, first_name, last_name FROM beta_waitlist WHERE zoho_sync_status IN ('pending', 'failed') LIMIT 25",
                        &[],
                    ).await;
                    if let Ok(rows) = rows_res {
                        for row in rows {
                            let id: String = row.get(0);
                            let kind: String = row.get(1);
                            let email: String = row.get(2);
                            let first: Option<String> = row.get(3);
                            let last: Option<String> = row.get(4);

                            let list_key = match kind.as_str() {
                                "closed" => std::env::var("ZOHO_LIST_CLOSED").ok(),
                                _ => std::env::var("ZOHO_LIST_OPEN").ok(),
                            };

                            match sync_contact_to_zoho_campaigns(&http_worker, &email, first.as_deref(), last.as_deref(), list_key.as_deref()).await {
                                Ok(_) => {
                                    tracing::info!("✅ Background sync: pushed {} to Zoho Campaigns", redact_email_for_log(&email));
                                    let _ = client.execute(
                                        "UPDATE beta_waitlist SET zoho_sync_status = 'synced', updated_at = NOW() WHERE id = $1",
                                        &[&id],
                                    ).await;
                                }
                                Err(e) => {
                                    tracing::warn!("⚠️ Background sync: Zoho Campaigns failed for {}: {}", redact_email_for_log(&email), e);
                                }
                            }
                        }
                    }
                }
                tokio::time::sleep(tokio::time::Duration::from_secs(300)).await;
            }
        });
    }

    let port = 42617;
    let addr = format!("0.0.0.0:{}", port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("Server listening on http://{}", addr);

    axum::serve(listener, app).await?;
    Ok(())
}

// ── Health ────────────────────────────────────────────────────────────────────
async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "service": "nefertiti-hive-rust"
    }))
}

// ── Auth Handlers ─────────────────────────────────────────────────────────────
#[derive(serde::Deserialize)]
struct RegisterRequest {
    username: String,
    email: String,
    password: String,
    full_name: Option<String>,
    invitation_code: Option<String>,
    #[serde(default)]
    age_confirmed: bool,
    #[serde(default)]
    accepted_privacy_policy: bool,
    #[serde(default)]
    accepted_terms: bool,
}

#[derive(serde::Deserialize)]
struct LoginRequest {
    username: String,
    password: String,
}

#[derive(serde::Serialize, Clone, Debug)]
struct UserPublic {
    id: String,
    username: String,
    email: String,
    full_name: Option<String>,
    avatar_url: Option<String>,
    bio: Option<String>,
    created_at: i64,
    updated_at: Option<i64>,
    is_verified: bool,
    role: String,
    is_admin: bool,
    last_active_at: Option<i64>,
    inactivity_warning_level: i32,
}

#[derive(serde::Serialize, Clone, Debug)]
struct AdminUserItem {
    id: String,
    username: String,
    email: String,
    full_name: Option<String>,
    avatar_url: Option<String>,
    created_at: i64,
    updated_at: Option<i64>,
    is_verified: bool,
    role: String,
    is_admin: bool,
    last_active_at: i64,
    idle_days: i64,
    inactivity_warning_level: i32,
    warning_status: String,
    days_until_deletion: i64,
}

#[derive(serde::Serialize, serde::Deserialize, Default, Clone, Debug)]
struct InactivityLifecycleResult {
    checked_count: usize,
    warnings_sent_90: usize,
    warnings_sent_120: usize,
    warnings_sent_150: usize,
    warnings_sent_170: usize,
    warnings_sent_175: usize,
    accounts_deleted: usize,
    details: Vec<String>,
}

#[derive(serde::Deserialize)]
struct AdminUpdateRoleRequest {
    role: String,
    is_admin: Option<bool>,
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    type HmacSha256 = Hmac<Sha256>;
    let mut mac: HmacSha256 = Mac::new_from_slice(key).expect("HMAC can take key of any size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn get_signature_key(secret: &str, date_stamp: &str, region_name: &str, service_name: &str) -> Vec<u8> {
    let k_secret = format!("AWS4{}", secret);
    let k_date = hmac_sha256(k_secret.as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region_name.as_bytes());
    let k_service = hmac_sha256(&k_region, service_name.as_bytes());
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    k_signing
}

/// Redacts an email address for privacy-safe operational logging (e.g. `alice@example.com` -> `a***@example.com`).
fn redact_email_for_log(email: &str) -> String {
    let trimmed = email.trim();
    if let Some((local, domain)) = trimmed.split_once('@') {
        let first = local.chars().next().unwrap_or('*');
        if !domain.is_empty() {
            return format!("{}***@{}", first, domain);
        }
    }
    "<redacted>".to_string()
}

async fn send_verification_email(
    recipient_email: &str,
    verification_link: &str,
    aws_region: &str,
    from_email: &str,
    http_client: &reqwest::Client,
) -> Result<(), String> {
    let masked_recipient = redact_email_for_log(recipient_email);
    tracing::info!("📧 Sending verification email to {}", masked_recipient);

    let access_key = match std::env::var("AWS_ACCESS_KEY_ID") {
        Ok(k) if !k.is_empty() => k,
        _ => {
            tracing::warn!("AWS_ACCESS_KEY_ID not set; skipping SES verification email dispatch for {}", masked_recipient);
            return Ok(());
        }
    };
    let secret_key = match std::env::var("AWS_SECRET_ACCESS_KEY") {
        Ok(s) if !s.is_empty() => s,
        _ => {
            tracing::warn!("AWS_SECRET_ACCESS_KEY not set; skipping SES verification email dispatch for {}", masked_recipient);
            return Ok(());
        }
    };

    let subject = "Verify your Nefertiti Hive account";
    let body_text = format!(
        "Welcome to Nefertiti Hive!\n\nPlease click the following link to verify your email address and complete registration:\n{}\n\nIf you did not request this, please ignore this email.",
        verification_link
    );
    let body_html = format!(
        r#"<!DOCTYPE html>
<html>
<head><meta charset="utf-8"></head>
<body style="font-family: sans-serif; background-color: #0f172a; color: #f8fafc; padding: 40px 20px;">
  <div style="max-width: 600px; margin: 0 auto; background-color: #1e293b; padding: 32px; border-radius: 16px; border: 1px solid #334155;">
    <h2 style="color: #d4af37; margin-top: 0;">Welcome to Nefertiti Hive</h2>
    <p style="color: #cbd5e1; font-size: 16px; line-height: 1.6;">
      Thank you for signing up. Please verify your email address to complete your account setup and activate access.
    </p>
    <div style="margin: 32px 0; text-align: center;">
      <a href="{}" style="background-color: #d4af37; color: #0f172a; padding: 14px 28px; text-decoration: none; font-weight: bold; border-radius: 8px; display: inline-block;">
        Verify Email Address
      </a>
    </div>
    <p style="color: #94a3b8; font-size: 14px;">
      Or copy and paste this link in your browser:<br>
      <a href="{}" style="color: #d4af37;">{}</a>
    </p>
  </div>
</body>
</html>"#,
        verification_link, verification_link, verification_link
    );

    let host = format!("email.{}.amazonaws.com", aws_region);
    let canonical_uri = "/v2/email/outbound-emails";

    let payload = serde_json::json!({
        "FromEmailAddress": from_email,
        "Destination": {
            "ToAddresses": [recipient_email]
        },
        "Content": {
            "Simple": {
                "Subject": { "Data": subject, "Charset": "UTF-8" },
                "Body": {
                    "Text": { "Data": body_text, "Charset": "UTF-8" },
                    "Html": { "Data": body_html, "Charset": "UTF-8" }
                }
            }
        }
    });

    let payload_bytes = serde_json::to_vec(&payload).unwrap();
    let payload_hash = hex::encode(sha2::Sha256::digest(&payload_bytes));

    let now = chrono::Utc::now();
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();

    let canonical_headers = format!(
        "content-type:application/json\nhost:{}\nx-amz-date:{}\n",
        host, amz_date
    );
    let signed_headers = "content-type;host;x-amz-date";

    let canonical_request = format!(
        "POST\n{}\n\n{}\n{}\n{}",
        canonical_uri, canonical_headers, signed_headers, payload_hash
    );

    let canonical_request_hash = hex::encode(sha2::Sha256::digest(canonical_request.as_bytes()));
    let credential_scope = format!("{}/{}/ses/aws4_request", date_stamp, aws_region);
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{}\n{}",
        amz_date, credential_scope, canonical_request_hash
    );

    let signing_key = get_signature_key(&secret_key, &date_stamp, aws_region, "ses");
    let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));

    let authorization_header = format!(
        "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
        access_key, credential_scope, signed_headers, signature
    );

    let endpoint = format!("https://{}{}", host, canonical_uri);

    let res = http_client
        .post(&endpoint)
        .header("Content-Type", "application/json")
        .header("Host", &host)
        .header("X-Amz-Date", &amz_date)
        .header("Authorization", &authorization_header)
        .body(payload_bytes)
        .send()
        .await;

    match res {
        Ok(resp) if resp.status().is_success() => {
            tracing::info!("Successfully dispatched SES verification email to {}", masked_recipient);
        }
        Ok(resp) => {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            tracing::warn!(
                "Amazon SES returned status {} for {} ({} bytes error body)",
                status,
                masked_recipient,
                text.len()
            );
        }
        Err(err) => {
            tracing::warn!(
                "Failed to contact Amazon SES endpoint for {}: {}",
                masked_recipient,
                err
            );
        }
    }

    Ok(())
}

async fn send_inactivity_warning_email(
    recipient_email: &str,
    username: &str,
    days_inactive: i64,
    days_remaining: i64,
    aws_region: &str,
    from_email: &str,
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<(), String> {
    let (subject, urgency_badge, urgency_color) = match days_inactive {
        d if d >= 175 => (
            "CRITICAL: Your Nefertiti Hive account will be deleted in 5 days due to inactivity",
            "CRITICAL WARNING (5 DAYS REMAINING)",
            "#ef4444",
        ),
        d if d >= 170 => (
            "URGENT: Your Nefertiti Hive account will be deleted in 10 days due to inactivity",
            "URGENT NOTICE (10 DAYS REMAINING)",
            "#f97316",
        ),
        d if d >= 150 => (
            "Warning: Your Nefertiti Hive account will be deleted in 30 days due to inactivity",
            "INACTIVITY WARNING (30 DAYS REMAINING)",
            "#f59e0b",
        ),
        d if d >= 120 => (
            "Notice: Inactivity warning for your Nefertiti Hive account (60 days remaining)",
            "INACTIVITY NOTICE (60 DAYS REMAINING)",
            "#eab308",
        ),
        _ => (
            "Notice: Inactivity warning for your Nefertiti Hive account (90 days remaining)",
            "INACTIVITY NOTICE (90 DAYS REMAINING)",
            "#38bdf8",
        ),
    };

    let login_link = format!("{}/login", base_url.trim_end_matches('/'));

    let body_text = format!(
        "Hello {},\n\nYour Nefertiti Hive account has been inactive for {} days.\n\nUnder our privacy and data retention policy, accounts inactive for 180 days are permanently purged.\nYou have {} days remaining before your account and associated vault data are deleted.\n\nTo refresh your idle time and keep your account active, please log in:\n{}\n\nNefertiti Hive Security Team",
        username, days_inactive, days_remaining, login_link
    );

    let body_html = format!(
        r#"<!DOCTYPE html>
<html>
<head><meta charset="utf-8"></head>
<body style="font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Helvetica, Arial, sans-serif; background-color: #0a0c14; color: #f8fafc; padding: 40px 20px;">
  <div style="max-width: 600px; margin: 0 auto; background-color: #12141d; padding: 32px; border-radius: 16px; border: 1px solid rgba(192, 253, 18, 0.2); box-shadow: 0 20px 40px rgba(0,0,0,0.8);">
    <div style="margin-bottom: 24px; text-align: center;">
      <span style="display: inline-block; padding: 6px 14px; background-color: {urgency_color}22; border: 1px solid {urgency_color}; color: {urgency_color}; border-radius: 9999px; font-size: 12px; font-weight: 700; letter-spacing: 0.05em;">
        {urgency_badge}
      </span>
    </div>
    <h2 style="color: #c0fd12; margin-top: 0; font-size: 22px; text-align: center;">Nefertiti Account Inactivity Alert</h2>
    <p style="color: #cbd5e1; font-size: 15px; line-height: 1.6;">
      Hello <strong>{username}</strong>,
    </p>
    <p style="color: #cbd5e1; font-size: 15px; line-height: 1.6;">
      We noticed you have not logged in to your Nefertiti Hive account for <strong>{days_inactive} days</strong>.
    </p>
    <p style="color: #cbd5e1; font-size: 15px; line-height: 1.6;">
      To protect user privacy and system security, accounts inactive for 180 days and their associated encrypted vaults are permanently purged. You have <strong>{days_remaining} days remaining</strong> before scheduled deletion.
    </p>
    <div style="margin: 32px 0; text-align: center;">
      <a href="{login_link}" style="background-color: #c0fd12; color: #0a0c14; padding: 14px 28px; text-decoration: none; font-weight: 700; border-radius: 8px; display: inline-block; font-size: 16px;">
        Log In to Keep Account Active
      </a>
    </div>
    <p style="color: #94a3b8; font-size: 13px; line-height: 1.5; border-top: 1px solid rgba(255, 255, 255, 0.1); padding-top: 20px;">
      Logging in automatically resets your idle timer back to 0 days.<br>
      Or open this link directly: <a href="{login_link}" style="color: #c0fd12;">{login_link}</a>
    </p>
  </div>
</body>
</html>"#,
        urgency_color = urgency_color,
        urgency_badge = urgency_badge,
        username = username,
        days_inactive = days_inactive,
        days_remaining = days_remaining,
        login_link = login_link
    );

    let masked_recipient = redact_email_for_log(recipient_email);
    let access_key = match std::env::var("AWS_ACCESS_KEY_ID") {
        Ok(k) if !k.is_empty() => k,
        _ => {
            tracing::warn!("AWS_ACCESS_KEY_ID not set. Skipping inactivity warning for {}: {} days idle", masked_recipient, days_inactive);
            return Ok(());
        }
    };
    let secret_key = match std::env::var("AWS_SECRET_ACCESS_KEY") {
        Ok(s) if !s.is_empty() => s,
        _ => {
            tracing::warn!("AWS_SECRET_ACCESS_KEY not set. Skipping inactivity warning for {}: {} days idle", masked_recipient, days_inactive);
            return Ok(());
        }
    };

    let host = format!("email.{}.amazonaws.com", aws_region);
    let canonical_uri = "/v2/email/outbound-emails";

    let payload = serde_json::json!({
        "FromEmailAddress": from_email,
        "Destination": {
            "ToAddresses": [recipient_email]
        },
        "Content": {
            "Simple": {
                "Subject": { "Data": subject, "Charset": "UTF-8" },
                "Body": {
                    "Text": { "Data": body_text, "Charset": "UTF-8" },
                    "Html": { "Data": body_html, "Charset": "UTF-8" }
                }
            }
        }
    });

    let payload_bytes = serde_json::to_vec(&payload).unwrap();
    let payload_hash = hex::encode(sha2::Sha256::digest(&payload_bytes));

    let now = chrono::Utc::now();
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();

    let canonical_headers = format!(
        "content-type:application/json\nhost:{}\nx-amz-date:{}\n",
        host, amz_date
    );
    let signed_headers = "content-type;host;x-amz-date";

    let canonical_request = format!(
        "POST\n{}\n\n{}\n{}\n{}",
        canonical_uri, canonical_headers, signed_headers, payload_hash
    );

    let algorithm = "AWS4-HMAC-SHA256";
    let credential_scope = format!("{}/{}/ses/aws4_request", date_stamp, aws_region);
    let string_to_sign = format!(
        "{}\n{}\n{}\n{}",
        algorithm,
        amz_date,
        credential_scope,
        hex::encode(sha2::Sha256::digest(canonical_request.as_bytes()))
    );

    let signing_key = get_signature_key(&secret_key, &date_stamp, aws_region, "ses");
    let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));

    let authorization_header = format!(
        "{} Credential={}/{}, SignedHeaders={}, Signature={}",
        algorithm, access_key, credential_scope, signed_headers, signature
    );

    let endpoint = format!("https://{}{}", host, canonical_uri);
    let res = http_client
        .post(&endpoint)
        .header("Content-Type", "application/json")
        .header("Host", &host)
        .header("X-Amz-Date", &amz_date)
        .header("Authorization", &authorization_header)
        .body(payload_bytes)
        .send()
        .await;

    match res {
        Ok(resp) if resp.status().is_success() => {
            tracing::info!("✅ Dispatched SES inactivity warning email ({}d idle) to {}", days_inactive, masked_recipient);
        }
        Ok(resp) => {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            tracing::warn!("⚠️ SES inactivity email error {} ({} bytes) for {}", status, text.len(), masked_recipient);
        }
        Err(e) => {
            tracing::warn!("⚠️ Failed to send SES inactivity email to {}: {}", masked_recipient, e);
        }
    }

    Ok(())
}

async fn set_user_warning_level(state: &AppState, user_id: &str, level: i32) {
    if let Some(pg) = &state.pg_pool {
        if let Ok(client) = pg.get().await {
            let _ = client.execute(
                "UPDATE users SET inactivity_warning_level = $1 WHERE id = $2",
                &[&level, &user_id],
            ).await;
        }
        return;
    }

    if let Some(sqlite_pool) = &state.db {
        if let Ok(conn) = sqlite_pool.get() {
            let _ = conn.execute(
                "UPDATE users SET inactivity_warning_level = ? WHERE id = ?",
                (level, user_id),
            );
        }
    }
}

async fn process_inactivity_lifecycle(state: &AppState) -> Result<InactivityLifecycleResult, String> {
    let mut result = InactivityLifecycleResult::default();
    let now_epoch = chrono::Utc::now().timestamp();
    let base_url = if !state.development {
        "https://www.nefertitiai.com".to_string()
    } else {
        state.hive_base_url.clone()
    };

    struct InactiveCandidate {
        id: String,
        username: String,
        email: String,
        created_at: i64,
        last_active_at: Option<i64>,
        warning_level: i32,
    }

    let candidates: Vec<InactiveCandidate> = if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| e.to_string())?;
        let rows = client.query(
            "SELECT id, username, email, extract(epoch from created_at)::bigint, extract(epoch from last_active_at)::bigint, inactivity_warning_level FROM users WHERE is_admin = FALSE AND role != 'admin'",
            &[],
        ).await.map_err(|e| e.to_string())?;

        rows.into_iter().map(|row| InactiveCandidate {
            id: row.get(0),
            username: row.get(1),
            email: row.get(2),
            created_at: row.get(3),
            last_active_at: row.get(4),
            warning_level: row.get(5),
        }).collect()
    } else if let Some(sqlite_pool) = &state.db {
        let conn = sqlite_pool.get().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare(
            "SELECT id, username, email, created_at, last_active_at, inactivity_warning_level FROM users WHERE is_admin = 0 AND role != 'admin'"
        ).map_err(|e| e.to_string())?;

        let rows = stmt.query_map([], |row| {
            Ok(InactiveCandidate {
                id: row.get(0)?,
                username: row.get(1)?,
                email: row.get(2)?,
                created_at: row.get(3)?,
                last_active_at: row.get::<_, Option<i64>>(4).unwrap_or(None),
                warning_level: row.get::<_, i32>(5).unwrap_or(0),
            })
        }).map_err(|e| e.to_string())?;

        let mut list = Vec::new();
        for r in rows {
            if let Ok(c) = r {
                list.push(c);
            }
        }
        list
    } else {
        return Err("No database pool available".to_string());
    };

    result.checked_count = candidates.len();

    for c in candidates {
        let active_time = c.last_active_at.unwrap_or(c.created_at);
        let idle_secs = (now_epoch - active_time).max(0);
        let idle_days = idle_secs / 86400;

        if idle_days >= 180 {
            tracing::warn!("🗑️ [INACTIVITY AUDIT] Purging user '{}' ({}) - inactive for {} days (>= 180 days)", c.username, c.id, idle_days);
            match perform_delete_account(state, &c.id).await {
                Ok(_) => {
                    result.accounts_deleted += 1;
                    result.details.push(format!("Deleted user '{}' ({} days inactive)", c.username, idle_days));
                }
                Err(e) => {
                    tracing::error!("Failed to purge inactive user '{}': {}", c.username, e);
                    result.details.push(format!("Failed to delete user '{}': {}", c.username, e));
                }
            }
        } else if idle_days >= 175 && c.warning_level < 175 {
            let days_left = (180 - idle_days).max(1);
            let _ = send_inactivity_warning_email(&c.email, &c.username, idle_days, days_left, &state.aws_region, &state.aws_ses_from_email, &state.http_client, &base_url).await;
            set_user_warning_level(state, &c.id, 175).await;
            result.warnings_sent_175 += 1;
            result.details.push(format!("Sent 175-day warning to '{}' ({} days left)", c.username, days_left));
        } else if idle_days >= 170 && c.warning_level < 170 {
            let days_left = (180 - idle_days).max(1);
            let _ = send_inactivity_warning_email(&c.email, &c.username, idle_days, days_left, &state.aws_region, &state.aws_ses_from_email, &state.http_client, &base_url).await;
            set_user_warning_level(state, &c.id, 170).await;
            result.warnings_sent_170 += 1;
            result.details.push(format!("Sent 170-day warning to '{}' ({} days left)", c.username, days_left));
        } else if idle_days >= 150 && c.warning_level < 150 {
            let days_left = (180 - idle_days).max(1);
            let _ = send_inactivity_warning_email(&c.email, &c.username, idle_days, days_left, &state.aws_region, &state.aws_ses_from_email, &state.http_client, &base_url).await;
            set_user_warning_level(state, &c.id, 150).await;
            result.warnings_sent_150 += 1;
            result.details.push(format!("Sent 150-day warning to '{}' ({} days left)", c.username, days_left));
        } else if idle_days >= 120 && c.warning_level < 120 {
            let days_left = (180 - idle_days).max(1);
            let _ = send_inactivity_warning_email(&c.email, &c.username, idle_days, days_left, &state.aws_region, &state.aws_ses_from_email, &state.http_client, &base_url).await;
            set_user_warning_level(state, &c.id, 120).await;
            result.warnings_sent_120 += 1;
            result.details.push(format!("Sent 120-day warning to '{}' ({} days left)", c.username, days_left));
        } else if idle_days >= 90 && c.warning_level < 90 {
            let days_left = (180 - idle_days).max(1);
            let _ = send_inactivity_warning_email(&c.email, &c.username, idle_days, days_left, &state.aws_region, &state.aws_ses_from_email, &state.http_client, &base_url).await;
            set_user_warning_level(state, &c.id, 90).await;
            result.warnings_sent_90 += 1;
            result.details.push(format!("Sent 90-day warning to '{}' ({} days left)", c.username, days_left));
        }
    }

    Ok(result)
}

async fn is_user_admin(state: &AppState, user_id: &str) -> bool {
    if let Some(pg) = &state.pg_pool {
        if let Ok(client) = pg.get().await {
            if let Ok(Some(row)) = client.query_opt(
                "SELECT role, is_admin, email, username FROM users WHERE id = $1",
                &[&user_id],
            ).await {
                let role: String = row.get(0);
                let is_admin: bool = row.get(1);
                let email: String = row.get(2);
                let username: String = row.get(3);
                if is_admin || role == "admin" || state.admin_emails.contains(&email.to_lowercase()) || state.admin_usernames.contains(&username.to_lowercase()) {
                    return true;
                }
            }
        }
        return false;
    }

    if let Some(sqlite_pool) = &state.db {
        if let Ok(conn) = sqlite_pool.get() {
            if let Ok((role, is_admin, email, username)) = conn.query_row(
                "SELECT role, is_admin, email, username FROM users WHERE id = ?",
                [user_id],
                |row| Ok((
                    row.get::<_, String>(0).unwrap_or_else(|_| "user".to_string()),
                    row.get::<_, i64>(1).unwrap_or(0) != 0,
                    row.get::<_, String>(2).unwrap_or_default(),
                    row.get::<_, String>(3).unwrap_or_default(),
                ))
            ) {
                if is_admin || role == "admin" || state.admin_emails.contains(&email.to_lowercase()) || state.admin_usernames.contains(&username.to_lowercase()) {
                    return true;
                }
            }
        }
    }

    false
}

// ── Zoho Campaigns Integration ────────────────────────────────────────────────
fn split_full_name(name: &Option<String>) -> (Option<String>, Option<String>) {
    if let Some(n) = name {
        let parts: Vec<&str> = n.trim().split_whitespace().collect();
        if parts.is_empty() {
            (None, None)
        } else if parts.len() == 1 {
            (Some(parts[0].to_string()), None)
        } else {
            let first = parts[0].to_string();
            let last = parts[1..].join(" ");
            (Some(first), Some(last))
        }
    } else {
        (None, None)
    }
}

async fn get_zoho_access_token(http_client: &reqwest::Client) -> Result<String, String> {
    let client_id = std::env::var("ZOHO_CLIENTID").map_err(|_| "ZOHO_CLIENTID not configured".to_string())?;
    let client_secret = std::env::var("ZOHO_SECRET").map_err(|_| "ZOHO_SECRET not configured".to_string())?;
    let refresh_token = std::env::var("ZOHO_REFRESH_TOKEN").map_err(|_| "ZOHO_REFRESH_TOKEN not configured".to_string())?;
    let accounts_url = std::env::var("ZOHO_ACCOUNTS_URL")
        .unwrap_or_else(|_| "https://accounts.zoho.com".to_string());

    let token_endpoint = format!("{}/oauth/v2/token", accounts_url.trim_end_matches('/'));
    let params = [
        ("refresh_token", refresh_token.as_str()),
        ("client_id", client_id.as_str()),
        ("client_secret", client_secret.as_str()),
        ("grant_type", "refresh_token"),
    ];

    let resp = http_client.post(&token_endpoint)
        .form(&params)
        .send()
        .await
        .map_err(|e| format!("Failed to call Zoho OAuth token endpoint: {}", e))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let err_txt = resp.text().await.unwrap_or_default();
        return Err(format!("Zoho OAuth token error (status {}): {}", status, err_txt));
    }

    let val: serde_json::Value = resp.json()
        .await
        .map_err(|e| format!("Failed to parse Zoho token response JSON: {}", e))?;

    val.get("access_token")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("No access_token field in Zoho token response: {:?}", val))
}

async fn sync_contact_to_zoho_campaigns(
    http_client: &reqwest::Client,
    email: &str,
    first_name: Option<&str>,
    last_name: Option<&str>,
    custom_list_key: Option<&str>,
) -> Result<String, String> {
    let access_token = get_zoho_access_token(http_client).await?;
    let campaigns_url = std::env::var("ZOHO_CAMPAIGNS_URL")
        .unwrap_or_else(|_| "https://campaigns.zoho.com".to_string());

    let list_key = custom_list_key
        .map(|s| s.to_string())
        .or_else(|| std::env::var("ZOHO_LIST_KEY").ok())
        .or_else(|| std::env::var("ZOHO_LIST_OPEN").ok())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "ZOHO_LIST_KEY / ZOHO_LIST_OPEN not configured".to_string())?;

    let mut contact_info = json!({
        "Contact Email": email
    });
    if let Some(fn_val) = first_name {
        let trimmed = fn_val.trim();
        if !trimmed.is_empty() {
            contact_info["First Name"] = json!(trimmed);
        }
    }
    if let Some(ln_val) = last_name {
        let trimmed = ln_val.trim();
        if !trimmed.is_empty() {
            contact_info["Last Name"] = json!(trimmed);
        }
    }

    let endpoint = format!("{}/api/v1.1/json/listsubscribe", campaigns_url.trim_end_matches('/'));
    let contact_info_str = contact_info.to_string();

    let params = [
        ("resfmt", "JSON"),
        ("listkey", list_key.as_str()),
        ("source", "Nefertiti Platform Signup"),
        ("contactinfo", contact_info_str.as_str()),
    ];

    let resp = http_client.post(&endpoint)
        .header("Authorization", format!("Zoho-oauthtoken {}", access_token))
        .form(&params)
        .send()
        .await
        .map_err(|e| format!("Failed to call Zoho Campaigns listsubscribe endpoint: {}", e))?;

    let resp_text = resp.text().await.unwrap_or_default();
    tracing::info!("📬 Zoho Campaigns listsubscribe response for {} ({} bytes)", redact_email_for_log(email), resp_text.len());

    if resp_text.contains("<status>success</status>") || resp_text.contains("\"status\":\"success\"") || resp_text.contains("\"code\":\"0\"") || resp_text.contains("<code>0</code>") {
        Ok(resp_text)
    } else {
        Err(format!("Zoho listsubscribe rejected: {}", resp_text))
    }
}

/// Best-effort Zoho Campaigns unsubscribe across configured lists during account deletion (Privacy Policy Sec. 6 & 7).
async fn unsubscribe_contact_from_zoho_campaigns(
    http_client: &reqwest::Client,
    email: &str,
) {
    let clean_email = email.trim();
    if clean_email.is_empty() {
        return;
    }
    let access_token = match get_zoho_access_token(http_client).await {
        Ok(t) => t,
        Err(_) => return, // Zoho not configured in this environment
    };
    let campaigns_url = std::env::var("ZOHO_CAMPAIGNS_URL")
        .unwrap_or_else(|_| "https://campaigns.zoho.com".to_string());
    let endpoint = format!(
        "{}/api/v1.1/json/listunsubscribe",
        campaigns_url.trim_end_matches('/')
    );
    let mut list_keys = Vec::new();
    for env_key in ["ZOHO_LIST_KEY", "ZOHO_LIST_OPEN", "ZOHO_LIST_CLOSED"] {
        if let Ok(v) = std::env::var(env_key) {
            let t = v.trim().to_string();
            if !t.is_empty() && !list_keys.contains(&t) {
                list_keys.push(t);
            }
        }
    }
    let contact_info_str = json!({ "Contact Email": clean_email }).to_string();
    let masked = redact_email_for_log(clean_email);
    for lk in list_keys {
        let params = [
            ("resfmt", "JSON"),
            ("listkey", lk.as_str()),
            ("contactinfo", contact_info_str.as_str()),
        ];
        match http_client
            .post(&endpoint)
            .header("Authorization", format!("Zoho-oauthtoken {}", access_token))
            .form(&params)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
        {
            Ok(resp) => {
                tracing::info!(
                    "🗑️ Zoho Campaigns listunsubscribe HTTP {} for {}",
                    resp.status(),
                    masked
                );
            }
            Err(e) => {
                tracing::warn!(
                    "⚠️ Zoho Campaigns listunsubscribe failed for {}: {}",
                    masked,
                    e
                );
            }
        }
    }
}

/// Derives Routa T3 gateway base URL from `ROUTA_ENGINE_URL` (e.g. `http://127.0.0.1:3211/api/v1/t3/execute` -> `http://127.0.0.1:3211`).
fn resolve_routa_t3_base_url() -> String {
    let raw = std::env::var("ROUTA_ENGINE_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:3211/api/v1/t3/execute".to_string());
    let trimmed = raw.trim().trim_end_matches('/');
    if let Some(idx) = trimmed.find("/api/v1/t3") {
        trimmed[..idx].to_string()
    } else {
        trimmed.to_string()
    }
}

/// Best-effort purge of non-ephemeral user task rows in `routa-engine/t3_gateway.db`.
async fn purge_routa_t3_user_tasks(
    http_client: &reqwest::Client,
    internal_token: &str,
    identifiers: &[String],
) {
    let base = resolve_routa_t3_base_url();
    let mut seen = std::collections::HashSet::new();
    for ident in identifiers {
        let clean = ident.trim();
        if clean.is_empty() || !seen.insert(clean.to_ascii_lowercase()) {
            continue;
        }
        let encoded: String = clean
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
                    (b as char).to_string()
                } else {
                    format!("%{:02X}", b)
                }
            })
            .collect();
        let url = format!("{}/api/v1/t3/users/{}", base, encoded);
        let _ = http_client
            .delete(&url)
            .header("X-Internal-Token", internal_token)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await;
    }
}

#[derive(serde::Deserialize)]
struct BetaSignupRequest {
    kind: String,
    email: String,
    nickname: String,
    first_name: Option<String>,
    last_name: Option<String>,
    github: Option<String>,
    experience: Option<String>,
    interests: Option<String>,
    agree_to_terms: Option<bool>,
    /// Honeypot: real users leave this empty.
    website: Option<String>,
}

const BETA_SIGNUP_RATE_WINDOW_SECS: u64 = 600;
const BETA_SIGNUP_MAX_PER_IP: usize = 5;
const BETA_SIGNUP_MAX_PER_EMAIL: usize = 3;

fn extract_client_ip(headers: &HeaderMap) -> String {
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first) = xff.split(',').next().map(str::trim).filter(|s| !s.is_empty()) {
            return first.to_string();
        }
    }
    if let Some(xri) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        let trimmed = xri.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    "unknown".to_string()
}

fn check_sliding_window_limit(
    buckets: &mut std::collections::HashMap<String, Vec<std::time::Instant>>,
    key: &str,
    max_requests: usize,
    window: std::time::Duration,
    now: std::time::Instant,
) -> Result<(), u64> {
    if buckets.len() > 10_000 {
        buckets.retain(|_, hits| {
            hits.retain(|t| now.saturating_duration_since(*t) < window);
            !hits.is_empty()
        });
    }
    let entry = buckets.entry(key.to_string()).or_default();
    entry.retain(|t| now.saturating_duration_since(*t) < window);
    if entry.len() >= max_requests {
        let retry_after = entry
            .first()
            .map(|oldest| {
                let elapsed = now.saturating_duration_since(*oldest);
                window.saturating_sub(elapsed).as_secs().max(1)
            })
            .unwrap_or(window.as_secs());
        return Err(retry_after);
    }
    entry.push(now);
    Ok(())
}

/// Public (unauthenticated) open/closed beta waitlist signup — strictly ML-KEM-768 post-quantum encrypted.
async fn beta_signup_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(raw_body): Json<serde_json::Value>,
) -> impl IntoResponse {
    let fallback_sid = extract_mlkem_header_session(&headers);
    let (p, session_key) = match decrypt_mlkem_required::<BetaSignupRequest>(&state, &raw_body, fallback_sid).await {
        Ok(v) => v,
        Err((status, msg)) => return (status, Json(json!({ "error": msg }))).into_response(),
    };

    let enc_err = |status: StatusCode, body: serde_json::Value| {
        (status, Json(format_mlkem_response_with_key(body, &session_key))).into_response()
    };
    let bad = |m: &str| enc_err(StatusCode::BAD_REQUEST, json!({ "error": m }));

    // Bots filling the honeypot get a silent success.
    if p.website.as_deref().map(|w| !w.trim().is_empty()).unwrap_or(false) {
        return (StatusCode::OK, Json(format_mlkem_response_with_key(json!({ "ok": true }), &session_key))).into_response();
    }

    // Per-IP and per-email sliding-window rate limiting
    let client_ip = extract_client_ip(&headers);
    let email_key = format!("email:{}", p.email.trim().to_ascii_lowercase());
    let ip_key = format!("ip:{}", client_ip);
    {
        let mut limiter = state.beta_signup_limiter.lock().await;
        let now = std::time::Instant::now();
        let window = std::time::Duration::from_secs(BETA_SIGNUP_RATE_WINDOW_SECS);
        if let Err(retry_after) = check_sliding_window_limit(&mut limiter, &ip_key, BETA_SIGNUP_MAX_PER_IP, window, now) {
            tracing::warn!("🚦 Rate limit exceeded on /api/public/beta-signup for IP {}", client_ip);
            return enc_err(
                StatusCode::TOO_MANY_REQUESTS,
                json!({
                    "error": "Too many signup attempts. Please try again later.",
                    "retry_after_seconds": retry_after
                }),
            );
        }
        if !p.email.trim().is_empty() {
            if let Err(retry_after) = check_sliding_window_limit(&mut limiter, &email_key, BETA_SIGNUP_MAX_PER_EMAIL, window, now) {
                tracing::warn!("🚦 Email rate limit exceeded on /api/public/beta-signup");
                return enc_err(
                    StatusCode::TOO_MANY_REQUESTS,
                    json!({
                        "error": "Too many signup attempts for this email. Please try again later.",
                        "retry_after_seconds": retry_after
                    }),
                );
            }
        }
    }
    let kind = p.kind.trim().to_lowercase();
    if kind != "open" && kind != "closed" {
        return bad("Invalid signup type.");
    }
    let email = p.email.trim().to_string();
    let nickname = p.nickname.trim().to_string();
    if email.len() > 320 || !email.contains('@') || email.starts_with('@') || email.ends_with('@') || email.contains(' ') {
        return bad("Please enter a valid email address.");
    }
    if nickname.is_empty() || nickname.len() > 200 {
        return bad("Please enter a name.");
    }
    let clip = |o: &Option<String>, n: usize| -> Option<String> {
        o.as_ref().map(|v| v.trim().chars().take(n).collect::<String>()).filter(|v| !v.is_empty())
    };
    let is_closed = kind == "closed";
    let (first, last) = (clip(&p.first_name, 200), clip(&p.last_name, 200));
    if is_closed && (first.is_none() || last.is_none()) {
        return bad("First and last name are required.");
    }
    if is_closed && !p.agree_to_terms.unwrap_or(false) {
        return bad("You must agree to the terms to apply.");
    }
    let pg = match state.pg_pool.as_ref() {
        Some(p) => p,
        None => {
            return enc_err(
                StatusCode::SERVICE_UNAVAILABLE,
                json!({ "error": "Signups are temporarily unavailable." }),
            );
        }
    };
    let client = match pg.get().await {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("beta_signup db conn failed: {}", e);
            return enc_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({ "error": "Could not save your signup. Please try again." }),
            );
        }
    };
    let id = Uuid::new_v4().to_string();
    let agreed = p.agree_to_terms.unwrap_or(false);
    let (github, experience, interests) = (clip(&p.github, 500), clip(&p.experience, 100), clip(&p.interests, 4000));
    // Re-submitting the same email updates the existing entry instead of failing.
    if let Err(e) = client
        .execute(
            "INSERT INTO beta_waitlist (id, kind, email, nickname, first_name, last_name, github, experience, interests, agreed_to_terms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
             ON CONFLICT (kind, LOWER(email)) DO UPDATE SET
               nickname = EXCLUDED.nickname, first_name = EXCLUDED.first_name, last_name = EXCLUDED.last_name,
               github = EXCLUDED.github, experience = EXCLUDED.experience, interests = EXCLUDED.interests,
               agreed_to_terms = EXCLUDED.agreed_to_terms, updated_at = NOW(), zoho_sync_status = 'pending'",
            &[&id, &kind, &email, &nickname, &first, &last, &github, &experience, &interests, &agreed],
        )
        .await
    {
        tracing::error!("beta_signup insert failed: {}", e);
        return enc_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": "Could not save your signup. Please try again." }),
        );
    }
    tracing::info!("📝 Beta waitlist signup saved: kind={} email={}", kind, redact_email_for_log(&email));

    let http_c = state.http_client.clone();
    let pg_c = state.pg_pool.clone();
    let email_c = email.clone();
    let first_c = first.clone();
    let last_c = last.clone();
    let kind_c = kind.clone();

    tokio::spawn(async move {
        let list_key = match kind_c.as_str() {
            "closed" => std::env::var("ZOHO_LIST_CLOSED").ok(),
            _ => std::env::var("ZOHO_LIST_OPEN").ok(),
        };
        let masked_c = redact_email_for_log(&email_c);
        match sync_contact_to_zoho_campaigns(&http_c, &email_c, first_c.as_deref(), last_c.as_deref(), list_key.as_deref()).await {
            Ok(_) => {
                tracing::info!("✅ Zoho Campaigns sync succeeded for beta waitlist {}", masked_c);
                if let Some(pg) = pg_c {
                    if let Ok(client) = pg.get().await {
                        let _ = client.execute(
                            "UPDATE beta_waitlist SET zoho_sync_status = 'synced', updated_at = NOW() WHERE kind = $1 AND LOWER(email) = LOWER($2)",
                            &[&kind_c, &email_c],
                        ).await;
                    }
                }
            }
            Err(e) => {
                tracing::error!("❌ Zoho Campaigns sync failed for beta waitlist {}: {}", masked_c, e);
                if let Some(pg) = pg_c {
                    if let Ok(client) = pg.get().await {
                        let _ = client.execute(
                            "UPDATE beta_waitlist SET zoho_sync_status = 'failed', updated_at = NOW() WHERE kind = $1 AND LOWER(email) = LOWER($2)",
                            &[&kind_c, &email_c],
                        ).await;
                    }
                }
            }
        }
    });

    (StatusCode::OK, Json(format_mlkem_response_with_key(json!({ "ok": true }), &session_key))).into_response()
}

async fn register_handler(
    State(state): State<AppState>,
    Json(raw_body): Json<serde_json::Value>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let (payload, session_key) = match decrypt_mlkem_required::<RegisterRequest>(&state, &raw_body, None).await {
        Ok(p) => p,
        Err((status, e)) => return Err((status, Json(json!({ "error": e })))),
    };

    if let Err(msg) = validate_registration_consent(
        payload.age_confirmed,
        payload.accepted_privacy_policy,
        payload.accepted_terms,
    ) {
        let enc_err = format_mlkem_response_with_key(json!({ "error": msg }), &session_key);
        return Err((StatusCode::BAD_REQUEST, Json(enc_err)));
    }

    if let Err(msg) = validate_password_strength(&payload.password) {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))));
    }

    let password_hash = bcrypt::hash(&payload.password, bcrypt::DEFAULT_COST).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Hashing failed: {}", e) })),
        )
    })?;

    let user_id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().timestamp();
    let is_verified_val = if state.enable_verification_email { 0 } else { 1 };

    let resp_val: serde_json::Value = if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Db connection failed: {}", e) }))))?;

        if state.beta_invitation_only {
            let code_input = payload.invitation_code.as_deref().unwrap_or("").trim();
            if code_input.is_empty() {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(json!({ "error": "Beta registration is invitation-only. Please enter a valid invitation code." })),
                ));
            }

            let code_row = client.query_opt(
                "SELECT id, is_used FROM beta_invitations WHERE UPPER(code) = UPPER($1)",
                &[&code_input],
            ).await.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;

            match code_row {
                Some(r) => {
                    let is_used: bool = r.get(1);
                    if is_used {
                        return Err((
                            StatusCode::FORBIDDEN,
                            Json(json!({ "error": "This invitation code has already been used." })),
                        ));
                    }
                }
                None => {
                    return Err((
                        StatusCode::FORBIDDEN,
                        Json(json!({ "error": "Invalid invitation code." })),
                    ));
                }
            }
        }

        let now_time = chrono::Utc::now();
        let is_verified_bool = !state.enable_verification_email;
        let is_admin_val = state.admin_emails.contains(&payload.email.to_lowercase()) || state.admin_usernames.contains(&payload.username.to_lowercase());
        let role_val = if is_admin_val { "admin".to_string() } else { "user".to_string() };
        let res = client.execute(
            "INSERT INTO users (id, username, email, password_hash, full_name, created_at, is_verified, role, is_admin, last_active_at, inactivity_warning_level) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
            &[&user_id, &payload.username, &payload.email, &password_hash, &payload.full_name, &now_time, &is_verified_bool, &role_val, &is_admin_val, &now_time, &0i32],
        ).await;

        if let Err(e) = res {
            return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": format!("Registration failed: {}", e) }))));
        }

        if state.beta_invitation_only {
            let code_input = payload.invitation_code.as_deref().unwrap_or("").trim();
            let _ = client.execute(
                "UPDATE beta_invitations SET is_used = TRUE, used_by_user_id = $1, used_at = $2 WHERE UPPER(code) = UPPER($3)",
                &[&user_id, &now_time, &code_input],
            ).await;
            tracing::info!("🔑 Invitation code '{}' redeemed by user {}", code_input, user_id);
        }

        let _ = client.execute(
            "INSERT INTO billing_balances (user_id, balance, currency, updated_at) VALUES ($1, $2, $3, $4)",
            &[&user_id, &100.0f64, &"HIVE", &now_time],
        ).await;

        let tx_id = Uuid::new_v4().to_string();
        let _ = client.execute(
            "INSERT INTO billing_transactions (id, user_id, amount, transaction_type, description, created_at) VALUES ($1, $2, $3, $4, $5, $6)",
            &[&tx_id, &user_id, &100.0f64, &"TOPUP", &"Welcome bonus credits", &now_time],
        ).await;

        let user = UserPublic {
            id: user_id.clone(),
            username: payload.username.clone(),
            email: payload.email.clone(),
            full_name: payload.full_name.clone(),
            avatar_url: None,
            bio: None,
            created_at: now_time.timestamp(),
            updated_at: None,
            is_verified: is_verified_bool,
            role: role_val,
            is_admin: is_admin_val,
            last_active_at: Some(now_time.timestamp()),
            inactivity_warning_level: 0,
        };

        let http_reg = state.http_client.clone();
        let reg_email = payload.email.clone();
        let reg_name = payload.full_name.clone();
        tokio::spawn(async move {
            let (first, last) = split_full_name(&reg_name);
            let masked_reg = redact_email_for_log(&reg_email);
            match sync_contact_to_zoho_campaigns(&http_reg, &reg_email, first.as_deref(), last.as_deref(), None).await {
                Ok(_) => tracing::info!("✅ Zoho Campaigns sync succeeded for registered user {}", masked_reg),
                Err(e) => tracing::warn!("⚠️ Zoho Campaigns sync error for registered user {}: {}", masked_reg, e),
            }
        });

        if state.enable_verification_email {
            let token = Uuid::new_v4().to_string();
            let expires_at_time = now_time + chrono::Duration::hours(24);
            let _ = client.execute(
                "INSERT INTO email_verifications (token, user_id, email, expires_at, created_at) VALUES ($1, $2, $3, $4, $5)",
                &[&token, &user_id, &payload.email, &expires_at_time, &now_time],
            ).await;

            let base_url = if !state.development {
                "https://www.nefertitiai.com".to_string()
            } else {
                state.hive_base_url.clone()
            };
            let verification_link = format!("{}/api/auth/verify-email?token={}", base_url.trim_end_matches('/'), token);
            let _ = send_verification_email(&payload.email, &verification_link, &state.aws_region, &state.aws_ses_from_email, &state.http_client).await;

            json!({
                "message": "Registration successful. Please check your email to verify your account.",
                "verification_required": true,
                "verification_link": verification_link,
                "user": user
            })
        } else {
            json!(user)
        }
    } else {
        let sqlite_pool = state.db.as_ref().ok_or_else(|| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "No database pool" }))))?;
        let conn = sqlite_pool.get().map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("Db connection failed: {}", e) })),
            )
        })?;

        let is_admin_val = state.admin_emails.contains(&payload.email.to_lowercase()) || state.admin_usernames.contains(&payload.username.to_lowercase());
        let role_val = if is_admin_val { "admin".to_string() } else { "user".to_string() };

        let res = conn.execute(
            "INSERT INTO users (id, username, email, password_hash, full_name, created_at, is_verified, role, is_admin, last_active_at, inactivity_warning_level) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            (
                &user_id,
                &payload.username,
                &payload.email,
                &password_hash,
                &payload.full_name,
                now,
                is_verified_val,
                &role_val,
                if is_admin_val { 1 } else { 0 },
                now,
                0i32,
            ),
        );

        if let Err(e) = res {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Registration failed: {}", e) })),
            ));
        }

        let _ = conn.execute(
            "INSERT INTO billing_balances (user_id, balance, currency, updated_at) VALUES (?, ?, ?, ?)",
            (&user_id, 100.0, "HIVE", now),
        );

        let tx_id = Uuid::new_v4().to_string();
        let _ = conn.execute(
            "INSERT INTO billing_transactions (id, user_id, amount, transaction_type, description, created_at) VALUES (?, ?, ?, ?, ?, ?)",
            (&tx_id, &user_id, 100.0, "TOPUP", "Welcome bonus credits", now),
        );

        let user = UserPublic {
            id: user_id.clone(),
            username: payload.username.clone(),
            email: payload.email.clone(),
            full_name: payload.full_name.clone(),
            avatar_url: None,
            bio: None,
            created_at: now,
            updated_at: None,
            is_verified: is_verified_val != 0,
            role: role_val,
            is_admin: is_admin_val,
            last_active_at: Some(now),
            inactivity_warning_level: 0,
        };

        if state.enable_verification_email {
            let token = Uuid::new_v4().to_string();
            let expires_at = now + 86400; // 24 hours

            let _ = conn.execute(
                "INSERT INTO email_verifications (token, user_id, email, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
                (&token, &user_id, &payload.email, expires_at, now),
            );

            let base_url = if !state.development {
                "https://www.nefertitiai.com".to_string()
            } else {
                state.hive_base_url.clone()
            };
            let verification_link = format!("{}/api/auth/verify-email?token={}", base_url.trim_end_matches('/'), token);

            let _ = send_verification_email(
                &payload.email,
                &verification_link,
                &state.aws_region,
                &state.aws_ses_from_email,
                &state.http_client,
            ).await;

            json!({
                "message": "Registration successful. Please check your email to verify your account.",
                "verification_required": true,
                "verification_link": verification_link,
                "user": user
            })
        } else {
            json!(user)
        }
    };

    let final_resp = format_mlkem_response_with_key(resp_val, &session_key);
    Ok((StatusCode::CREATED, Json(final_resp)))
}

async fn login_handler(
    State(state): State<AppState>,
    Json(raw_body): Json<serde_json::Value>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let (payload, session_key) = match decrypt_mlkem_required::<LoginRequest>(&state, &raw_body, None).await {
        Ok(p) => p,
        Err((status, e)) => return Err((status, Json(json!({ "error": e })))),
    };

    let (token, user) = if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Db connection failed: {}", e) }))))?;
        let row_opt = client.query_opt(
            "SELECT id, username, email, password_hash, full_name, avatar_url, bio, extract(epoch from created_at)::bigint, extract(epoch from updated_at)::bigint, is_verified, role, is_admin, extract(epoch from last_active_at)::bigint, inactivity_warning_level FROM users WHERE username = $1",
            &[&payload.username],
        ).await.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Query failed: {}", e) }))))?;

        let row = match row_opt {
            Some(r) => r,
            None => return Err((StatusCode::UNAUTHORIZED, Json(json!({ "error": "Invalid username or password" })))),
        };

        let u_id: String = row.get(0);
        let u_name: String = row.get(1);
        let u_email: String = row.get(2);
        let pwd_hash: String = row.get(3);
        let full_name: Option<String> = row.get(4);
        let avatar_url: Option<String> = row.get(5);
        let bio: Option<String> = row.get(6);
        let created_at: i64 = row.get(7);
        let updated_at: Option<i64> = row.get(8);
        let is_verified: bool = row.get(9);
        let role: String = row.get(10);
        let is_admin: bool = row.get(11);
        let last_active_opt: Option<i64> = row.get(12);
        let _inactivity_warning_level: i32 = row.get(13);

        if !bcrypt::verify(&payload.password, &pwd_hash).unwrap_or(false) {
            return Err((StatusCode::UNAUTHORIZED, Json(json!({ "error": "Invalid username or password" }))));
        }

        if state.enable_verification_email && !is_verified {
            return Err((StatusCode::FORBIDDEN, Json(json!({ "error": "Email not verified. Please check your email before logging in." }))));
        }

        let is_admin_effective = is_admin || state.admin_emails.contains(&u_email.to_lowercase()) || state.admin_usernames.contains(&u_name.to_lowercase());
        let role_effective = if is_admin_effective { "admin".to_string() } else { role };

        let now_epoch = chrono::Utc::now().timestamp();
        let active_ts = last_active_opt.unwrap_or(created_at);
        let idle_secs = (now_epoch - active_ts).max(0);
        let idle_days = idle_secs / 86400;

        // If inactive >= 180 days, purge account
        if idle_days >= 180 && !is_admin_effective {
            let _ = perform_delete_account(&state, &u_id).await;
            return Err((StatusCode::UNAUTHORIZED, Json(json!({ "error": "This account has been permanently deleted due to exceeding 180 days of inactivity." }))));
        }

        // User managed to login < 180 days: refresh idle time and reset warning level!
        let _ = client.execute(
            "UPDATE users SET last_active_at = NOW(), inactivity_warning_level = 0, is_admin = $1, role = $2 WHERE id = $3",
            &[&is_admin_effective, &role_effective, &u_id],
        ).await;

        let claims = Claims {
            sub: u_id.clone(),
            exp: (chrono::Utc::now() + chrono::Duration::hours(24)).timestamp() as usize,
        };

        let token = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(state.jwt_secret.as_bytes()),
        ).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Token generation failed: {}", e) }))))?;

        let user = UserPublic {
            id: u_id,
            username: u_name,
            email: u_email,
            full_name,
            avatar_url,
            bio,
            created_at,
            updated_at,
            is_verified,
            role: role_effective,
            is_admin: is_admin_effective,
            last_active_at: Some(now_epoch),
            inactivity_warning_level: 0,
        };

        (token, user)
    } else {
        let sqlite_pool = state.db.as_ref().ok_or_else(|| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "No database pool" }))))?;
        let now_epoch = chrono::Utc::now().timestamp();
        let (user_row, is_expired_idle, expired_uid, is_admin_effective, role_effective) = {
            let conn = sqlite_pool.get().map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("Db connection failed: {}", e) })),
                )
            })?;

            let u_row = {
                let mut stmt = conn
                    .prepare("SELECT id, username, email, password_hash, full_name, avatar_url, bio, created_at, updated_at, is_verified, role, is_admin, last_active_at, inactivity_warning_level FROM users WHERE username = ?")
                    .map_err(|e| {
                        (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(json!({ "error": format!("Statement prep failed: {}", e) })),
                        )
                    })?;

                stmt.query_row([&payload.username], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, i64>(7)?,
                        row.get::<_, Option<i64>>(8)?,
                        row.get::<_, i64>(9).unwrap_or(1),
                        row.get::<_, String>(10).unwrap_or_else(|_| "user".to_string()),
                        row.get::<_, i64>(11).unwrap_or(0) != 0,
                        row.get::<_, Option<i64>>(12).unwrap_or(None),
                        row.get::<_, i32>(13).unwrap_or(0),
                    ))
                })
                .map_err(|_| {
                    (
                        StatusCode::UNAUTHORIZED,
                        Json(json!({ "error": "Invalid username or password" })),
                    )
                })?
            };

            if !bcrypt::verify(&payload.password, &u_row.3).unwrap_or(false) {
                return Err((
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "error": "Invalid username or password" })),
                ));
            }

            if state.enable_verification_email && u_row.9 == 0 {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(json!({ "error": "Email not verified. Please check your email and click the verification link before logging in." })),
                ));
            }

            let is_admin_eff = u_row.11 || state.admin_emails.contains(&u_row.2.to_lowercase()) || state.admin_usernames.contains(&u_row.1.to_lowercase());
            let role_eff = if is_admin_eff { "admin".to_string() } else { u_row.10.clone() };
            let active_ts = u_row.12.unwrap_or(u_row.7);
            let idle_secs = (now_epoch - active_ts).max(0);
            let idle_days = idle_secs / 86400;

            let uid_clone = u_row.0.clone();
            if idle_days >= 180 && !is_admin_eff {
                (u_row, true, Some(uid_clone), is_admin_eff, role_eff)
            } else {
                let _ = conn.execute(
                    "UPDATE users SET last_active_at = ?, inactivity_warning_level = 0, is_admin = ?, role = ? WHERE id = ?",
                    (now_epoch, if is_admin_eff { 1 } else { 0 }, &role_eff, &u_row.0),
                );
                (u_row, false, None, is_admin_eff, role_eff)
            }
        };

        if is_expired_idle {
            if let Some(uid) = expired_uid {
                let _ = perform_delete_account(&state, &uid).await;
            }
            return Err((StatusCode::UNAUTHORIZED, Json(json!({ "error": "This account has been permanently deleted due to exceeding 180 days of inactivity." }))));
        }

        let claims = Claims {
            sub: user_row.0.clone(),
            exp: (chrono::Utc::now() + chrono::Duration::hours(24)).timestamp() as usize,
        };

        let token = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(state.jwt_secret.as_bytes()),
        )
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("Token generation failed: {}", e) })),
            )
        })?;

        let user = UserPublic {
            id: user_row.0,
            username: user_row.1,
            email: user_row.2,
            full_name: user_row.4,
            avatar_url: user_row.5,
            bio: user_row.6,
            created_at: user_row.7,
            updated_at: user_row.8,
            is_verified: user_row.9 != 0,
            role: role_effective,
            is_admin: is_admin_effective,
            last_active_at: Some(now_epoch),
            inactivity_warning_level: 0,
        };

        (token, user)
    };

    let resp_val = json!({ "token": token, "user": user });
    let final_resp = format_mlkem_response_with_key(resp_val, &session_key);
    Ok((StatusCode::OK, Json(final_resp)))
}

#[derive(Debug, Deserialize)]
pub struct GoogleAuthRequest {
    pub credential: Option<String>,
    pub code: Option<String>,
    pub invitation_code: Option<String>,
    #[serde(default)]
    pub age_confirmed: bool,
    #[serde(default)]
    pub accepted_privacy_policy: bool,
    #[serde(default)]
    pub accepted_terms: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct GoogleTokenInfo {
    pub sub: Option<String>,
    pub email: Option<String>,
    pub name: Option<String>,
    pub picture: Option<String>,
    pub email_verified: Option<serde_json::Value>,
}

async fn google_auth_config_handler(
    State(state): State<AppState>,
) -> impl IntoResponse {
    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?response_type=code&client_id={}&redirect_uri={}&scope=openid%20email%20profile",
        state.google_client_id,
        state.google_redirect_uri
    );
    Json(json!({
        "google_client_id": state.google_client_id,
        "google_redirect_uri": state.google_redirect_uri,
        "google_auth_url": auth_url,
    }))
}

async fn google_auth_handler(
    State(state): State<AppState>,
    Json(raw_body): Json<serde_json::Value>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let (payload, session_key) = match decrypt_mlkem_required::<GoogleAuthRequest>(&state, &raw_body, None).await {
        Ok(p) => p,
        Err((status, e)) => return Err((status, Json(json!({ "error": e })))),
    };
    let mut g_info_opt: Option<GoogleTokenInfo> = None;

    if let Some(credential) = &payload.credential {
        let tokeninfo_url = format!("https://oauth2.googleapis.com/tokeninfo?id_token={}", credential);
        if let Ok(resp) = state.http_client.get(&tokeninfo_url).send().await {
            if resp.status().is_success() {
                if let Ok(info) = resp.json::<GoogleTokenInfo>().await {
                    g_info_opt = Some(info);
                }
            }
        }
    }

    if g_info_opt.is_none() {
        if let Some(code) = &payload.code {
            let params = [
                ("code", code.as_str()),
                ("client_id", state.google_client_id.as_str()),
                ("client_secret", state.google_client_secret.as_str()),
                ("redirect_uri", state.google_redirect_uri.as_str()),
                ("grant_type", "authorization_code"),
            ];
            if let Ok(resp) = state.http_client.post("https://oauth2.googleapis.com/token").form(&params).send().await {
                if resp.status().is_success() {
                    if let Ok(token_resp) = resp.json::<serde_json::Value>().await {
                        if let Some(id_token) = token_resp.get("id_token").and_then(|v| v.as_str()) {
                            let tokeninfo_url = format!("https://oauth2.googleapis.com/tokeninfo?id_token={}", id_token);
                            if let Ok(info_resp) = state.http_client.get(&tokeninfo_url).send().await {
                                if info_resp.status().is_success() {
                                    if let Ok(info) = info_resp.json::<GoogleTokenInfo>().await {
                                        g_info_opt = Some(info);
                                    }
                                }
                            }
                        } else if let Some(access_token) = token_resp.get("access_token").and_then(|v| v.as_str()) {
                            let userinfo_url = format!("https://www.googleapis.com/oauth2/v3/userinfo?access_token={}", access_token);
                            if let Ok(info_resp) = state.http_client.get(&userinfo_url).send().await {
                                if info_resp.status().is_success() {
                                    if let Ok(info) = info_resp.json::<GoogleTokenInfo>().await {
                                        g_info_opt = Some(info);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let g_info = g_info_opt.ok_or_else(|| {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Invalid Google credential or authorization code" })),
        )
    })?;

    let g_email = g_info.email.ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Google profile missing email" })),
        )
    })?;

    let g_name = g_info.name;
    let g_picture = g_info.picture;
    let now = chrono::Utc::now().timestamp();

    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;
        let row_opt = client.query_opt(
            "SELECT id, username, email, full_name, avatar_url, bio, extract(epoch from created_at)::bigint, extract(epoch from updated_at)::bigint, is_verified, role, is_admin, extract(epoch from last_active_at)::bigint, inactivity_warning_level FROM users WHERE email = $1",
            &[&g_email],
        ).await.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;

        let user = if let Some(r) = row_opt {
            let u_id: String = r.get(0);
            let u_name: String = r.get(1);
            let u_email: String = r.get(2);
            let full_name: Option<String> = r.get::<_, Option<String>>(3).or(g_name.clone());
            let avatar_url: Option<String> = r.get::<_, Option<String>>(4).or(g_picture.clone());
            let bio: Option<String> = r.get(5);
            let created_at: i64 = r.get(6);
            let role: String = r.get(9);
            let is_admin: bool = r.get(10);
            let last_active_opt: Option<i64> = r.get(11);
            let _warning_level: i32 = r.get(12);

            let is_admin_effective = is_admin || state.admin_emails.contains(&u_email.to_lowercase()) || state.admin_usernames.contains(&u_name.to_lowercase());
            let role_effective = if is_admin_effective { "admin".to_string() } else { role };

            let active_ts = last_active_opt.unwrap_or(created_at);
            let idle_secs = (now - active_ts).max(0);
            let idle_days = idle_secs / 86400;

            if idle_days >= 180 && !is_admin_effective {
                let _ = perform_delete_account(&state, &u_id).await;
                return Err((StatusCode::UNAUTHORIZED, Json(json!({ "error": "This account has been permanently deleted due to exceeding 180 days of inactivity." }))));
            }

            let _ = client.execute(
                "UPDATE users SET is_verified = TRUE, avatar_url = COALESCE(avatar_url, $1), last_active_at = NOW(), inactivity_warning_level = 0, is_admin = $2, role = $3 WHERE id = $4",
                &[&g_picture, &is_admin_effective, &role_effective, &u_id],
            ).await;

            UserPublic {
                id: u_id,
                username: u_name,
                email: u_email,
                full_name,
                avatar_url,
                bio,
                created_at,
                updated_at: Some(now),
                is_verified: true,
                role: role_effective,
                is_admin: is_admin_effective,
                last_active_at: Some(now),
                inactivity_warning_level: 0,
            }
        } else {
            let consent_result = validate_registration_consent(
                payload.age_confirmed,
                payload.accepted_privacy_policy,
                payload.accepted_terms,
            );

            if state.beta_invitation_only {
                let code_input = payload.invitation_code.as_deref().unwrap_or("").trim();
                if code_input.is_empty() {
                    return Err((
                        StatusCode::FORBIDDEN,
                        Json(json!({
                            "error": "invitation_required",
                            "consent_required": consent_result.is_err(),
                            "message": "Beta registration is invitation-only. Please provide a valid invitation code to complete Google signup."
                        })),
                    ));
                }

                let code_row = client.query_opt(
                    "SELECT id, is_used FROM beta_invitations WHERE UPPER(code) = UPPER($1)",
                    &[&code_input],
                ).await.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;

                match code_row {
                    Some(cr) => {
                        let is_used: bool = cr.get(1);
                        if is_used {
                            return Err((
                                StatusCode::FORBIDDEN,
                                Json(json!({ "error": "This invitation code has already been used." })),
                            ));
                        }
                    }
                    None => {
                        return Err((
                            StatusCode::FORBIDDEN,
                            Json(json!({ "error": "Invalid invitation code." })),
                        ));
                    }
                }
            }

            if let Err(msg) = consent_result {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(json!({
                        "error": "consent_required",
                        "message": msg
                    })),
                ));
            }

            let u_id = Uuid::new_v4().to_string();
            let base_username = g_email.split('@').next().unwrap_or("user");
            let username = format!("{}_g{}", base_username, &u_id[..4]);
            let pwd_hash = bcrypt::hash(Uuid::new_v4().to_string(), 4).unwrap_or_default();
            let is_admin_val = state.admin_emails.contains(&g_email.to_lowercase()) || state.admin_usernames.contains(&username.to_lowercase());
            let role_val = if is_admin_val { "admin".to_string() } else { "user".to_string() };

            client.execute(
                "INSERT INTO users (id, username, email, password_hash, full_name, avatar_url, is_verified, created_at, role, is_admin, last_active_at, inactivity_warning_level) VALUES ($1, $2, $3, $4, $5, $6, TRUE, TO_TIMESTAMP($7), $8, $9, TO_TIMESTAMP($7), 0)",
                &[&u_id, &username, &g_email, &pwd_hash, &g_name, &g_picture, &(now as f64), &role_val, &is_admin_val],
            ).await.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;

            let http_g = state.http_client.clone();
            let google_email = g_email.clone();
            let google_name = g_name.clone();
            tokio::spawn(async move {
                let (first, last) = split_full_name(&google_name);
                let masked_g = redact_email_for_log(&google_email);
                match sync_contact_to_zoho_campaigns(&http_g, &google_email, first.as_deref(), last.as_deref(), None).await {
                    Ok(_) => tracing::info!("✅ Zoho Campaigns sync succeeded for new Google user {}", masked_g),
                    Err(e) => tracing::warn!("⚠️ Zoho Campaigns sync error for new Google user {}: {}", masked_g, e),
                }
            });

            if state.beta_invitation_only {
                let code_input = payload.invitation_code.as_deref().unwrap_or("").trim();
                let now_time = chrono::Utc::now();
                let _ = client.execute(
                    "UPDATE beta_invitations SET is_used = TRUE, used_by_user_id = $1, used_at = $2 WHERE UPPER(code) = UPPER($3)",
                    &[&u_id, &now_time, &code_input],
                ).await;
                tracing::info!("🔑 Invitation code '{}' redeemed by Google user {}", code_input, u_id);
            }

            let tx_id = Uuid::new_v4().to_string();
            let _ = client.execute(
                "INSERT INTO billing_balances (user_id, balance, updated_at) VALUES ($1, $2, TO_TIMESTAMP($3)) ON CONFLICT (user_id) DO NOTHING",
                &[&u_id, &100.0f64, &(now as f64)],
            ).await;
            let _ = client.execute(
                "INSERT INTO billing_transactions (id, user_id, amount, transaction_type, description, created_at) VALUES ($1, $2, $3, $4, $5, TO_TIMESTAMP($6))",
                &[&tx_id, &u_id, &100.0f64, &"TOPUP", &"Welcome bonus credits (Google SSO)", &(now as f64)],
            ).await;

            UserPublic {
                id: u_id,
                username,
                email: g_email,
                full_name: g_name,
                avatar_url: g_picture,
                bio: None,
                created_at: now,
                updated_at: None,
                is_verified: true,
                role: role_val,
                is_admin: is_admin_val,
                last_active_at: Some(now),
                inactivity_warning_level: 0,
            }
        };

        let claims = Claims {
            sub: user.id.clone(),
            exp: (chrono::Utc::now() + chrono::Duration::hours(24)).timestamp() as usize,
        };
        let token = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(state.jwt_secret.as_bytes()),
        ).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Token generation failed: {}", e) }))))?;

        return Ok(Json(json!({ "token": token, "user": user })));
    }

    let (user_opt, is_expired_idle, expired_uid) = {
        let sqlite_pool = state.db.as_ref().ok_or_else(|| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "No database pool" }))))?;
        let conn = sqlite_pool.get().map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;

        let user_res = {
            let mut stmt = conn.prepare("SELECT id, username, email, full_name, avatar_url, bio, created_at, role, is_admin, last_active_at, inactivity_warning_level FROM users WHERE email = ?").map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;
            stmt.query_row([&g_email], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7).unwrap_or_else(|_| "user".to_string()),
                    row.get::<_, i64>(8).unwrap_or(0) != 0,
                    row.get::<_, Option<i64>>(9).unwrap_or(None),
                    row.get::<_, i32>(10).unwrap_or(0),
                ))
            })
        };

        match user_res {
            Ok((u_id, u_name, u_email, full_name, avatar_url, bio, created_at, role, is_admin, last_active_opt, _)) => {
                let is_admin_effective = is_admin || state.admin_emails.contains(&u_email.to_lowercase()) || state.admin_usernames.contains(&u_name.to_lowercase());
                let role_effective = if is_admin_effective { "admin".to_string() } else { role };

                let active_ts = last_active_opt.unwrap_or(created_at);
                let idle_secs = (now - active_ts).max(0);
                let idle_days = idle_secs / 86400;

                if idle_days >= 180 && !is_admin_effective {
                    (None, true, Some(u_id))
                } else {
                    let _ = conn.execute("UPDATE users SET is_verified = 1, avatar_url = COALESCE(avatar_url, ?), last_active_at = ?, inactivity_warning_level = 0, is_admin = ?, role = ? WHERE id = ?", (&g_picture, now, if is_admin_effective { 1 } else { 0 }, &role_effective, &u_id));
                    let u = UserPublic {
                        id: u_id,
                        username: u_name,
                        email: u_email,
                        full_name: full_name.or(g_name),
                        avatar_url: avatar_url.or(g_picture),
                        bio,
                        created_at,
                        updated_at: Some(now),
                        is_verified: true,
                        role: role_effective,
                        is_admin: is_admin_effective,
                        last_active_at: Some(now),
                        inactivity_warning_level: 0,
                    };
                    (Some(u), false, None)
                }
            }
            Err(_) => {
                if let Err(msg) = validate_registration_consent(
                    payload.age_confirmed,
                    payload.accepted_privacy_policy,
                    payload.accepted_terms,
                ) {
                    return Err((
                        StatusCode::FORBIDDEN,
                        Json(json!({
                            "error": "consent_required",
                            "message": msg
                        })),
                    ));
                }

                let u_id = Uuid::new_v4().to_string();
                let base_username = g_email.split('@').next().unwrap_or("user");
                let username = format!("{}_g{}", base_username, &u_id[..4]);
                let pwd_hash = bcrypt::hash(Uuid::new_v4().to_string(), 4).unwrap_or_default();
                let is_admin_val = state.admin_emails.contains(&g_email.to_lowercase()) || state.admin_usernames.contains(&username.to_lowercase());
                let role_val = if is_admin_val { "admin".to_string() } else { "user".to_string() };

                conn.execute(
                    "INSERT INTO users (id, username, email, password_hash, full_name, avatar_url, is_verified, created_at, role, is_admin, last_active_at, inactivity_warning_level) VALUES (?, ?, ?, ?, ?, ?, 1, ?, ?, ?, ?, 0)",
                    (&u_id, &username, &g_email, &pwd_hash, &g_name, &g_picture, now, &role_val, if is_admin_val { 1 } else { 0 }, now),
                ).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;

                let u = UserPublic {
                    id: u_id,
                    username,
                    email: g_email,
                    full_name: g_name,
                    avatar_url: g_picture,
                    bio: None,
                    created_at: now,
                    updated_at: None,
                    is_verified: true,
                    role: role_val,
                    is_admin: is_admin_val,
                    last_active_at: Some(now),
                    inactivity_warning_level: 0,
                };
                (Some(u), false, None)
            }
        }
    };

    if is_expired_idle {
        if let Some(uid) = expired_uid {
            let _ = perform_delete_account(&state, &uid).await;
        }
        return Err((StatusCode::UNAUTHORIZED, Json(json!({ "error": "This account has been permanently deleted due to exceeding 180 days of inactivity." }))));
    }

    let user = user_opt.ok_or_else(|| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "Failed to create or retrieve user" }))))?;

    let claims = Claims {
        sub: user.id.clone(),
        exp: (chrono::Utc::now() + chrono::Duration::hours(24)).timestamp() as usize,
    };
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(state.jwt_secret.as_bytes()),
    ).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Token generation failed: {}", e) }))))?;

    let resp_val = json!({ "token": token, "user": user });
    let final_resp = format_mlkem_response_with_key(resp_val, &session_key);
    Ok(Json(final_resp))
}

async fn get_user_invitation_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;
        let row_opt = client.query_opt(
            "SELECT code, is_used FROM beta_invitations WHERE created_by_user_id = $1 ORDER BY created_at DESC LIMIT 1",
            &[&claims.sub],
        ).await.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;

        if let Some(r) = row_opt {
            let code: String = r.get(0);
            let is_used: bool = r.get(1);
            return Ok(Json(json!({ "code": code, "is_used": is_used, "beta_active": state.beta_invitation_only })));
        }
    }
    Ok(Json(json!({ "code": null, "is_used": false, "beta_active": state.beta_invitation_only })))
}

#[derive(serde::Deserialize, Default)]
struct VerifyQueryParams {
    token: Option<String>,
}

async fn verify_email_handler(
    State(state): State<AppState>,
    Query(params): Query<VerifyQueryParams>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, (StatusCode, AxumResponse)> {
    let token = match params.token {
        Some(t) if !t.is_empty() => t,
        _ => {
            let res = AxumResponse::builder()
                .status(StatusCode::BAD_REQUEST)
                .header("Content-Type", "text/html; charset=utf-8")
                .body(axum::body::Body::from(
                    r##"<!DOCTYPE html>
<html><body style="font-family:sans-serif; background:#0f172a; color:#f8fafc; text-align:center; padding:50px;">
<div style="max-width:500px; margin:0 auto; background:#1e293b; padding:30px; border-radius:12px;">
<h2 style="color:#ef4444;">Verification Failed</h2>
<p>Missing verification token.</p>
</div></body></html>"##,
                ))
                .unwrap();
            return Err((StatusCode::BAD_REQUEST, res));
        }
    };

    if let Some(pg) = &state.pg_pool {
        let client = match pg.get().await {
            Ok(c) => c,
            Err(e) => {
                let res = AxumResponse::builder()
                    .status(StatusCode::INTERNAL_SERVER_ERROR)
                    .body(axum::body::Body::from(format!("Database connection failed: {}", e)))
                    .unwrap();
                return Err((StatusCode::INTERNAL_SERVER_ERROR, res));
            }
        };

        let now_time = chrono::Utc::now();
        let row_opt = match client.query_opt("SELECT user_id, email, expires_at FROM email_verifications WHERE token = $1", &[&token]).await {
            Ok(r) => r,
            Err(e) => {
                let res = AxumResponse::builder()
                    .status(StatusCode::INTERNAL_SERVER_ERROR)
                    .body(axum::body::Body::from(e.to_string()))
                    .unwrap();
                return Err((StatusCode::INTERNAL_SERVER_ERROR, res));
            }
        };

        let (user_id, _email, expires_at): (String, String, chrono::DateTime<chrono::Utc>) = match row_opt {
            Some(r) => (r.get(0), r.get(1), r.get(2)),
            None => {
                let res = AxumResponse::builder()
                    .status(StatusCode::BAD_REQUEST)
                    .header("Content-Type", "text/html; charset=utf-8")
                    .body(axum::body::Body::from(
                        r##"<!DOCTYPE html>
<html><body style="font-family:sans-serif; background:#0f172a; color:#f8fafc; text-align:center; padding:50px;">
<div style="max-width:500px; margin:0 auto; background:#1e293b; padding:30px; border-radius:12px; border:1px solid #334155;">
<h2 style="color:#ef4444; margin-top:0;">Verification Failed</h2>
<p style="color:#cbd5e1; font-size:16px;">This verification link is invalid or has already been used.</p>
</div></body></html>"##,
                    ))
                    .unwrap();
                return Err((StatusCode::BAD_REQUEST, res));
            }
        };

        if now_time > expires_at {
            let _ = client.execute("DELETE FROM email_verifications WHERE token = $1", &[&token]).await;
            let res = AxumResponse::builder()
                .status(StatusCode::BAD_REQUEST)
                .header("Content-Type", "text/html; charset=utf-8")
                .body(axum::body::Body::from(
                    r##"<!DOCTYPE html>
<html><body style="font-family:sans-serif; background:#0f172a; color:#f8fafc; text-align:center; padding:50px;">
<div style="max-width:500px; margin:0 auto; background:#1e293b; padding:30px; border-radius:12px; border:1px solid #334155;">
<h2 style="color:#f59e0b; margin-top:0;">Link Expired</h2>
<p style="color:#cbd5e1; font-size:16px;">This verification link has expired. Please sign up again.</p>
</div></body></html>"##,
                ))
                .unwrap();
            return Err((StatusCode::BAD_REQUEST, res));
        }

        if let Err(e) = client.execute("UPDATE users SET is_verified = TRUE WHERE id = $1", &[&user_id]).await {
            let res = AxumResponse::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .body(axum::body::Body::from(format!("Failed to activate user account: {}", e)))
                .unwrap();
            return Err((StatusCode::INTERNAL_SERVER_ERROR, res));
        }

        let _ = client.execute("DELETE FROM email_verifications WHERE token = $1", &[&token]).await;

        let is_json = headers
            .get("accept")
            .and_then(|h| h.to_str().ok())
            .map(|s| s.contains("application/json"))
            .unwrap_or(false);

        if is_json {
            let res = AxumResponse::builder()
                .status(StatusCode::OK)
                .header("Content-Type", "application/json")
                .body(axum::body::Body::from(json!({ "message": "Email verified successfully", "verified": true }).to_string()))
                .unwrap();
            return Ok((StatusCode::OK, res));
        } else {
            let html_content = r##"<!DOCTYPE html>
<html>
<head>
  <meta charset="utf-8">
  <title>Email Verified - Nefertiti Hive</title>
  <meta name="viewport" content="width=device-width, initial-scale=1">
</head>
<body style="font-family: system-ui, -apple-system, sans-serif; background-color: #0f172a; color: #f8fafc; display: flex; align-items: center; justify-content: center; min-height: 100vh; margin: 0; padding: 20px;">
  <div style="max-width: 480px; width: 100%; background-color: #1e293b; border: 1px solid #334155; border-radius: 24px; padding: 40px; text-align: center; box-shadow: 0 20px 25px -5px rgba(0, 0, 0, 0.5);">
    <div style="width: 64px; height: 64px; background-color: rgba(212, 175, 55, 0.15); border: 1px solid rgba(212, 175, 55, 0.4); border-radius: 50%; display: flex; align-items: center; justify-content: center; margin: 0 auto 24px auto;">
      <svg width="32" height="32" viewBox="0 0 24 24" fill="none" stroke="#d4af37" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
        <path d="M22 11.08V12a10 10 0 1 1-5.93-9.14"></path>
        <polyline points="22 4 12 14.01 9 11.01"></polyline>
      </svg>
    </div>
    <h1 style="color: #d4af37; font-size: 28px; margin: 0 0 12px 0; font-weight: 700;">Email Verified!</h1>
    <p style="color: #94a3b8; font-size: 16px; line-height: 1.5; margin: 0 0 32px 0;">
      Your email address has been successfully verified. Your Nefertiti identity is now fully active.
    </p>
    <a href="/login" style="display: inline-block; width: 100%; background-color: #d4af37; color: #0f172a; font-weight: 600; padding: 14px 0; border-radius: 12px; text-decoration: none; font-size: 16px; box-shadow: 0 10px 15px -3px rgba(212, 175, 55, 0.3);">
      Proceed to Sign In
    </a>
  </div>
</body>
</html>"##;
            let res = AxumResponse::builder()
                .status(StatusCode::OK)
                .header("Content-Type", "text/html; charset=utf-8")
                .body(axum::body::Body::from(html_content))
                .unwrap();
            return Ok((StatusCode::OK, res));
        }
    }

    let sqlite_pool = state.db.as_ref().ok_or_else(|| {
        let res = AxumResponse::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(axum::body::Body::from("No database pool"))
            .unwrap();
        (StatusCode::INTERNAL_SERVER_ERROR, res)
    })?;

    let conn = match sqlite_pool.get() {
        Ok(c) => c,
        Err(e) => {
            let res = AxumResponse::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .body(axum::body::Body::from(format!("Database connection failed: {}", e)))
                .unwrap();
            return Err((StatusCode::INTERNAL_SERVER_ERROR, res));
        }
    };

    let now = chrono::Utc::now().timestamp();

    let mut stmt = match conn.prepare("SELECT user_id, email, expires_at FROM email_verifications WHERE token = ?") {
        Ok(s) => s,
        Err(e) => {
            let res = AxumResponse::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .body(axum::body::Body::from(e.to_string()))
                .unwrap();
            return Err((StatusCode::INTERNAL_SERVER_ERROR, res));
        }
    };

    let verification_row: Option<(String, String, i64)> = stmt
        .query_row([&token], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .optional()
        .unwrap_or(None);

    let (user_id, _email, expires_at) = match verification_row {
        Some(row) => row,
        None => {
            let res = AxumResponse::builder()
                .status(StatusCode::BAD_REQUEST)
                .header("Content-Type", "text/html; charset=utf-8")
                .body(axum::body::Body::from(
                    r##"<!DOCTYPE html>
<html><body style="font-family:sans-serif; background:#0f172a; color:#f8fafc; text-align:center; padding:50px;">
<div style="max-width:500px; margin:0 auto; background:#1e293b; padding:30px; border-radius:12px; border:1px solid #334155;">
<h2 style="color:#ef4444; margin-top:0;">Verification Failed</h2>
<p style="color:#cbd5e1; font-size:16px;">This verification link is invalid or has already been used.</p>
</div></body></html>"##,
                ))
                .unwrap();
            return Err((StatusCode::BAD_REQUEST, res));
        }
    };

    if now > expires_at {
        let _ = conn.execute("DELETE FROM email_verifications WHERE token = ?", [&token]);
        let res = AxumResponse::builder()
            .status(StatusCode::BAD_REQUEST)
            .header("Content-Type", "text/html; charset=utf-8")
            .body(axum::body::Body::from(
                r##"<!DOCTYPE html>
<html><body style="font-family:sans-serif; background:#0f172a; color:#f8fafc; text-align:center; padding:50px;">
<div style="max-width:500px; margin:0 auto; background:#1e293b; padding:30px; border-radius:12px; border:1px solid #334155;">
<h2 style="color:#f59e0b; margin-top:0;">Link Expired</h2>
<p style="color:#cbd5e1; font-size:16px;">This verification link has expired. Please sign up again.</p>
</div></body></html>"##,
            ))
            .unwrap();
        return Err((StatusCode::BAD_REQUEST, res));
    }

    if let Err(e) = conn.execute("UPDATE users SET is_verified = 1 WHERE id = ?", [&user_id]) {
        let res = AxumResponse::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(axum::body::Body::from(format!("Failed to activate user account: {}", e)))
            .unwrap();
        return Err((StatusCode::INTERNAL_SERVER_ERROR, res));
    }

    let _ = conn.execute("DELETE FROM email_verifications WHERE token = ?", [&token]);

    let is_json = headers
        .get("accept")
        .and_then(|h| h.to_str().ok())
        .map(|s| s.contains("application/json"))
        .unwrap_or(false);

    if is_json {
        let res = AxumResponse::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "application/json")
            .body(axum::body::Body::from(json!({ "message": "Email verified successfully", "verified": true }).to_string()))
            .unwrap();
        Ok((StatusCode::OK, res))
    } else {
        let html_content = r##"<!DOCTYPE html>
<html>
<head>
  <meta charset="utf-8">
  <title>Email Verified - Nefertiti Hive</title>
  <meta name="viewport" content="width=device-width, initial-scale=1">
</head>
<body style="font-family: system-ui, -apple-system, sans-serif; background-color: #0f172a; color: #f8fafc; display: flex; align-items: center; justify-content: center; min-height: 100vh; margin: 0; padding: 20px;">
  <div style="max-width: 480px; width: 100%; background-color: #1e293b; border: 1px solid #334155; border-radius: 24px; padding: 40px; text-align: center; box-shadow: 0 20px 25px -5px rgba(0, 0, 0, 0.5);">
    <div style="width: 64px; height: 64px; background-color: rgba(212, 175, 55, 0.15); border: 1px solid rgba(212, 175, 55, 0.4); border-radius: 50%; display: flex; align-items: center; justify-content: center; margin: 0 auto 24px auto;">
      <svg width="32" height="32" viewBox="0 0 24 24" fill="none" stroke="#d4af37" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
        <path d="M22 11.08V12a10 10 0 1 1-5.93-9.14"></path>
        <polyline points="22 4 12 14.01 9 11.01"></polyline>
      </svg>
    </div>
    <h1 style="color: #d4af37; font-size: 28px; margin: 0 0 12px 0; font-weight: 700;">Email Verified!</h1>
    <p style="color: #94a3b8; font-size: 16px; line-height: 1.5; margin: 0 0 32px 0;">
      Your email address has been successfully verified. Your Nefertiti identity is now fully active.
    </p>
    <a href="/login" style="display: inline-block; width: 100%; background-color: #d4af37; color: #0f172a; font-weight: 600; padding: 14px 0; border-radius: 12px; text-decoration: none; font-size: 16px; box-shadow: 0 10px 15px -3px rgba(212, 175, 55, 0.3);">
      Proceed to Sign In
    </a>
  </div>
</body>
</html>"##;
        let res = AxumResponse::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "text/html; charset=utf-8")
            .body(axum::body::Body::from(html_content))
            .unwrap();
        Ok((StatusCode::OK, res))
    }
}

async fn perform_get_profile(state: &AppState, user_id: &str) -> Result<serde_json::Value, String> {
    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| e.to_string())?;
        let row_opt = client.query_opt(
            "SELECT id, username, email, full_name, avatar_url, bio, extract(epoch from created_at)::bigint, extract(epoch from updated_at)::bigint, is_verified, role, is_admin, extract(epoch from last_active_at)::bigint, inactivity_warning_level FROM users WHERE id = $1",
            &[&user_id],
        ).await.map_err(|e| e.to_string())?;

        if let Some(row) = row_opt {
            let u_id: String = row.get(0);
            let u_name: String = row.get(1);
            let u_email: String = row.get(2);
            let role: String = row.get(9);
            let is_admin: bool = row.get(10);
            let is_admin_effective = is_admin || state.admin_emails.contains(&u_email.to_lowercase()) || state.admin_usernames.contains(&u_name.to_lowercase());
            let role_effective = if is_admin_effective { "admin".to_string() } else { role };

            return Ok(json!(UserPublic {
                id: u_id,
                username: u_name,
                email: u_email,
                full_name: row.get(3),
                avatar_url: row.get(4),
                bio: row.get(5),
                created_at: row.get(6),
                updated_at: row.get(7),
                is_verified: row.get(8),
                role: role_effective,
                is_admin: is_admin_effective,
                last_active_at: row.get(11),
                inactivity_warning_level: row.get(12),
            }));
        } else {
            return Err("User not found".to_string());
        }
    }

    let sqlite_pool = state.db.as_ref().ok_or_else(|| "No database pool".to_string())?;
    let conn = sqlite_pool.get().map_err(|e| e.to_string())?;

    let mut stmt = conn
        .prepare("SELECT id, username, email, full_name, avatar_url, bio, created_at, updated_at, is_verified, role, is_admin, last_active_at, inactivity_warning_level FROM users WHERE id = ?")
        .map_err(|e| e.to_string())?;

    let user = stmt
        .query_row([user_id], |row| {
            let u_id: String = row.get(0)?;
            let u_name: String = row.get(1)?;
            let u_email: String = row.get(2)?;
            let is_admin_db = row.get::<_, i64>(10).unwrap_or(0) != 0;
            let role_db = row.get::<_, String>(9).unwrap_or_else(|_| "user".to_string());
            let is_admin_effective = is_admin_db || state.admin_emails.contains(&u_email.to_lowercase()) || state.admin_usernames.contains(&u_name.to_lowercase());
            let role_effective = if is_admin_effective { "admin".to_string() } else { role_db };

            Ok(UserPublic {
                id: u_id,
                username: u_name,
                email: u_email,
                full_name: row.get(3)?,
                avatar_url: row.get(4)?,
                bio: row.get(5)?,
                created_at: row.get(6)?,
                updated_at: row.get(7)?,
                is_verified: row.get::<_, i64>(8).unwrap_or(1) != 0,
                role: role_effective,
                is_admin: is_admin_effective,
                last_active_at: row.get(11)?,
                inactivity_warning_level: row.get::<_, i32>(12).unwrap_or(0),
            })
        })
        .map_err(|_| "User not found".to_string())?;

    Ok(json!(user))
}

#[derive(serde::Deserialize)]
struct UpdateProfileRequest {
    full_name: Option<String>,
    avatar_url: Option<String>,
    bio: Option<String>,
}

async fn perform_update_profile(
    state: &AppState,
    user_id: &str,
    mut payload: UpdateProfileRequest,
) -> Result<serde_json::Value, String> {
    if let Some(ref raw_avatar) = payload.avatar_url {
        let validated = validate_avatar_url(raw_avatar).map_err(|e| e.to_string())?;
        payload.avatar_url = if validated.is_empty() { None } else { Some(validated) };
    }
    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| e.to_string())?;
        let now_time = chrono::Utc::now();
        client.execute(
            "UPDATE users SET full_name = $1, avatar_url = $2, bio = $3, updated_at = $4 WHERE id = $5",
            &[&payload.full_name, &payload.avatar_url, &payload.bio, &now_time, &user_id],
        ).await.map_err(|e| e.to_string())?;

        return perform_get_profile(state, user_id).await;
    }

    let sqlite_pool = state.db.as_ref().ok_or_else(|| "No database pool".to_string())?;
    let conn = sqlite_pool.get().map_err(|e| e.to_string())?;

    let now = chrono::Utc::now().timestamp();
    let res = conn.execute(
        "UPDATE users SET full_name = ?, avatar_url = ?, bio = ?, updated_at = ? WHERE id = ?",
        (
            &payload.full_name,
            &payload.avatar_url,
            &payload.bio,
            now,
            user_id,
        ),
    );

    if let Err(e) = res {
        return Err(e.to_string());
    }

    perform_get_profile(state, user_id).await
}

#[allow(dead_code)]
async fn get_profile_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    match perform_get_profile(&state, &claims.sub).await {
        Ok(val) => Ok(Json(val)),
        Err(e) => Err((StatusCode::NOT_FOUND, Json(json!({ "error": e })))),
    }
}

#[allow(dead_code)]
async fn update_profile_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    Json(payload): Json<UpdateProfileRequest>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    match perform_update_profile(&state, &claims.sub, payload).await {
        Ok(val) => Ok(Json(val)),
        Err(e) => Err((StatusCode::BAD_REQUEST, Json(json!({ "error": e })))),
    }
}

async fn perform_delete_account(state: &AppState, user_id: &str) -> Result<serde_json::Value, String> {
    tracing::info!("🗑️ Purging account and all associated data for user_id='{}'", user_id);

    // 1. Vaultwarden ciphers cleanup for user (if Vaultwarden is reachable)
    if let Ok(token) = get_vaultwarden_system_token(state).await {
        let vw_url = std::env::var("VAULTWARDEN_URL").unwrap_or_else(|_| "http://localhost:8085".to_string());
        if let Ok(res) = state.http_client
            .get(format!("{}/api/ciphers", vw_url))
            .header("Authorization", format!("Bearer {}", token))
            .send()
            .await
        {
            if res.status().is_success() {
                if let Ok(body) = res.json::<serde_json::Value>().await {
                    if let Some(arr) = body.get("data").and_then(|d| d.as_array()) {
                        for item in arr {
                            if is_vaultwarden_cipher_owned_by(item, user_id) {
                                if let Some(cid) = item.get("id").and_then(|i| i.as_str()) {
                                    let _ = state.http_client
                                        .delete(format!("{}/api/ciphers/{}", vw_url, cid))
                                        .header("Authorization", format!("Bearer {}", token))
                                        .send()
                                        .await;
                                }
                            }
                        }
                    }
                }
            }
        }
        // Also delete per-user namespaced Vaultwarden folders `[u:<user_id>] ...`
        if let Ok(res) = state.http_client
            .get(format!("{}/api/folders", vw_url))
            .header("Authorization", format!("Bearer {}", token))
            .send()
            .await
        {
            if res.status().is_success() {
                if let Ok(body) = res.json::<serde_json::Value>().await {
                    if let Some(arr) = body.get("data").and_then(|d| d.as_array()) {
                        for f in arr {
                            if let (Some(fid), Some(fname)) = (
                                f.get("id").and_then(|i| i.as_str()),
                                f.get("name").and_then(|n| n.as_str()),
                            ) {
                                if strip_vaultwarden_user_folder_prefix(user_id, fname).is_some() {
                                    let _ = state.http_client
                                        .delete(format!("{}/api/folders/{}", vw_url, fid))
                                        .header("Authorization", format!("Bearer {}", token))
                                        .send()
                                        .await;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Database cleanup (Postgres or SQLite) — also captures username/email for cross-store erasure
    let (deleted_username, deleted_email): (Option<String>, Option<String>) = if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| e.to_string())?;

        let user_opt = client
            .query_opt("SELECT id, username, email FROM users WHERE id = $1", &[&user_id])
            .await
            .map_err(|e| e.to_string())?;
        let Some(row) = user_opt else {
            return Err("User not found".to_string());
        };
        let uname = row.try_get::<_, String>(1).ok();
        let uemail = row.try_get::<_, String>(2).ok();

        let _ = client.execute("DELETE FROM email_verifications WHERE user_id = $1", &[&user_id]).await;
        let _ = client.execute("DELETE FROM billing_transactions WHERE user_id = $1", &[&user_id]).await;
        let _ = client.execute("DELETE FROM billing_balances WHERE user_id = $1", &[&user_id]).await;
        let _ = client.execute("DELETE FROM session_projects WHERE user_id = $1", &[&user_id]).await;
        let _ = client.execute("DELETE FROM user_secrets WHERE user_id = $1", &[&user_id]).await;
        let _ = client.execute("DELETE FROM conversations WHERE device_id = $1", &[&user_id]).await;
        let _ = client.execute("DELETE FROM versions WHERE hash_value IN (SELECT hash_value FROM hashes WHERE user_id = $1)", &[&user_id]).await;
        let _ = client.execute("DELETE FROM hashes WHERE user_id = $1", &[&user_id]).await;
        if let Some(ref em) = uemail {
            let _ = client.execute("DELETE FROM beta_waitlist WHERE LOWER(email) = LOWER($1)", &[em]).await;
        }

        client.execute("DELETE FROM users WHERE id = $1", &[&user_id]).await.map_err(|e| e.to_string())?;
        (uname, uemail)
    } else {
        let sqlite_pool = state.db.as_ref().ok_or_else(|| "No database pool".to_string())?;
        let conn = sqlite_pool.get().map_err(|e| e.to_string())?;

        let found: Option<(String, String)> = conn
            .query_row(
                "SELECT username, email FROM users WHERE id = ?",
                [user_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok();
        let Some((uname, uemail)) = found else {
            return Err("User not found".to_string());
        };

        let _ = conn.execute("DELETE FROM email_verifications WHERE user_id = ?", [user_id]);
        let _ = conn.execute("DELETE FROM billing_transactions WHERE user_id = ?", [user_id]);
        let _ = conn.execute("DELETE FROM billing_balances WHERE user_id = ?", [user_id]);
        let _ = conn.execute("DELETE FROM session_projects WHERE user_id = ?", [user_id]);
        let _ = conn.execute("DELETE FROM user_secrets WHERE user_id = ?", [user_id]);
        let _ = conn.execute("DELETE FROM conversations WHERE device_id = ?", [user_id]);
        let _ = conn.execute("DELETE FROM versions WHERE hash_value IN (SELECT hash_value FROM hashes WHERE user_id = ?)", [user_id]);
        let _ = conn.execute("DELETE FROM hashes WHERE user_id = ?", [user_id]);
        let _ = conn.execute("DELETE FROM beta_waitlist WHERE LOWER(email) = LOWER(?)", [&uemail]);

        conn.execute("DELETE FROM users WHERE id = ?", [user_id]).map_err(|e| e.to_string())?;
        (Some(uname), Some(uemail))
    };

    // 3. Cross-store erasure: purge non-ephemeral Routa T3 tasks & unsubscribe from Zoho Campaigns
    let mut routa_idents = vec![user_id.to_string()];
    if let Some(u) = deleted_username {
        routa_idents.push(u);
    }
    if let Some(ref em) = deleted_email {
        routa_idents.push(em.clone());
    }
    purge_routa_t3_user_tasks(&state.http_client, &state.internal_service_token, &routa_idents).await;

    if let Some(em) = deleted_email {
        let http_z = state.http_client.clone();
        tokio::spawn(async move {
            unsubscribe_contact_from_zoho_campaigns(&http_z, &em).await;
        });
    }

    Ok(json!({
        "success": true,
        "message": "User account and all associated data have been permanently purged."
    }))
}

#[allow(dead_code)]
async fn delete_profile_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    match perform_delete_account(&state, &claims.sub).await {
        Ok(val) => Ok(Json(val)),
        Err(e) => Err((StatusCode::BAD_REQUEST, Json(json!({ "error": e })))),
    }
}

// ── Admin Handlers & Functions ────────────────────────────────────────────────
async fn perform_admin_list_users(state: &AppState, caller_id: &str) -> Result<serde_json::Value, String> {
    if !is_user_admin(state, caller_id).await {
        return Err("Unauthorized: Admin privilege required".to_string());
    }

    let now_epoch = chrono::Utc::now().timestamp();

    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| e.to_string())?;
        let rows = client.query(
            "SELECT id, username, email, full_name, avatar_url, extract(epoch from created_at)::bigint, extract(epoch from updated_at)::bigint, is_verified, role, is_admin, extract(epoch from last_active_at)::bigint, inactivity_warning_level FROM users ORDER BY created_at DESC",
            &[],
        ).await.map_err(|e| e.to_string())?;

        let users: Vec<AdminUserItem> = rows.into_iter().map(|row| {
            let id: String = row.get(0);
            let username: String = row.get(1);
            let email: String = row.get(2);
            let full_name: Option<String> = row.get(3);
            let avatar_url: Option<String> = row.get(4);
            let created_at: i64 = row.get(5);
            let updated_at: Option<i64> = row.get(6);
            let is_verified: bool = row.get(7);
            let role_db: String = row.get(8);
            let is_admin_db: bool = row.get(9);
            let last_active_opt: Option<i64> = row.get(10);
            let inactivity_warning_level: i32 = row.get(11);

            let is_admin = is_admin_db || state.admin_emails.contains(&email.to_lowercase()) || state.admin_usernames.contains(&username.to_lowercase());
            let role = if is_admin { "admin".to_string() } else { role_db };

            let last_active = last_active_opt.unwrap_or(created_at);
            let idle_secs = (now_epoch - last_active).max(0);
            let idle_days = idle_secs / 86400;
            let days_until_deletion = (180 - idle_days).max(0);

            let warning_status = if is_admin {
                "Protected (Admin)".to_string()
            } else if idle_days >= 180 {
                "Expired (Eligible for deletion)".to_string()
            } else if idle_days >= 175 {
                "Critical (175d warning sent, 5d left)".to_string()
            } else if idle_days >= 170 {
                "Urgent (170d warning sent, 10d left)".to_string()
            } else if idle_days >= 150 {
                "Warning (150d warning sent, 30d left)".to_string()
            } else if idle_days >= 120 {
                "Warning (120d warning sent, 60d left)".to_string()
            } else if idle_days >= 90 {
                "Notice (90d warning sent, 90d left)".to_string()
            } else {
                "Active".to_string()
            };

            AdminUserItem {
                id,
                username,
                email,
                full_name,
                avatar_url,
                created_at,
                updated_at,
                is_verified,
                role,
                is_admin,
                last_active_at: last_active,
                idle_days,
                inactivity_warning_level,
                warning_status,
                days_until_deletion,
            }
        }).collect();

        return Ok(json!({ "users": users }));
    }

    let sqlite_pool = state.db.as_ref().ok_or_else(|| "No database pool".to_string())?;
    let conn = sqlite_pool.get().map_err(|e| e.to_string())?;

    let mut stmt = conn.prepare(
        "SELECT id, username, email, full_name, avatar_url, created_at, updated_at, is_verified, role, is_admin, last_active_at, inactivity_warning_level FROM users ORDER BY created_at DESC"
    ).map_err(|e| e.to_string())?;

    let rows = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let username: String = row.get(1)?;
        let email: String = row.get(2)?;
        let full_name: Option<String> = row.get(3)?;
        let avatar_url: Option<String> = row.get(4)?;
        let created_at: i64 = row.get(5)?;
        let updated_at: Option<i64> = row.get(6)?;
        let is_verified = row.get::<_, i64>(7).unwrap_or(1) != 0;
        let role_db = row.get::<_, String>(8).unwrap_or_else(|_| "user".to_string());
        let is_admin_db = row.get::<_, i64>(9).unwrap_or(0) != 0;
        let last_active_opt = row.get::<_, Option<i64>>(10).unwrap_or(None);
        let inactivity_warning_level = row.get::<_, i32>(11).unwrap_or(0);

        let is_admin = is_admin_db || state.admin_emails.contains(&email.to_lowercase()) || state.admin_usernames.contains(&username.to_lowercase());
        let role = if is_admin { "admin".to_string() } else { role_db };

        let last_active = last_active_opt.unwrap_or(created_at);
        let idle_secs = (now_epoch - last_active).max(0);
        let idle_days = idle_secs / 86400;
        let days_until_deletion = (180 - idle_days).max(0);

        let warning_status = if is_admin {
            "Protected (Admin)".to_string()
        } else if idle_days >= 180 {
            "Expired (Eligible for deletion)".to_string()
        } else if idle_days >= 175 {
            "Critical (175d warning sent, 5d left)".to_string()
        } else if idle_days >= 170 {
            "Urgent (170d warning sent, 10d left)".to_string()
        } else if idle_days >= 150 {
            "Warning (150d warning sent, 30d left)".to_string()
        } else if idle_days >= 120 {
            "Warning (120d warning sent, 60d left)".to_string()
        } else if idle_days >= 90 {
            "Notice (90d warning sent, 90d left)".to_string()
        } else {
            "Active".to_string()
        };

        Ok(AdminUserItem {
            id,
            username,
            email,
            full_name,
            avatar_url,
            created_at,
            updated_at,
            is_verified,
            role,
            is_admin,
            last_active_at: last_active,
            idle_days,
            inactivity_warning_level,
            warning_status,
            days_until_deletion,
        })
    }).map_err(|e| e.to_string())?;

    let mut users = Vec::new();
    for u in rows {
        if let Ok(item) = u {
            users.push(item);
        }
    }

    Ok(json!({ "users": users }))
}

async fn perform_admin_delete_user(state: &AppState, caller_id: &str, target_user_id: &str) -> Result<serde_json::Value, String> {
    if !is_user_admin(state, caller_id).await {
        return Err("Unauthorized: Admin privilege required".to_string());
    }

    if caller_id == target_user_id {
        return Err("Cannot delete your own admin account from user management console.".to_string());
    }

    perform_delete_account(state, target_user_id).await
}

async fn perform_admin_update_role(state: &AppState, caller_id: &str, target_user_id: &str, role: &str, is_admin: bool) -> Result<serde_json::Value, String> {
    if !is_user_admin(state, caller_id).await {
        return Err("Unauthorized: Admin privilege required".to_string());
    }

    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| e.to_string())?;
        client.execute(
            "UPDATE users SET role = $1, is_admin = $2 WHERE id = $3",
            &[&role, &is_admin, &target_user_id],
        ).await.map_err(|e| e.to_string())?;
        return Ok(json!({ "success": true, "message": format!("User role updated to {}", role) }));
    }

    let sqlite_pool = state.db.as_ref().ok_or_else(|| "No database pool".to_string())?;
    let conn = sqlite_pool.get().map_err(|e| e.to_string())?;
    let is_admin_int = if is_admin { 1 } else { 0 };
    conn.execute(
        "UPDATE users SET role = ?, is_admin = ? WHERE id = ?",
        (role, is_admin_int, target_user_id),
    ).map_err(|e| e.to_string())?;

    Ok(json!({ "success": true, "message": format!("User role updated to {}", role) }))
}

async fn perform_admin_reset_idle(state: &AppState, caller_id: &str, target_user_id: &str) -> Result<serde_json::Value, String> {
    if !is_user_admin(state, caller_id).await {
        return Err("Unauthorized: Admin privilege required".to_string());
    }

    let now_epoch = chrono::Utc::now().timestamp();
    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| e.to_string())?;
        client.execute(
            "UPDATE users SET last_active_at = NOW(), inactivity_warning_level = 0 WHERE id = $1",
            &[&target_user_id],
        ).await.map_err(|e| e.to_string())?;
        return Ok(json!({ "success": true, "message": "User idle timer reset to 0 days" }));
    }

    let sqlite_pool = state.db.as_ref().ok_or_else(|| "No database pool".to_string())?;
    let conn = sqlite_pool.get().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE users SET last_active_at = ?, inactivity_warning_level = 0 WHERE id = ?",
        (now_epoch, target_user_id),
    ).map_err(|e| e.to_string())?;

    Ok(json!({ "success": true, "message": "User idle timer reset to 0 days" }))
}

async fn perform_admin_trigger_inactivity_check(state: &AppState, caller_id: &str) -> Result<serde_json::Value, String> {
    if !is_user_admin(state, caller_id).await {
        return Err("Unauthorized: Admin privilege required".to_string());
    }

    let result = process_inactivity_lifecycle(state).await?;
    Ok(json!({ "success": true, "result": result }))
}

#[allow(dead_code)]
async fn admin_list_users_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    match perform_admin_list_users(&state, &claims.sub).await {
        Ok(val) => Ok(Json(val)),
        Err(e) => {
            let status = if e.starts_with("Unauthorized") { StatusCode::FORBIDDEN } else { StatusCode::INTERNAL_SERVER_ERROR };
            Err((status, Json(json!({ "error": e }))))
        }
    }
}

fn routa_gateway_base_url() -> String {
    let raw = std::env::var("ROUTA_ENGINE_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:3211/api/v1/t3/execute".to_string());
    if let Some(idx) = raw.find("/api/") {
        raw[..idx].trim_end_matches('/').to_string()
    } else {
        raw.trim_end_matches('/').to_string()
    }
}

/// Extracts a clean, human-readable error message from a proxied JSON or plain-text upstream body,
/// unwrapping FastAPI `{"detail": "..."}` or nested `{"error": "..."}` payloads instead of double-encoding JSON.
fn extract_proxy_error_message(body: &str, status: StatusCode) -> String {
    let mut current = body.trim().to_string();
    for _ in 0..3 {
        if current.is_empty() {
            break;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&current) {
            if let Some(msg) = val
                .get("detail")
                .or_else(|| val.get("error"))
                .or_else(|| val.get("message"))
                .and_then(|v| v.as_str())
            {
                let trimmed = msg.trim();
                if !trimmed.is_empty() && trimmed != current {
                    current = trimmed.to_string();
                    continue;
                }
            }
        }
        break;
    }
    if current.is_empty() {
        format!("Upstream security service returned HTTP {}", status.as_u16())
    } else {
        current
    }
}

async fn admin_security_overview_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    if !is_user_admin(&state, &claims.sub).await {
        return Err((StatusCode::FORBIDDEN, Json(json!({ "error": "Unauthorized: Admin privilege required" }))));
    }
    let url = format!("{}/api/v1/security/overview", routa_gateway_base_url());
    match state
        .http_client
        .get(&url)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            let body: serde_json::Value = resp.json().await.unwrap_or_else(|_| json!({}));
            Ok(Json(body))
        }
        Ok(resp) => {
            let code = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let txt = resp.text().await.unwrap_or_default();
            Err((code, Json(json!({ "error": extract_proxy_error_message(&txt, code) }))))
        }
        Err(e) => Err((StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("Routa security overview unreachable: {}", e) })))),
    }
}

async fn admin_security_scan_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    payload: Option<Json<serde_json::Value>>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    if !is_user_admin(&state, &claims.sub).await {
        return Err((StatusCode::FORBIDDEN, Json(json!({ "error": "Unauthorized: Admin privilege required" }))));
    }
    let url = format!("{}/api/v1/security/scan", routa_gateway_base_url());
    let body = payload.map(|p| p.0).unwrap_or_else(|| json!({}));
    let timeout_secs = if body.get("auto_remediate").and_then(|v| v.as_bool()).unwrap_or(false) {
        650
    } else {
        45
    };
    match state
        .http_client
        .post(&url)
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .json(&body)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            let val: serde_json::Value = resp.json().await.unwrap_or_else(|_| json!({}));
            Ok(Json(val))
        }
        Ok(resp) => {
            let code = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let txt = resp.text().await.unwrap_or_default();
            Err((code, Json(json!({ "error": extract_proxy_error_message(&txt, code) }))))
        }
        Err(e) => Err((StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("Security scan proxy failed: {}", e) })))),
    }
}

async fn admin_security_remediate_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    Json(payload): Json<serde_json::Value>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    if !is_user_admin(&state, &claims.sub).await {
        return Err((StatusCode::FORBIDDEN, Json(json!({ "error": "Unauthorized: Admin privilege required" }))));
    }
    let url = format!("{}/api/v1/security/remediate", routa_gateway_base_url());
    match state
        .http_client
        .post(&url)
        .timeout(std::time::Duration::from_secs(650))
        .json(&payload)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            let val: serde_json::Value = resp.json().await.unwrap_or_else(|_| json!({}));
            Ok(Json(val))
        }
        Ok(resp) => {
            let code = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let txt = resp.text().await.unwrap_or_default();
            Err((code, Json(json!({ "error": extract_proxy_error_message(&txt, code) }))))
        }
        Err(e) => Err((StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("Security remediation proxy failed: {}", e) })))),
    }
}

#[allow(dead_code)]
async fn admin_delete_user_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    axum::extract::Path(target_user_id): axum::extract::Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    match perform_admin_delete_user(&state, &claims.sub, &target_user_id).await {
        Ok(val) => Ok(Json(val)),
        Err(e) => {
            let status = if e.starts_with("Unauthorized") { StatusCode::FORBIDDEN } else { StatusCode::BAD_REQUEST };
            Err((status, Json(json!({ "error": e }))))
        }
    }
}

#[allow(dead_code)]
async fn admin_update_role_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    axum::extract::Path(target_user_id): axum::extract::Path<String>,
    Json(payload): Json<AdminUpdateRoleRequest>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let is_admin = payload.is_admin.unwrap_or(payload.role == "admin");
    match perform_admin_update_role(&state, &claims.sub, &target_user_id, &payload.role, is_admin).await {
        Ok(val) => Ok(Json(val)),
        Err(e) => {
            let status = if e.starts_with("Unauthorized") { StatusCode::FORBIDDEN } else { StatusCode::BAD_REQUEST };
            Err((status, Json(json!({ "error": e }))))
        }
    }
}

#[allow(dead_code)]
async fn admin_reset_idle_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    axum::extract::Path(target_user_id): axum::extract::Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    match perform_admin_reset_idle(&state, &claims.sub, &target_user_id).await {
        Ok(val) => Ok(Json(val)),
        Err(e) => {
            let status = if e.starts_with("Unauthorized") { StatusCode::FORBIDDEN } else { StatusCode::BAD_REQUEST };
            Err((status, Json(json!({ "error": e }))))
        }
    }
}

#[allow(dead_code)]
async fn admin_check_inactivity_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    match perform_admin_trigger_inactivity_check(&state, &claims.sub).await {
        Ok(val) => Ok(Json(val)),
        Err(e) => {
            let status = if e.starts_with("Unauthorized") { StatusCode::FORBIDDEN } else { StatusCode::INTERNAL_SERVER_ERROR };
            Err((status, Json(json!({ "error": e }))))
        }
    }
}

// ── Polar.sh Public Webhook Callback ──────────────────────────────────────────
// POST /api/webhooks/polar — Public HTTPS webhook callback secured by Standard Webhooks HMAC-SHA256.
async fn polar_webhook_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    raw_body: axum::body::Bytes,
) -> impl IntoResponse {
    if !state.polar_config.is_webhook_configured() {
        tracing::error!("❌ Polar webhook received but POLAR_WEBHOOK_SECRET is not configured");
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Polar webhook secret not configured" })),
        );
    }

    let now_ts = chrono::Utc::now().timestamp();
    let verified = match polar_billing::verify_polar_webhook_signature(
        &raw_body,
        &headers,
        &state.polar_config.webhook_secret,
        now_ts,
        polar_billing::WEBHOOK_TIMESTAMP_TOLERANCE_SECS,
    ) {
        Ok(v) => v,
        Err(reason) => {
            tracing::warn!("🚫 Polar webhook signature verification failed: {}", reason);
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": reason })),
            );
        }
    };

    let payload: Value = match serde_json::from_slice(&raw_body) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("🚫 Polar webhook invalid JSON payload: {}", e);
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Invalid JSON payload: {}", e) })),
            );
        }
    };

    match polar_billing::apply_polar_webhook_event(
        state.pg_pool.as_ref(),
        state.db.as_ref(),
        &verified.webhook_id,
        &payload,
    )
    .await
    {
        Ok(res) => {
            if let (Some(uid), Some(new_key)) = (res.user_id.as_deref(), res.newly_minted_product_key.as_deref()) {
                if let Err(ve) = save_product_key_to_user_vault(&state, uid, new_key).await {
                    tracing::warn!("⚠️ Failed saving webhook-minted product key to vault for {}: {}", uid, ve);
                }
            }
            tracing::info!(
                "✅ Polar webhook processed: id={} type={} dup={} user={:?} state={:?} commercial={:?}",
                verified.webhook_id,
                res.event_type,
                res.duplicate,
                res.user_id,
                res.new_state,
                res.commercial_use_allowed
            );
            (
                StatusCode::OK,
                Json(json!({
                    "received": true,
                    "webhook_id": verified.webhook_id,
                    "event_type": res.event_type,
                    "duplicate": res.duplicate,
                    "state": res.new_state,
                    "commercial_use_allowed": res.commercial_use_allowed,
                })),
            )
        }
        Err(e) => {
            tracing::error!("❌ Polar webhook processing error (id={}): {}", verified.webhook_id, e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e })),
            )
        }
    }
}

// ── Polar.sh Authenticated Entitlement & Vault Product Key Operations ─────────

const PRODUCT_KEY_SECRET_SERVICE: &str = "nefertiti_product_key";

fn derive_user_secret_aes_key(state: &AppState) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"nfrt-user-secret-v1:");
    hasher.update(state.product_key_secret.as_bytes());
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

async fn get_user_email_by_id(state: &AppState, user_id: &str) -> Result<Option<String>, String> {
    if let Some(pg) = state.pg_pool.as_ref() {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        let row = client
            .query_opt("SELECT email FROM users WHERE id = $1", &[&user_id])
            .await
            .map_err(|e| format!("PG lookup user email failed: {}", e))?;
        return Ok(row.map(|r| r.get(0)));
    }
    if let Some(db) = state.db.as_ref() {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        let email: Option<String> = conn
            .query_row("SELECT email FROM users WHERE id = ?1", [user_id], |r| r.get(0))
            .optional()
            .map_err(|e| format!("SQLite lookup user email failed: {}", e))?;
        return Ok(email);
    }
    Err("No database configured".to_string())
}

async fn save_product_key_to_user_vault(
    state: &AppState,
    user_id: &str,
    product_key: &str,
) -> Result<(), String> {
    let aes_key_bytes = derive_user_secret_aes_key(state);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&aes_key_bytes));
    let mut nonce_bytes = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let payload_json = serde_json::to_vec(&json!({
        "product_key": product_key,
        "updated_at": chrono::Utc::now().timestamp()
    }))
    .map_err(|e| format!("Failed serializing product key secret: {}", e))?;

    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), payload_json.as_ref())
        .map_err(|_| "AES-256-GCM encryption failed for product key vault entry".to_string())?;
    let encrypted_hex = hex::encode(ciphertext);
    let iv_hex = hex::encode(nonce_bytes);
    let secret_id = Uuid::new_v4().to_string();

    if let Some(pg) = state.pg_pool.as_ref() {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        client
            .execute(
                "INSERT INTO user_secrets (id, user_id, service_name, encrypted_payload, iv, created_at, updated_at)
                 VALUES ($1, $2, $3, $4, $5, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
                 ON CONFLICT (user_id, service_name) DO UPDATE SET
                    encrypted_payload = EXCLUDED.encrypted_payload,
                    iv = EXCLUDED.iv,
                    updated_at = CURRENT_TIMESTAMP",
                &[&secret_id, &user_id, &PRODUCT_KEY_SECRET_SERVICE, &encrypted_hex, &iv_hex],
            )
            .await
            .map_err(|e| format!("PG upsert user_secrets failed: {}", e))?;
    } else if let Some(db) = state.db.as_ref() {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        conn.execute(
            "INSERT INTO user_secrets (id, user_id, service_name, encrypted_payload, iv, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
             ON CONFLICT(user_id, service_name) DO UPDATE SET
                encrypted_payload = excluded.encrypted_payload,
                iv = excluded.iv,
                updated_at = CURRENT_TIMESTAMP",
            rusqlite::params![secret_id, user_id, PRODUCT_KEY_SECRET_SERVICE, encrypted_hex, iv_hex],
        )
        .map_err(|e| format!("SQLite upsert user_secrets failed: {}", e))?;
    }

    // Best-effort sync to Vaultwarden so the key is visible in the user's Credentials Vault UI
    let sync_req = SyncVaultRequest {
        projects: None,
        credentials: Some(vec![CredentialPayload {
            id: format!("nfrt-product-key-{}", user_id),
            title: "Nefertiti Cloud Product Key".to_string(),
            username: Some(user_id.to_string()),
            password: None,
            url: Some(state.hive_base_url.clone()),
            notes: Some("Personal Nefertiti Cloud Product Key for hive-gui (automatically managed by your subscription stage).".to_string()),
            project_id: None,
            api_key: Some(product_key.to_string()),
            secret_key: None,
            custom_fields: None,
        }]),
        deleted_credential_ids: None,
        deleted_project_ids: None,
    };
    if let Err(e) = perform_vaultwarden_sync(state, user_id, sync_req).await {
        tracing::debug!("ℹ️ Best-effort Vaultwarden sync for product key skipped/unavailable: {}", e);
    }

    Ok(())
}

async fn read_product_key_from_user_vault(
    state: &AppState,
    user_id: &str,
) -> Result<Option<String>, String> {
    let row: Option<(String, String)> = if let Some(pg) = state.pg_pool.as_ref() {
        let client = pg.get().await.map_err(|e| format!("PG pool error: {}", e))?;
        client
            .query_opt(
                "SELECT encrypted_payload, iv FROM user_secrets WHERE user_id = $1 AND service_name = $2",
                &[&user_id, &PRODUCT_KEY_SECRET_SERVICE],
            )
            .await
            .map_err(|e| format!("PG read user_secrets failed: {}", e))?
            .map(|r| (r.get(0), r.get(1)))
    } else if let Some(db) = state.db.as_ref() {
        let conn = db.get().map_err(|e| format!("SQLite pool error: {}", e))?;
        conn.query_row(
            "SELECT encrypted_payload, iv FROM user_secrets WHERE user_id = ?1 AND service_name = ?2",
            rusqlite::params![user_id, PRODUCT_KEY_SECRET_SERVICE],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| format!("SQLite read user_secrets failed: {}", e))?
    } else {
        None
    };

    let Some((enc_hex, iv_hex)) = row else {
        return Ok(None);
    };
    let ciphertext = hex::decode(enc_hex).map_err(|_| "Corrupt encrypted_payload hex".to_string())?;
    let iv = hex::decode(iv_hex).map_err(|_| "Corrupt iv hex".to_string())?;
    if iv.len() != 12 {
        return Err("Invalid AES-GCM IV length".to_string());
    }
    let aes_key_bytes = derive_user_secret_aes_key(state);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&aes_key_bytes));
    let plain = cipher
        .decrypt(Nonce::from_slice(&iv), ciphertext.as_ref())
        .map_err(|_| "Failed decrypting product key from vault".to_string())?;
    let val: Value =
        serde_json::from_slice(&plain).map_err(|_| "Corrupt product key JSON in vault".to_string())?;
    Ok(val
        .get("product_key")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string()))
}

fn format_entitlement_json(
    ent: &polar_billing::UserEntitlement,
    stage1_eligible: bool,
    product_key_plain: Option<String>,
    polar_configured: bool,
) -> Value {
    let now = chrono::Utc::now().timestamp();
    let effective = ent.effective_state(now);
    let days_remaining = match effective {
        "trial_nocard" | "trial_card" => ent
            .trial_ends_at
            .map(|end| ((end - now).max(0) + 86_399) / 86_400),
        "active_paid" => ent
            .current_period_end
            .map(|end| ((end - now).max(0) + 86_399) / 86_400),
        _ => None,
    };

    json!({
        "user_id": ent.user_id,
        "entitlement_state": effective,
        "stored_state": ent.entitlement_state,
        "hosted_access_allowed": ent.has_hosted_access(now),
        "commercial_use_allowed": ent.is_commercial_allowed(now),
        "has_paid_order": ent.has_paid_order,
        "polar_status": ent.polar_status,
        "has_polar_subscription": ent.polar_subscription_id.is_some(),
        "trial_started_at": ent.trial_started_at,
        "trial_ends_at": ent.trial_ends_at,
        "current_period_end": ent.current_period_end,
        "days_remaining": days_remaining,
        "has_product_key": ent.product_key_hash.is_some(),
        "product_key_prefix": ent.product_key_prefix,
        "product_key": product_key_plain,
        "stage1_eligible": stage1_eligible,
        "polar_configured": polar_configured,
        "plan_name": "Beta",
        "plan_price_usd": 19,
        "updated_at": ent.updated_at,
    })
}

async fn perform_get_entitlement_status(
    state: &AppState,
    user_id: &str,
) -> Result<serde_json::Value, String> {
    let ent = polar_billing::get_entitlement_by_user(
        state.pg_pool.as_ref(),
        state.db.as_ref(),
        user_id,
    )
    .await?
    .unwrap_or_else(|| polar_billing::UserEntitlement::empty_for(user_id));

    let vault_key = if ent.product_key_hash.is_some() {
        read_product_key_from_user_vault(state, user_id)
            .await
            .unwrap_or(None)
    } else {
        None
    };

    Ok(format_entitlement_json(
        &ent,
        false, // Card-on-file trial via Polar only
        vault_key,
        state.polar_config.is_api_configured(),
    ))
}

async fn perform_activate_nocard_trial(
    _state: &AppState,
    _user_id: &str,
) -> Result<serde_json::Value, String> {
    Err("No-card free trials are disabled. Start your 7-day card-on-file free trial via Polar checkout.".to_string())
}

async fn perform_create_polar_checkout(
    state: &AppState,
    user_id: &str,
    allow_trial: bool,
    success_url_override: Option<&str>,
) -> Result<serde_json::Value, String> {
    let email = get_user_email_by_id(state, user_id).await?;
    let checkout = polar_billing::create_polar_checkout(
        &state.http_client,
        &state.polar_config,
        user_id,
        email.as_deref(),
        allow_trial,
        success_url_override,
    )
    .await?;

    let url = checkout
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Polar checkout response missing checkout URL".to_string())?;
    let id = checkout
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    Ok(json!({
        "checkout_id": id,
        "checkout_url": url,
        "allow_trial": allow_trial,
        "is_payment_required": checkout.get("is_payment_required").and_then(|v| v.as_bool()).unwrap_or(!allow_trial),
    }))
}

async fn perform_upgrade_trial_early(
    state: &AppState,
    user_id: &str,
) -> Result<serde_json::Value, String> {
    let ent = polar_billing::get_entitlement_by_user(
        state.pg_pool.as_ref(),
        state.db.as_ref(),
        user_id,
    )
    .await?
    .ok_or_else(|| "No active subscription found for early upgrade.".to_string())?;

    let sub_id = ent
        .polar_subscription_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "No card-on-file trial subscription found. Use checkout with allow_trial=false to upgrade immediately.".to_string())?;

    let updated_sub =
        polar_billing::end_polar_trial_early(&state.http_client, &state.polar_config, sub_id)
            .await?;

    let (synced_ent, new_key) = polar_billing::sync_entitlement_from_polar_subscription(
        state.pg_pool.as_ref(),
        state.db.as_ref(),
        user_id,
        &updated_sub,
        false, // `order.paid` webhook confirms funds cleared and flips commercial_use_allowed=true
    )
    .await?;

    if let Some(ref k) = new_key {
        let _ = save_product_key_to_user_vault(state, user_id, k).await;
    }

    let vault_key = match new_key {
        Some(k) => Some(k),
        None => read_product_key_from_user_vault(state, user_id)
            .await
            .unwrap_or(None),
    };

    Ok(format_entitlement_json(
        &synced_ent,
        false,
        vault_key,
        state.polar_config.is_api_configured(),
    ))
}

async fn perform_sync_polar_checkout(
    state: &AppState,
    user_id: &str,
    checkout_id: &str,
) -> Result<serde_json::Value, String> {
    if checkout_id.trim().is_empty() {
        return perform_get_entitlement_status(state, user_id).await;
    }

    let checkout =
        polar_billing::get_polar_checkout(&state.http_client, &state.polar_config, checkout_id)
            .await?;

    let status = checkout
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    // Ensure this checkout belongs to the authenticated user (if external_customer_id is present)
    if let Some(ext_id) = checkout
        .get("external_customer_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        if ext_id != user_id {
            return Err("Checkout does not belong to the authenticated user.".to_string());
        }
    }

    if status == "succeeded" || status == "confirmed" {
        if let Some(sub_id) = checkout
            .get("subscription_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            if let Ok(sub) = polar_billing::get_polar_subscription(
                &state.http_client,
                &state.polar_config,
                sub_id,
            )
            .await
            {
                let paid_now = checkout
                    .get("is_payment_required")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                    && checkout
                        .get("total_amount")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0)
                        > 0
                    && status == "succeeded";

                let (synced_ent, new_key) =
                    polar_billing::sync_entitlement_from_polar_subscription(
                        state.pg_pool.as_ref(),
                        state.db.as_ref(),
                        user_id,
                        &sub,
                        paid_now,
                    )
                    .await?;

                if let Some(ref k) = new_key {
                    let _ = save_product_key_to_user_vault(state, user_id, k).await;
                }
                let vault_key = match new_key {
                    Some(k) => Some(k),
                    None => read_product_key_from_user_vault(state, user_id)
                        .await
                        .unwrap_or(None),
                };

                return Ok(format_entitlement_json(
                    &synced_ent,
                    false,
                    vault_key,
                    state.polar_config.is_api_configured(),
                ));
            }
        }
    }

    perform_get_entitlement_status(state, user_id).await
}

async fn perform_create_polar_portal(
    state: &AppState,
    user_id: &str,
) -> Result<serde_json::Value, String> {
    let ent = polar_billing::get_entitlement_by_user(
        state.pg_pool.as_ref(),
        state.db.as_ref(),
        user_id,
    )
    .await?;

    let customer_id = ent.as_ref().and_then(|e| e.polar_customer_id.as_deref());
    let session = polar_billing::create_polar_customer_portal_session(
        &state.http_client,
        &state.polar_config,
        user_id,
        customer_id,
    )
    .await?;

    let portal_url = session
        .get("customer_portal_url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Polar customer session response missing customer_portal_url".to_string())?;

    Ok(json!({
        "portal_url": portal_url,
    }))
}

async fn perform_rotate_product_key(
    state: &AppState,
    user_id: &str,
) -> Result<serde_json::Value, String> {
    let mut ent = polar_billing::get_entitlement_by_user(
        state.pg_pool.as_ref(),
        state.db.as_ref(),
        user_id,
    )
    .await?
    .ok_or_else(|| "Activate a free trial or subscription before generating a Product Key.".to_string())?;

    let now = chrono::Utc::now().timestamp();
    if !ent.has_hosted_access(now) {
        return Err("Your plan is not active; cannot rotate Product Key.".to_string());
    }

    let new_key = polar_billing::mint_personal_product_key();
    ent.product_key_hash = Some(polar_billing::hash_product_key(&new_key));
    ent.product_key_prefix = Some(polar_billing::product_key_prefix(&new_key));
    ent.updated_at = now;
    polar_billing::upsert_entitlement(state.pg_pool.as_ref(), state.db.as_ref(), &ent).await?;
    save_product_key_to_user_vault(state, user_id, &new_key).await?;

    Ok(format_entitlement_json(
        &ent,
        false,
        Some(new_key),
        state.polar_config.is_api_configured(),
    ))
}

// ── Billing Handlers ──────────────────────────────────────────────────────────
#[derive(serde::Deserialize)]
struct TopupRequest {
    amount: f64,
    payment_method: String,
}

async fn perform_get_balance(_state: &AppState, user_id: &str) -> Result<serde_json::Value, String> {
    tracing::info!("💳 [Alpha/Beta Release] Balance query for user_id='{}' (Alpha/Beta mode active: unlimited balance)", user_id);
    let now = chrono::Utc::now().timestamp();
    Ok(json!({
        "user_id": user_id,
        "balance": 9999.00,
        "currency": "USD",
        "billing_active": false,
        "release_mode": "ALPHA_BETA",
        "message": "Billing is free and unconstrained during Alpha/Beta release.",
        "updated_at": now,
    }))
}

async fn perform_get_billing_history(_state: &AppState, user_id: &str) -> Result<serde_json::Value, String> {
    tracing::info!("💳 [Alpha/Beta Release] Billing history query for user_id='{}'", user_id);
    let now = chrono::Utc::now().timestamp();
    Ok(json!([
        {
            "id": Uuid::new_v4().to_string(),
            "user_id": user_id,
            "amount": 0.0,
            "transaction_type": "ALPHA_BETA_TIER",
            "description": "Alpha/Beta Release: Unlimited Free Access Tier Active",
            "created_at": now
        }
    ]))
}

const MAX_TOPUP_AMOUNT: f64 = 1000.0;

fn validate_topup_request(amount: f64, payment_method: &str, simulated_allowed: bool) -> Result<(), (StatusCode, &'static str)> {
    if !amount.is_finite() || amount <= 0.0 || amount > MAX_TOPUP_AMOUNT {
        return Err((StatusCode::BAD_REQUEST, "Top-up amount must be between 0.01 and 1000.00."));
    }
    if payment_method.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Payment method is required."));
    }
    if !simulated_allowed {
        return Err((StatusCode::FORBIDDEN, "Self-service billing top-ups are disabled until verified payment processing is enabled."));
    }
    Ok(())
}

async fn perform_topup(_state: &AppState, user_id: &str, amount: f64, payment_method: &str) -> Result<serde_json::Value, (StatusCode, String)> {
    let simulated_allowed = std::env::var("ENABLE_SIMULATED_TOPUP")
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    validate_topup_request(amount, payment_method, simulated_allowed)
        .map_err(|(code, msg)| (code, msg.to_string()))?;

    tracing::info!("💳 [Alpha/Beta Release] Topup request (${:.2} via {}) acknowledged for user_id='{}'", amount, payment_method, user_id);
    Ok(json!({
        "success": true,
        "billing_active": false,
        "release_mode": "ALPHA_BETA",
        "message": "Alpha/Beta Release: Paid billing operations are disabled. Full tier unlocked."
    }))
}

#[allow(dead_code)]
async fn get_balance_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let _ = ensure_user_exists(&state, &claims.sub).await;
    match perform_get_balance(&state, &claims.sub).await {
        Ok(res) => Ok(Json(res)),
        Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e })))),
    }
}

#[allow(dead_code)]
async fn topup_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    Json(payload): Json<TopupRequest>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let _ = ensure_user_exists(&state, &claims.sub).await;
    match perform_topup(&state, &claims.sub, payload.amount, &payload.payment_method).await {
        Ok(res) => Ok(Json(res)),
        Err((status, e)) => Err((status, Json(json!({ "error": e })))),
    }
}

#[allow(dead_code)]
async fn get_billing_history_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let _ = ensure_user_exists(&state, &claims.sub).await;
    match perform_get_billing_history(&state, &claims.sub).await {
        Ok(res) => Ok(Json(res)),
        Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e })))),
    }
}

// ── Conversation Handlers ─────────────────────────────────────────────────────
async fn perform_list_conversations(state: &AppState, user_id: &str, raw_token: &str) -> Result<serde_json::Value, String> {
    tracing::info!("🔍 [perform_list_conversations] user_id='{}', raw_token_len={}", user_id, raw_token.len());
    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| e.to_string())?;
        let rows = client.query("SELECT c.session_id, c.content, c.created_at, sp.project_id, sp.project_name FROM (SELECT DISTINCT ON (session_id) session_id, content, extract(epoch from created_at)::bigint as created_at FROM conversations WHERE device_id = $1 OR device_id = $2 ORDER BY session_id, created_at DESC) c LEFT JOIN session_projects sp ON c.session_id = sp.session_id ORDER BY c.created_at DESC", &[&user_id, &raw_token]).await.map_err(|e| e.to_string())?;

        tracing::info!("🔍 [perform_list_conversations] Postgres query returned {} rows for user_id='{}'", rows.len(), user_id);

        let mut conversations = Vec::new();
        for r in rows {
            let session_id: String = r.get(0);
            let content: String = r.get(1);
            let created_at: i64 = r.get(2);
            let project_id: Option<String> = r.get(3);
            let project_name: Option<String> = r.get(4);
            let title = if content.chars().count() > 50 {
                let t: String = content.chars().take(50).collect();
                format!("{}...", t)
            } else {
                content
            };
            conversations.push(json!({
                "id": session_id,
                "title": title,
                "updatedAt": created_at,
                "projectId": project_id,
                "projectName": project_name
            }));
        }
        tracing::info!("🔍 [perform_list_conversations] Returning {} conversations", conversations.len());
        return Ok(json!({ "conversations": conversations }));
    }

    let sqlite_pool = state.db.as_ref().ok_or_else(|| "No database pool".to_string())?;
    let conn = sqlite_pool.get().map_err(|e| e.to_string())?;

    let mut stmt = conn
        .prepare("SELECT DISTINCT c.session_id, c.content, c.created_at, sp.project_id, sp.project_name FROM conversations c LEFT JOIN session_projects sp ON c.session_id = sp.session_id WHERE c.device_id = ? OR c.device_id = ? ORDER BY c.created_at DESC")
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map([user_id, raw_token], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut seen_sessions = std::collections::HashSet::new();
    let mut conversations = Vec::new();

    for row_res in rows {
        if let Ok((session_id, content, created_at, project_id, project_name)) = row_res {
            if seen_sessions.insert(session_id.clone()) {
                let title = if content.chars().count() > 50 {
                    let t: String = content.chars().take(50).collect();
                    format!("{}...", t)
                } else {
                    content.clone()
                };
                conversations.push(json!({
                    "id": session_id,
                    "title": title,
                    "updatedAt": created_at,
                    "projectId": project_id,
                    "projectName": project_name
                }));
            }
        }
    }

    Ok(json!({ "conversations": conversations }))
}

async fn perform_get_conversation(
    state: &AppState,
    user_id: &str,
    _raw_token: &str,
    session_id: &str,
) -> Result<serde_json::Value, String> {
    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| e.to_string())?;
        let rows = client.query(
            "SELECT id, role, content, extract(epoch from created_at)::bigint, metadata FROM conversations WHERE session_id = $1 ORDER BY created_at ASC",
            &[&session_id]
        ).await.map_err(|e| e.to_string())?;

        tracing::info!("🔍 [perform_get_conversation] session_id='{}', user_id='{}', Postgres returned {} rows", session_id, user_id, rows.len());

        let messages: Vec<serde_json::Value> = rows.iter().map(|r| {
            let role_str: String = r.get(1);
            let created_at: i64 = r.get(3);
            let meta_val: Option<serde_json::Value> = r.get(4);
            let tier = meta_val
                .and_then(|m| m.get("tier").and_then(|t| t.as_str()).map(|s| s.to_string()));
            json!({
                "id": r.get::<_, String>(0),
                "role": if role_str == "assistant" { "ai" } else { "user" },
                "content": r.get::<_, String>(2),
                "tier": tier,
                "timestamp": created_at * 1000
            })
        }).collect();
        return Ok(json!({ "messages": messages }));
    }

    let sqlite_pool = state.db.as_ref().ok_or_else(|| "No database pool".to_string())?;
    let conn = sqlite_pool.get().map_err(|e| e.to_string())?;

    let mut stmt = conn
        .prepare("SELECT id, role, content, created_at, metadata FROM conversations WHERE session_id = ? ORDER BY created_at ASC")
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map(rusqlite::params![&session_id], |row| {
            let meta_str: Option<String> = row.get(4)?;
            let tier = meta_str.and_then(|s| {
                serde_json::from_str::<serde_json::Value>(&s)
                    .ok()
                    .and_then(|v| v.get("tier").and_then(|t| t.as_str()).map(|s| s.to_string()))
            });
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "role": if row.get::<_, String>(1)? == "assistant" { "ai" } else { "user" },
                "content": row.get::<_, String>(2)?,
                "tier": tier,
                "timestamp": row.get::<_, i64>(3)? * 1000
            }))
        })
        .map_err(|e| e.to_string())?;

    let mut messages = Vec::new();
    for row in rows {
        if let Ok(m) = row {
            messages.push(m);
        }
    }

    Ok(json!({ "messages": messages }))
}

async fn perform_delete_conversation(
    state: &AppState,
    user_id: &str,
    session_id: &str,
) -> Result<serde_json::Value, String> {
    if let Some(pg) = &state.pg_pool {
        if let Ok(client) = pg.get().await {
            let _ = client.execute("DELETE FROM conversations WHERE session_id = $1 AND (device_id = $2 OR device_id IS NULL)", &[&session_id, &user_id]).await;
        }
        return Ok(json!({ "success": true }));
    }

    let sqlite_pool = state.db.as_ref().ok_or_else(|| "No database pool".to_string())?;
    let conn = sqlite_pool.get().map_err(|e| e.to_string())?;

    let _ = conn.execute(
        "DELETE FROM conversations WHERE session_id = ? AND (device_id = ? OR device_id IS NULL)",
        rusqlite::params![&session_id, user_id],
    );
    Ok(json!({ "success": true }))
}

#[allow(dead_code)]
async fn list_conversations_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    match perform_list_conversations(&state, &claims.sub, &claims.sub).await {
        Ok(res) => Ok(Json(res)),
        Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e })))),
    }
}

// ── Thread-Project Link Handlers ──────────────────────────────────────────────
#[derive(Debug, Deserialize)]
struct SetSessionProjectRequest {
    project_id: Option<String>,
    project_name: Option<String>,
}

async fn perform_get_session_project(
    state: &AppState,
    user_id: &str,
    session_id: &str,
) -> Result<serde_json::Value, String> {
    if let Some(pg) = &state.pg_pool {
        if let Ok(client) = pg.get().await {
            if let Ok(rows) = client.query("SELECT project_id, project_name FROM session_projects WHERE session_id = $1 AND (user_id = $2 OR user_id IS NULL)", &[&session_id, &user_id]).await {
                if let Some(row) = rows.first() {
                    let pid: String = row.get(0);
                    let pname: String = row.get(1);
                    return Ok(json!({
                        "session_id": session_id,
                        "project_id": pid,
                        "project_name": pname
                    }));
                }
            }
        }
    }

    if let Some(sqlite_pool) = &state.db {
        if let Ok(conn) = sqlite_pool.get() {
            let res: Result<(String, String), _> = conn.query_row(
                "SELECT project_id, project_name FROM session_projects WHERE session_id = ? AND (user_id = ? OR user_id IS NULL)",
                rusqlite::params![&session_id, user_id],
                |row| Ok((row.get(0)?, row.get(1)?))
            );
            if let Ok((pid, pname)) = res {
                return Ok(json!({
                    "session_id": session_id,
                    "project_id": pid,
                    "project_name": pname
                }));
            }
        }
    }

    Ok(json!({
        "session_id": session_id,
        "project_id": serde_json::Value::Null,
        "project_name": serde_json::Value::Null
    }))
}

async fn perform_set_session_project(
    state: &AppState,
    user_id: &str,
    session_id: &str,
    project_id: Option<String>,
    project_name: Option<String>,
) -> Result<serde_json::Value, String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    if let Some(pg) = &state.pg_pool {
        let client = pg.get().await.map_err(|e| e.to_string())?;
        if let Ok(conv_rows) = client.query("SELECT 1 FROM conversations WHERE session_id = $1 AND device_id != $2 LIMIT 1", &[&session_id, &user_id]).await {
            if !conv_rows.is_empty() {
                return Err("Access denied. Cannot bind project to another user's conversation thread.".to_string());
            }
        }

        if let (Some(pid), Some(pname)) = (project_id.clone(), project_name.clone()) {
            client.execute(
                "INSERT INTO session_projects (session_id, project_id, project_name, user_id, created_at, updated_at)
                 VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT(session_id) DO UPDATE SET
                    project_id = EXCLUDED.project_id,
                    project_name = EXCLUDED.project_name,
                    user_id = EXCLUDED.user_id,
                    updated_at = EXCLUDED.updated_at",
                &[&session_id, &pid, &pname, &user_id, &now, &now],
            ).await.map_err(|e| format!("PG Execute Error: {}", e))?;
            return Ok(json!({
                "success": true,
                "session_id": session_id,
                "project_id": pid,
                "project_name": pname
            }));
        } else {
            client.execute(
                "DELETE FROM session_projects WHERE session_id = $1 AND (user_id = $2 OR user_id IS NULL)",
                &[&session_id, &user_id],
            ).await.map_err(|e| format!("PG Delete Error: {}", e))?;
            return Ok(json!({
                "success": true,
                "session_id": session_id,
                "project_id": serde_json::Value::Null,
                "project_name": serde_json::Value::Null
            }));
        }
    }

    if let Some(sqlite_pool) = &state.db {
        let conn = sqlite_pool.get().map_err(|e| e.to_string())?;
        if let (Some(pid), Some(pname)) = (project_id, project_name) {
            conn.execute(
                "INSERT INTO session_projects (session_id, project_id, project_name, user_id, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?)
                 ON CONFLICT(session_id) DO UPDATE SET
                    project_id = excluded.project_id,
                    project_name = excluded.project_name,
                    user_id = excluded.user_id,
                    updated_at = excluded.updated_at",
                rusqlite::params![session_id, pid, pname, user_id, now, now],
            ).map_err(|e| format!("SQLite Execute Error: {}", e))?;
            return Ok(json!({
                "success": true,
                "session_id": session_id,
                "project_id": pid,
                "project_name": pname
            }));
        } else {
            conn.execute(
                "DELETE FROM session_projects WHERE session_id = ? AND (user_id = ? OR user_id IS NULL)",
                rusqlite::params![session_id, user_id],
            ).map_err(|e| format!("SQLite Delete Error: {}", e))?;
            return Ok(json!({
                "success": true,
                "session_id": session_id,
                "project_id": serde_json::Value::Null,
                "project_name": serde_json::Value::Null
            }));
        }
    }

    Err("No database pool".to_string())
}

#[allow(dead_code)]
async fn get_session_project_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    Path(session_id): Path<String>,
) -> impl IntoResponse {
    match perform_get_session_project(&state, &claims.sub, &session_id).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
    }
}

#[allow(dead_code)]
async fn set_session_project_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    Path(session_id): Path<String>,
    Json(payload): Json<SetSessionProjectRequest>,
) -> impl IntoResponse {
    match perform_set_session_project(&state, &claims.sub, &session_id, payload.project_id, payload.project_name).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
    }
}

#[allow(dead_code)]
async fn get_conversation_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    Path(session_id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    match perform_get_conversation(&state, &claims.sub, &claims.sub, &session_id).await {
        Ok(res) => Ok(Json(res)),
        Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e })))),
    }
}

#[allow(dead_code)]
async fn delete_conversation_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    Path(session_id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    match perform_delete_conversation(&state, &claims.sub, &session_id).await {
        Ok(res) => Ok(Json(res)),
        Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e })))),
    }
}

// ── WebSocket router ──────────────────────────────────────────────────────────
fn verify_ws_jwt(raw_token: &str, jwt_secret: &str) -> Result<String, &'static str> {
    let token = raw_token.trim().strip_prefix("Bearer ").unwrap_or(raw_token).trim();
    if token.is_empty()
        || token == "undefined"
        || token == "null"
        || token.starts_with("auto-token-")
        || token.starts_with("device-token-")
    {
        return Err("Missing or invalid JWT");
    }
    let validation = jsonwebtoken::Validation::default();
    jsonwebtoken::decode::<Claims>(
        token,
        &jsonwebtoken::DecodingKey::from_secret(jwt_secret.as_bytes()),
        &validation,
    )
    .map(|td| td.claims.sub)
    .map_err(|_| "Invalid or expired token")
}

async fn ws_router(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    Query(params): Query<std::collections::HashMap<String, String>>,
    State(state): State<AppState>,
) -> AxumResponse {
    if params.get("token").map(|t| !t.trim().is_empty()).unwrap_or(false) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "Authentication token must not be passed in the WebSocket URL query string. Send an initial auth frame or Authorization header."
            })),
        )
            .into_response();
    }

    let session_id = params
        .get("session_id")
        .cloned()
        .unwrap_or_else(|| "default-session".to_string());

    let pre_authenticated_user = if let Some(auth_val) = headers
        .get("Authorization")
        .and_then(|h| h.to_str().ok())
    {
        if !auth_val.starts_with("Bearer ") {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Invalid Authorization header format" })),
            )
                .into_response();
        }
        match verify_ws_jwt(auth_val, &state.jwt_secret) {
            Ok(sub) => Some(sub),
            Err(e) => {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "error": e })),
                )
                    .into_response();
            }
        }
    } else {
        None
    };

    ws.on_upgrade(move |socket| handle_socket(socket, pre_authenticated_user, session_id, state))
        .into_response()
}

async fn handle_socket(
    socket: WebSocket,
    pre_authenticated_user: Option<String>,
    mut session_id: String,
    state: AppState,
) {
    let (raw_sender, mut receiver) = socket.split();
    let sender: WsSender = Arc::new(TokioMutex::new(EncryptedWsSink::new(raw_sender)));

    let mut conn_mlkem_key: Option<[u8; 32]> = None;

    let token = match pre_authenticated_user {
        Some(sub) => sub,
        None => {
            let auth_result = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                async {
                    while let Some(Ok(msg)) = receiver.next().await {
                        match msg {
                            Message::Text(text) => {
                                let outer: serde_json::Value = serde_json::from_str(&text)
                                    .map_err(|_| ("UNAUTHORIZED", "Malformed auth frame".to_string()))?;

                                let (val, session_key) = match decrypt_mlkem_required::<serde_json::Value>(&state, &outer, None).await {
                                    Ok(res) => res,
                                    Err((StatusCode::UNAUTHORIZED, msg)) => {
                                        return Err(("MLKEM_SESSION_EXPIRED", msg));
                                    }
                                    Err((_, msg)) => {
                                        return Err(("MLKEM_REQUIRED", msg));
                                    }
                                };

                                let msg_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
                                if msg_type != "auth" {
                                    return Err(("UNAUTHORIZED", "First WebSocket frame must be an ML-KEM encrypted auth message".to_string()));
                                }
                                let raw_token = val.get("token").and_then(|v| v.as_str()).unwrap_or("");
                                let sub = verify_ws_jwt(raw_token, &state.jwt_secret)
                                    .map_err(|e| ("UNAUTHORIZED", e.to_string()))?;
                                if let Some(sid) = val.get("session_id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                                    session_id = sid.to_string();
                                }
                                return Ok((sub, session_key));
                            }
                            Message::Ping(payload) => {
                                let mut guard = sender.lock().await;
                                let _ = guard.send(Message::Pong(payload)).await;
                            }
                            Message::Close(_) => return Err(("UNAUTHORIZED", "Client closed before authentication".to_string())),
                            _ => {}
                        }
                    }
                    Err(("UNAUTHORIZED", "Connection closed before authentication".to_string()))
                },
            )
            .await;

            match auth_result {
                Ok(Ok((sub, sk))) => {
                    conn_mlkem_key = Some(sk);
                    sender.lock().await.set_session_key(sk);
                    sub
                }
                Ok(Err((code, reason))) => {
                    tracing::warn!("🔒 Rejecting /ws/chat connection ({}): {}", code, reason);
                    let mut guard = sender.lock().await;
                    let _ = guard
                        .send(Message::Text(
                            json!({
                                "type": "error",
                                "code": code,
                                "message": reason
                            })
                            .to_string(),
                        ))
                        .await;
                    let _ = guard.send(Message::Close(None)).await;
                    return;
                }
                Err(_) => {
                    tracing::warn!("🔒 Rejecting /ws/chat connection: auth handshake timed out");
                    let mut guard = sender.lock().await;
                    let _ = guard
                        .send(Message::Text(
                            json!({
                                "type": "error",
                                "code": "UNAUTHORIZED",
                                "message": "Authentication handshake timed out"
                            })
                            .to_string(),
                        ))
                        .await;
                    let _ = guard.send(Message::Close(None)).await;
                    return;
                }
            }
        }
    };

    let _ = ensure_user_exists(&state, &token).await;

    tracing::info!(
        "WebSocket client authenticated (mlkem_encrypted={}). UserID: {}, Session ID: {}",
        conn_mlkem_key.is_some(),
        token,
        session_id
    );

    let connected_msg = json!({
        "type": "connected",
        "deviceId": token,
        "encrypted": conn_mlkem_key.is_some(),
        "timestamp": chrono::Utc::now().to_rfc3339()
    });
    {
        let mut guard = sender.lock().await;
        if let Err(e) = guard.send(Message::Text(connected_msg.to_string())).await {
            tracing::error!("Failed to send connected handshake: {}", e);
            return;
        }
    }

    let sender_ping = Arc::clone(&sender);
    let ping_task = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        loop {
            interval.tick().await;
            let mut guard = sender_ping.lock().await;
            if guard.send(Message::Ping(vec![])).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = receiver.next().await {
        match msg {
            Message::Text(text) => {
                if let Ok(outer) = serde_json::from_str::<serde_json::Value>(&text) {
                    let val = if let Some(ref sk) = conn_mlkem_key {
                        match (
                            outer.get("ciphertext_hex").and_then(|v| v.as_str()),
                            outer.get("iv_hex").and_then(|v| v.as_str()),
                        ) {
                            (Some(ct_hex), Some(iv_hex)) => {
                                match decrypt_aes_gcm(sk, ct_hex, iv_hex)
                                    .and_then(|pt| serde_json::from_str::<serde_json::Value>(&pt).map_err(|e| e.to_string()))
                                {
                                    Ok(v) => v,
                                    Err(e) => {
                                        let mut guard = sender.lock().await;
                                        let _ = guard
                                            .send(Message::Text(
                                                json!({
                                                    "type": "error",
                                                    "code": "MLKEM_DECRYPT_ERROR",
                                                    "message": format!("Failed to decrypt chat frame: {}", e)
                                                })
                                                .to_string(),
                                            ))
                                            .await;
                                        continue;
                                    }
                                }
                            }
                            _ => {
                                let mut guard = sender.lock().await;
                                let _ = guard
                                    .send(Message::Text(
                                        json!({
                                            "type": "error",
                                            "code": "MLKEM_REQUIRED",
                                            "message": "Plaintext chat frames are rejected on ML-KEM encrypted sessions"
                                        })
                                        .to_string(),
                                    ))
                                    .await;
                                continue;
                            }
                        }
                    } else {
                        outer
                    };

                    let msg_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    match msg_type {
                        "ping" => {
                            let mut guard = sender.lock().await;
                            let _ = guard
                                .send(Message::Text(
                                    json!({
                                        "type": "pong",
                                        "timestamp": chrono::Utc::now().timestamp_millis()
                                    })
                                    .to_string(),
                                ))
                                .await;
                        }
                        "message" => {
                            let content =
                                val.get("content").and_then(|v| v.as_str()).unwrap_or("");
                            let confirmed =
                                val.get("confirmed").and_then(|v| v.as_bool()).unwrap_or(false);
                            let default_mode = std::env::var("ROUTA_KANBAN_MODE")
                                .unwrap_or_else(|_| "live".to_string());
                            let requested_mode = val
                                .get("mode")
                                .and_then(|v| v.as_str())
                                .unwrap_or(&default_mode);
                            if !content.is_empty() {
                                if let Err(e) = handle_chat_message(
                                    content,
                                    confirmed,
                                    requested_mode,
                                    &token,
                                    &session_id,
                                    &state,
                                    Arc::clone(&sender),
                                )
                                .await
                                {
                                    let err_msg = e.to_string();
                                    tracing::error!("Error handling chat message: {}", err_msg);
                                    let mut guard = sender.lock().await;
                                    let _ = guard
                                        .send(Message::Text(
                                            json!({
                                                "type": "error",
                                                "message": format!("Error: {}", err_msg)
                                            })
                                            .to_string(),
                                        ))
                                        .await;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    ping_task.abort();
    tracing::info!("WebSocket client disconnected");
}

// ── Laya Decision Engine classification state machine ─────────────────────────
#[derive(Debug, Default, Clone)]
struct RecentTurn {
    role: String,
    content: String,
    tier: Option<String>,
}

async fn get_recent_session_history(
    state: &AppState,
    session_id: &str,
    limit: i64,
) -> Vec<RecentTurn> {
    let mut turns = Vec::new();
    if let Some(pg) = &state.pg_pool {
        if let Ok(client) = pg.get().await {
            if let Ok(rows) = client.query(
                "SELECT role, content, metadata FROM conversations WHERE session_id = $1 ORDER BY created_at DESC LIMIT $2",
                &[&session_id, &limit],
            ).await {
                for r in rows {
                    let role: String = r.get(0);
                    let content: String = r.get(1);
                    let meta_val: Option<serde_json::Value> = r.get(2);
                    let tier = meta_val.and_then(|m| m.get("tier").and_then(|t| t.as_str()).map(|s| s.to_string()));
                    turns.push(RecentTurn { role, content, tier });
                }
            }
        }
    } else if let Some(sqlite_pool) = &state.db {
        if let Ok(conn) = sqlite_pool.get() {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT role, content, metadata FROM conversations WHERE session_id = ? ORDER BY created_at DESC LIMIT ?"
            ) {
                let _ = stmt.query_map(rusqlite::params![session_id, limit], |row| {
                    let role: String = row.get(0)?;
                    let content: String = row.get(1)?;
                    let meta_str: Option<String> = row.get(2)?;
                    let tier = meta_str.and_then(|s| {
                        serde_json::from_str::<serde_json::Value>(&s).ok()
                            .and_then(|v| v.get("tier").and_then(|t| t.as_str()).map(|s| s.to_string()))
                    });
                    Ok(RecentTurn { role, content, tier })
                }).map(|rows| {
                    for r in rows.flatten() {
                        turns.push(r);
                    }
                });
            }
        }
    }
    turns
}

fn is_t3_continuation(content: &str, last_assistant_msg: Option<&str>) -> bool {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_lowercase();

    // Explicit tier-reset or search commands
    if lower == "reset" || lower == "clear" || lower.starts_with("search ") || lower.starts_with("who is ") || lower.starts_with("what is ") {
        return false;
    }

    // 1. Direct answer / option selection patterns (e.g. "do the second", "option 1", "yes", "proceed")
    let selection_keywords = [
        "second", "first", "both", "neither", "option", "the second", "the first",
        "yes", "yeah", "yep", "sure", "ok", "okay", "proceed", "continue", "go ahead",
        "just do it", "do it", "do that", "please do", "approved", "confirm",
        "fuller record", "self-description", "full record"
    ];
    for kw in &selection_keywords {
        if lower.contains(kw) {
            return true;
        }
    }

    // 2. References to workspace, project, vault, files, code, credentials, or execution context
    let context_keywords = [
        "vault", "project", "linked", "repo", "file", "code", "script",
        "pdf", "email", "document", "credentials", "smtp", "token", "github",
        "download", "generate", "build", "run", "deploy", "fix", "update", "modify"
    ];
    for kw in &context_keywords {
        if lower.contains(kw) {
            return true;
        }
    }

    // 3. Short responses (<= 15 words) following an assistant question
    let word_count = trimmed.split_whitespace().count();
    if word_count <= 15 {
        if let Some(last_ast) = last_assistant_msg {
            let last_ast_trimmed = last_ast.trim();
            if last_ast_trimmed.ends_with('?') || last_ast_trimmed.contains("Tell me which") || last_ast_trimmed.contains("or ") {
                return true;
            }
        }
    }

    false
}

async fn clear_classification_state(state: &AppState, sid: &str) {
    if let Some(pg) = &state.pg_pool {
        if let Ok(client) = pg.get().await {
            let _ = client.execute("DELETE FROM classification_sessions WHERE session_id = $1", &[&sid]).await;
        }
    } else if let Some(conn) = state.db.as_ref().and_then(|p| p.get().ok()) {
        let _ = conn.execute("DELETE FROM classification_sessions WHERE session_id = ?", [sid]);
    }
}

/// Detects self-contained numeric/pricing comparison prompts (e.g. comparing two quotes/plans with
/// explicit currency or numeric figures) so they route directly to factual Tier 2 instead of stalling
/// in Tier 1.5 clarification loops.
fn is_numeric_pricing_comparison_query(prompt: &str) -> bool {
    let lower = prompt.to_lowercase();
    let has_pricing_or_compare_term = lower.contains("compare")
        || lower.contains("cheapest")
        || lower.contains("lowest cost")
        || lower.contains("least expensive")
        || lower.contains("pricing")
        || lower.contains("price")
        || lower.contains("quote")
        || lower.contains("total cost")
        || lower.contains("winner")
        || lower.contains("better deal")
        || lower.contains("which option")
        || lower.contains("which plan")
        || lower.contains("which vendor")
        || lower.contains("which supplier");
    if !has_pricing_or_compare_term {
        return false;
    }
    let has_currency = prompt.contains('£')
        || prompt.contains('$')
        || prompt.contains('€')
        || lower.contains("gbp")
        || lower.contains("usd")
        || lower.contains("eur");
    let num_re = regex::Regex::new(r"\b\d+(?:,\d{3})*(?:\.\d+)?\b").unwrap();
    let num_count = num_re.find_iter(prompt).count();
    (has_currency && num_count >= 2) || num_count >= 3
}

async fn classify_query_with_state(state: &AppState, session_id: &str, content: &str) -> (Tier, String) {
    // 0. Check for active T3 session continuation
    let recent_turns = get_recent_session_history(state, session_id, 3).await;
    let was_previous_t3 = recent_turns.iter().any(|t| {
        t.tier.as_deref() == Some("T3")
            || t.content.contains("Routa")
            || t.content.contains("Hive Coordinator")
            || t.content.contains("I can write the PDF")
            || t.content.contains("vault context")
            || (t.role == "user" && (
                t.content.to_lowercase().contains("get me a pdf")
                || t.content.to_lowercase().contains("delegate")
                || t.content.to_lowercase().contains("create project")
                || t.content.to_lowercase().contains("build app")
            ))
    });

    let last_assistant_content = recent_turns.iter()
        .find(|t| t.role == "assistant")
        .map(|t| t.content.as_str());

    if was_previous_t3 && is_t3_continuation(content, last_assistant_content) {
        tracing::info!(
            "Session '{}' continuation of active Tier 3 workflow detected for query '{}' -> Retaining Tier 3",
            session_id,
            &content[..content.len().min(60)]
        );
        return (Tier::T3, content.to_string());
    }

    // 1. Retrieve session state from DB if available (PostgreSQL or SQLite)
    let (mut loop_counter, mut original_prompt, mut accumulated_prompt, mut highest_confidence, mut highest_tier) =
        if let Some(pg) = &state.pg_pool {
            if let Ok(client) = pg.get().await {
                if let Ok(Some(row)) = client.query_opt(
                    "SELECT loop_counter, original_prompt, accumulated_prompt, highest_confidence, highest_tier FROM classification_sessions WHERE session_id = $1",
                    &[&session_id],
                ).await {
                    (
                        row.get::<_, i32>(0),
                        row.get::<_, Option<String>>(1),
                        row.get::<_, Option<String>>(2),
                        row.get::<_, f64>(3),
                        row.get::<_, Option<String>>(4),
                    )
                } else {
                    (0, None, None, 0.0, None)
                }
            } else {
                (0, None, None, 0.0, None)
            }
        } else if let Some(conn) = state.db.as_ref().and_then(|p| p.get().ok()) {
            conn.query_row(
                "SELECT loop_counter, original_prompt, accumulated_prompt, highest_confidence, highest_tier FROM classification_sessions WHERE session_id = ?",
                [session_id],
                |row| {
                    Ok((
                        row.get::<_, i32>(0).unwrap_or(0),
                        row.get::<_, Option<String>>(1).ok().flatten(),
                        row.get::<_, Option<String>>(2).ok().flatten(),
                        row.get::<_, f64>(3).unwrap_or(0.0),
                        row.get::<_, Option<String>>(4).ok().flatten(),
                    ))
                },
            ).unwrap_or((0, None, None, 0.0, None))
        } else {
            (0, None, None, 0.0, None)
        };

    // 2. Prepare query prompt for classifier
    let query_prompt = if loop_counter == 0 {
        original_prompt = Some(content.to_string());
        accumulated_prompt = Some(content.to_string());
        content.to_string()
    } else {
        let orig = original_prompt.clone().unwrap_or_else(|| content.to_string());
        let prev_accum = accumulated_prompt.clone().unwrap_or(orig.clone());
        let new_accum = format!("{} Answer: {}", prev_accum, content);
        accumulated_prompt = Some(new_accum.clone());
        new_accum
    };

    let classify_url = format!("{}/classify", state.laya_url);

    let body = match state
        .http_client
        .post(&classify_url)
        .json(&json!({ "query": query_prompt }))
        .send()
        .await
    {
        Ok(resp) => match resp.json::<serde_json::Value>().await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("Laya Engine parse error: {} → defaulting to T2", e);
                json!({ "tier": "T2", "confidence": 1.0 })
            }
        },
        Err(e) => {
            tracing::warn!("Laya Engine unreachable ({}): {} → defaulting to T2", classify_url, e);
            json!({ "tier": "T2", "confidence": 1.0 })
        }
    };

    let tier_str = body.get("tier").and_then(|t| t.as_str()).unwrap_or("T2");
    let confidence = body
        .get("confidence")
        .and_then(|c| c.as_f64())
        .unwrap_or(1.0);

    tracing::info!(
        "Laya Decision Engine: '{}' → {} (conf={:.2}, loop={}, highest_conf={:.2})",
        query_prompt,
        tier_str,
        confidence,
        loop_counter,
        highest_confidence
    );

    let lower_prompt = query_prompt.to_lowercase();
    let is_t3_keyword = lower_prompt.contains("delegate")
        || lower_prompt.contains("jacque")
        || lower_prompt.contains("andor")
        || lower_prompt.contains("mustafa")
        || lower_prompt.contains("coder crew")
        || lower_prompt.contains("create project")
        || lower_prompt.contains("build app")
        || lower_prompt.contains("security audit")
        || lower_prompt.contains("task delegation")
        || lower_prompt.contains("action required")
        || lower_prompt.contains("generate pdf")
        || lower_prompt.contains("get me a pdf")
        || lower_prompt.contains("create pdf")
        || lower_prompt.contains("send email")
        || lower_prompt.contains("send an email");

    let is_deep_research_keyword = lower_prompt.contains("arxiv")
        || lower_prompt.contains("literature")
        || lower_prompt.contains("synthesis")
        || lower_prompt.contains("breakthrough")
        || lower_prompt.contains("comprehensive")
        || lower_prompt.contains("exhaustive")
        || lower_prompt.contains("deep dive")
        || lower_prompt.contains("deep-dive")
        || lower_prompt.contains("scientific")
        || lower_prompt.contains("research paper");

    let has_explicit_url = !extract_urls_from_text(&query_prompt).is_empty();
    let is_structured_retrieval_query = (lower_prompt.contains("supplier")
        || lower_prompt.contains("vendor")
        || lower_prompt.contains("procurement")
        || lower_prompt.contains("publication")
        || lower_prompt.contains(".pdf"))
        && (lower_prompt.contains("list")
            || lower_prompt.contains("extract")
            || lower_prompt.contains("read")
            || lower_prompt.contains("summarize")
            || lower_prompt.contains("entries")
            || lower_prompt.contains("rows")
            || lower_prompt.contains("records")
            || lower_prompt.contains("report")
            || lower_prompt.contains("table"));

    let is_temporal_search = (lower_prompt.contains("current") || lower_prompt.contains("latest"))
        && !is_t3_keyword
        && !is_deep_research_keyword
        && !has_explicit_url;

    let is_pricing_comparison = is_numeric_pricing_comparison_query(&query_prompt)
        && !is_t3_keyword
        && !has_explicit_url;

    let raw_tier = if is_t3_keyword {
        tracing::info!("Delegation/action keyword detected in query → Forcing Tier 3");
        Tier::T3
    } else if has_explicit_url {
        tracing::info!("Explicit URL detected in query → Forcing Tier 2.5 (URL scraping + official format recovery)");
        Tier::T2_5
    } else if is_structured_retrieval_query && matches!(tier_str, "T0" | "T1") {
        tracing::info!("Structured document/record retrieval query classified as {} → Upgrading to Tier 2.5", tier_str);
        Tier::T2_5
    } else if is_pricing_comparison && matches!(tier_str, "T0" | "T1" | "T2") {
        tracing::info!("Concrete numeric/pricing comparison query detected → Routing to Tier 2 (factual calculation + tie verification)");
        Tier::T2
    } else if is_temporal_search {
        tracing::info!("Temporal search keyword ('current'/'latest') detected in query → Forcing Tier 2");
        Tier::T2
    } else {
        match tier_str {
            "T0" | "T1" => Tier::T1,
            "T2"        => Tier::T2,
            "T2.5"      => Tier::T2_5,
            "T3"        => Tier::T3,
            _           => Tier::T2,
        }
    };

    // Update highest confidence & corresponding tier seen so far across loops
    if confidence > highest_confidence {
        highest_confidence = confidence;
        highest_tier = Some(tier_str.to_string());
    }

    // ── DECISION POINT 1: INITIAL CHECK (Confidence >= 0.70 or keyword/URL/pricing comparison) ───────
    if confidence >= 0.70 || is_t3_keyword || is_temporal_search || has_explicit_url || is_structured_retrieval_query || is_pricing_comparison {
        // ── DECISION POINT 2: TIER 2.5 CHECK ────────────────────────────────────
        if raw_tier == Tier::T2_5 {
            // ── DECISION POINT 3: TIER 2.5 CONFIDENCE (Confidence >= 0.90 or explicit URL/retrieval) ─
            if confidence >= 0.90 || has_explicit_url || is_structured_retrieval_query {
                // RESULT: ACCEPT AS TIER 2.5
                clear_classification_state(state, session_id).await;
                (Tier::T2_5, query_prompt)
            } else {
                // STEP 2: DOWNGRADE TO TIER 2 (between 0.70 and 0.90)
                tracing::info!("Tier 2.5 confidence ({:.2}) < 0.90 → Downgrading to Tier 2", confidence);
                clear_classification_state(state, session_id).await;
                (Tier::T2, query_prompt)
            }
        } else {
            // RESULT: ACCEPT PREDICTION (T0, T1, T2, T3)
            clear_classification_state(state, session_id).await;
            (raw_tier, query_prompt)
        }
    } else {
        // ── STEP 3: TRIGGER CLARIFYING QUESTION (TIER 1.5) ──────────────────────
        loop_counter += 1;
        tracing::info!(
            "Low confidence ({:.2} < 0.70) on {} → Tier 1.5 Clarification (Loop {}/3)",
            confidence,
            tier_str,
            loop_counter
        );

        // ── DECISION POINT 4: MAX LOOPS (Loop Counter <= 3) ─────────────────────
        if loop_counter <= 3 {
            // STEP 4: COLLECT ANSWER (Save state to DB for next turn)
            if let Some(pg) = &state.pg_pool {
                if let Ok(client) = pg.get().await {
                    let _ = client.execute(
                        "INSERT INTO classification_sessions (session_id, loop_counter, original_prompt, accumulated_prompt, highest_confidence, highest_tier)
                         VALUES ($1, $2, $3, $4, $5, $6)
                         ON CONFLICT (session_id) DO UPDATE SET
                             loop_counter = EXCLUDED.loop_counter,
                             original_prompt = EXCLUDED.original_prompt,
                             accumulated_prompt = EXCLUDED.accumulated_prompt,
                             highest_confidence = EXCLUDED.highest_confidence,
                             highest_tier = EXCLUDED.highest_tier",
                        &[
                            &session_id,
                            &loop_counter,
                            &original_prompt,
                            &accumulated_prompt,
                            &highest_confidence,
                            &highest_tier.as_deref().unwrap_or("T2"),
                        ],
                    ).await;
                }
            } else if let Some(conn) = state.db.as_ref().and_then(|p| p.get().ok()) {
                let _ = conn.execute(
                    "INSERT OR REPLACE INTO classification_sessions (session_id, loop_counter, original_prompt, accumulated_prompt, highest_confidence, highest_tier) VALUES (?, ?, ?, ?, ?, ?)",
                    (
                        session_id,
                        loop_counter,
                        original_prompt.as_deref(),
                        accumulated_prompt.as_deref(),
                        highest_confidence,
                        highest_tier.as_deref().unwrap_or("T2"),
                    ),
                );
            }
            (Tier::T1_5, query_prompt)
        } else {
            // ── DECISION POINT 5: FINAL CONFIDENCE CHECK (Highest Confidence >= 0.50)
            if highest_confidence >= 0.50 {
                // RESULT: USE HIGHEST CONFIDENCE
                let selected_tier_str = highest_tier.unwrap_or_else(|| "T2".to_string());
                tracing::info!(
                    "Max loops exceeded (3) → Accepting highest confidence tier {} ({:.2})",
                    selected_tier_str,
                    highest_confidence
                );
                clear_classification_state(state, session_id).await;
                let resolved_tier = match selected_tier_str.as_str() {
                    "T0" | "T1" => Tier::T1,
                    "T2"        => Tier::T2,
                    "T2.5"      => Tier::T2_5,
                    "T3"        => Tier::T3,
                    _           => Tier::T2,
                };
                (resolved_tier, query_prompt)
            } else {
                // ── STEP 5: TIER 0 - FULL SYSTEM RESET ──────────────────────────
                tracing::warn!(
                    "Max loops exceeded (3) and highest confidence ({:.2}) < 0.50 → STEP 5: TIER 0 FULL SYSTEM RESET",
                    highest_confidence
                );
                clear_classification_state(state, session_id).await;
                (Tier::T0, content.to_string())
            }
        }
    }
}

// ── Ollama helpers ────────────────────────────────────────────────────────────
#[allow(dead_code)]
fn ollama_chat_url(state: &AppState) -> String {
    format!("{}/api/chat", state.ollama_url)
}

#[allow(dead_code)]
fn ollama_auth(state: &AppState) -> Option<String> {
    if state.enable_ollama_cloud {
        state
            .ollama_api_key
            .clone()
            .map(|k| format!("Bearer {}", k))
    } else {
        None
    }
}

fn resolve_tier1_model(state: &AppState) -> String {
    if state.enable_ollama_cloud {
        state
            .ollama_cloud_model
            .clone()
            .unwrap_or_else(|| state.tier1_model.clone())
    } else {
        state.tier1_model.clone()
    }
}

async fn ollama_chat(
    client: &reqwest::Client,
    url: &str,
    model: &str,
    messages: &[serde_json::Value],
    num_predict: u32,
    temperature: f64,
    auth: Option<&str>,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let payload = json!({
        "model": model,
        "messages": messages,
        "stream": false,
        "options": { "num_predict": num_predict, "temperature": temperature }
    });

    let mut req = client.post(url).header("Content-Type", "application/json");
    if let Some(a) = auth {
        req = req.header("Authorization", a);
    }

    let resp = req.json(&payload).send().await?;
    if !resp.status().is_success() {
        let err = resp.text().await?;
        return Err(format!("Ollama error: {}", err).into());
    }

    let body: serde_json::Value = resp.json().await?;
    let content = body
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    Ok(content)
}

async fn ollama_stream_to_ws(
    client: &reqwest::Client,
    url: &str,
    model: &str,
    messages: &[serde_json::Value],
    num_predict: u32,
    temperature: f64,
    auth: Option<&str>,
    ws_sender: WsSender,
    tier_label: &str,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let payload = json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "options": { "num_predict": num_predict, "temperature": temperature }
    });

    let mut req = client.post(url).header("Content-Type", "application/json");
    if let Some(a) = auth {
        req = req.header("Authorization", a);
    }

    let response = req.json(&payload).send().await?;
    if !response.status().is_success() {
        let err = response.text().await?;
        return Err(format!("Ollama stream error: {}", err).into());
    }

    {
        let mut guard = ws_sender.lock().await;
        guard
            .send(Message::Text(
                json!({ "type": "chunk_reset" }).to_string(),
            ))
            .await?;
    }

    let mut stream = response.bytes_stream();
    let mut buffer = String::new();
    let mut full_response = String::new();

    'outer: while let Some(chunk_result) = stream.next().await {
        let chunk = chunk_result?;
        let text = String::from_utf8_lossy(&chunk);
        buffer.push_str(&text);

        while let Some(line_end_idx) = buffer.find('\n') {
            let line = buffer[..line_end_idx].trim().to_string();
            buffer.drain(..=line_end_idx);

            if line.is_empty() {
                continue;
            }

            if let Ok(json_data) = serde_json::from_str::<serde_json::Value>(&line) {
                if json_data
                    .get("done")
                    .and_then(|d| d.as_bool())
                    .unwrap_or(false)
                {
                    break 'outer;
                }

                if let Some(content_delta) = json_data
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(|c| c.as_str())
                {
                    if !content_delta.is_empty() {
                        full_response.push_str(content_delta);
                        let mut guard = ws_sender.lock().await;
                        guard
                            .send(Message::Text(
                                json!({
                                    "type": "chunk",
                                    "content": content_delta
                                })
                                .to_string(),
                            ))
                            .await?;
                    }
                }
            }
        }
    }

    {
        let mut guard = ws_sender.lock().await;
        guard
            .send(Message::Text(
                json!({
                    "type": "done",
                    "full_response": full_response,
                    "tier": tier_label
                })
                .to_string(),
            ))
            .await?;
    }

    Ok(full_response)
}

struct LlmConfig {
    url: String,
    auth: Option<String>,
    model: String,
    is_openrouter: bool,
}

fn resolve_llm_config(state: &AppState, override_model: Option<&str>) -> LlmConfig {
    if state.development {
        // Use Ollama Cloud only
        let url = std::env::var("CLOUD_OLLAMA_BASE_URL")
            .unwrap_or_else(|_| "https://api.ollama.com".to_string());
        let auth = state.ollama_api_key.clone().map(|k| format!("Bearer {}", k));
        let model = override_model.map(|s| s.to_string())
            .or_else(|| state.ollama_cloud_model.clone())
            .unwrap_or_else(|| state.tier1_model.clone());
        LlmConfig {
            url: format!("{}/api/chat", url),
            auth,
            model,
            is_openrouter: false,
        }
    } else {
        // Try OpenRouter if API key exists
        if let Ok(key) = std::env::var("OPENROUTER_API_KEY") {
            if !key.trim().is_empty() {
                return LlmConfig {
                    url: "https://openrouter.ai/api/v1/chat/completions".to_string(),
                    auth: Some(format!("Bearer {}", key)),
                    model: "openai/gpt-oss-safeguard-20b".to_string(),
                    is_openrouter: true,
                };
            }
        }
        // Fallback to local Ollama
        let url = std::env::var("LOCAL_OLLAMA_BASE_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string());
        let model = override_model.map(|s| s.to_string())
            .unwrap_or_else(|| state.tier1_model.clone());
        LlmConfig {
            url: format!("{}/api/chat", url),
            auth: None,
            model,
            is_openrouter: false,
        }
    }
}

async fn parse_openai_stream(
    response: reqwest::Response,
    ws_sender: WsSender,
    tier_label: &str,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    {
        let mut guard = ws_sender.lock().await;
        guard
            .send(Message::Text(
                json!({ "type": "chunk_reset" }).to_string(),
            ))
            .await?;
    }

    let mut stream = response.bytes_stream();
    let mut buffer = String::new();
    let mut full_response = String::new();

    while let Some(chunk_result) = stream.next().await {
        let chunk = chunk_result?;
        let text = String::from_utf8_lossy(&chunk);
        buffer.push_str(&text);

        while let Some(line_end_idx) = buffer.find('\n') {
            let line = buffer[..line_end_idx].trim().to_string();
            buffer.drain(..=line_end_idx);

            if line.is_empty() {
                continue;
            }

            let data_part = if line.starts_with("data:") {
                line["data:".len()..].trim()
            } else {
                &line
            };

            if data_part == "[DONE]" {
                break;
            }

            if let Ok(json_data) = serde_json::from_str::<serde_json::Value>(data_part) {
                if let Some(choices) = json_data.get("choices").and_then(|c| c.as_array()) {
                    if let Some(first_choice) = choices.first() {
                        if let Some(delta) = first_choice.get("delta") {
                            if let Some(text_delta) = delta.get("content").and_then(|c| c.as_str()) {
                                if !text_delta.is_empty() {
                                    full_response.push_str(text_delta);
                                    let mut guard = ws_sender.lock().await;
                                    guard
                                        .send(Message::Text(
                                            json!({
                                                "type":    "chunk",
                                                "content": text_delta
                                            })
                                            .to_string(),
                                        ))
                                        .await?;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    {
        let mut guard = ws_sender.lock().await;
        guard
            .send(Message::Text(
                json!({
                    "type":          "done",
                    "full_response": full_response,
                    "tier":          tier_label
                })
                .to_string(),
            ))
            .await?;
    }

    Ok(full_response)
}

async fn execute_llm_stream(
    state: &AppState,
    config: &LlmConfig,
    messages: &[serde_json::Value],
    num_predict: u32,
    temperature: f64,
    ws_sender: WsSender,
    tier_label: &str,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    if config.is_openrouter {
        let payload = json!({
            "model": &config.model,
            "messages": messages,
            "stream": true,
            "temperature": temperature,
            "provider": {
                "zdr": true
            }
        });

        let mut req = state.http_client.post(&config.url)
            .header("Content-Type", "application/json")
            .header("HTTP-Referer", "http://localhost:3333")
            .header("X-Title", "Nefertiti");

        if let Some(auth) = &config.auth {
            req = req.header("Authorization", auth);
        }

        match req.json(&payload).send().await {
            Ok(response) if response.status().is_success() => {
                return parse_openai_stream(response, ws_sender, tier_label).await;
            }
            err_res => {
                let err_msg = match err_res {
                    Ok(r) => format!("status: {}, body: {}", r.status(), r.text().await.unwrap_or_default()),
                    Err(e) => e.to_string(),
                };
                tracing::warn!("OpenRouter stream failed ({}) — falling back to local Ollama", err_msg);
            }
        }

        // Fallback to local Ollama
        let local_url = std::env::var("LOCAL_OLLAMA_BASE_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string()) + "/api/chat";
        let local_model = resolve_tier1_model(state);
        return ollama_stream_to_ws(
            &state.http_client,
            &local_url,
            &local_model,
            messages,
            num_predict,
            temperature,
            None,
            ws_sender,
            tier_label,
        ).await;
    } else {
        return ollama_stream_to_ws(
            &state.http_client,
            &config.url,
            &config.model,
            messages,
            num_predict,
            temperature,
            config.auth.as_deref(),
            ws_sender,
            tier_label,
        ).await;
    }
}

async fn execute_llm_non_stream(
    state: &AppState,
    config: &LlmConfig,
    messages: &[serde_json::Value],
    num_predict: u32,
    temperature: f64,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    if config.is_openrouter {
        let payload = json!({
            "model": &config.model,
            "messages": messages,
            "stream": false,
            "temperature": temperature,
            "provider": {
                "zdr": true
            }
        });

        let mut req = state.http_client.post(&config.url)
            .header("Content-Type", "application/json")
            .header("HTTP-Referer", "http://localhost:3333")
            .header("X-Title", "Nefertiti");

        if let Some(auth) = &config.auth {
            req = req.header("Authorization", auth);
        }

        match req.json(&payload).send().await {
            Ok(response) if response.status().is_success() => {
                let json_res: serde_json::Value = response.json().await?;
                if let Some(content) = json_res
                    .get("choices")
                    .and_then(|c| c.as_array())
                    .and_then(|c| c.first())
                    .and_then(|f| f.get("message"))
                    .and_then(|m| m.get("content"))
                    .and_then(|c| c.as_str())
                {
                    return Ok(content.to_string());
                }
            }
            err_res => {
                let err_msg = match err_res {
                    Ok(r) => format!("status: {}, body: {}", r.status(), r.text().await.unwrap_or_default()),
                    Err(e) => e.to_string(),
                };
                tracing::warn!("OpenRouter non-stream failed ({}) — falling back to local Ollama", err_msg);
            }
        }

        // Fallback to local Ollama
        let local_url = std::env::var("LOCAL_OLLAMA_BASE_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string()) + "/api/chat";
        let local_model = resolve_tier1_model(state);
        return ollama_chat(
            &state.http_client,
            &local_url,
            &local_model,
            messages,
            num_predict,
            temperature,
            None,
        ).await;
    } else {
        return ollama_chat(
            &state.http_client,
            &config.url,
            &config.model,
            messages,
            num_predict,
            temperature,
            config.auth.as_deref(),
        ).await;
    }
}

/// Contextualize conversational follow-ups into standalone web search queries using fast LLM rewriting
async fn contextualize_search_query(
    state: &AppState,
    history: &[serde_json::Value],
    current_message: &str,
) -> String {
    let trimmed = current_message.trim();
    if history.is_empty() {
        return trimmed.to_string();
    }

    let word_count = trimmed.split_whitespace().count();
    let lower = trimmed.to_lowercase();
    let is_likely_followup = word_count <= 10
        || lower.contains("again")
        || lower.contains("wrong")
        || lower.contains("inaccurate")
        || lower.contains("who is he")
        || lower.contains("who is she")
        || lower.contains("what about")
        || lower.contains("why")
        || lower.contains("how about")
        || lower.contains("tell me more")
        || lower.contains("retry");

    if !is_likely_followup && word_count > 15 {
        return trimmed.to_string();
    }

    // Extract recent conversational context (up to last 6 messages)
    let mut history_snippet = String::new();
    let start_idx = if history.len() > 6 { history.len() - 6 } else { 0 };
    for msg in &history[start_idx..] {
        let role = msg.get("role").and_then(|r| r.as_str()).unwrap_or("user");
        let text = msg.get("content").and_then(|c| c.as_str()).unwrap_or("");
        if !text.trim().is_empty() {
            let role_label = if role == "assistant" { "AI" } else { "User" };
            let truncated: String = text.chars().take(200).collect();
            history_snippet.push_str(&format!("{}: {}\n", role_label, truncated.trim()));
        }
    }

    if history_snippet.trim().is_empty() {
        return trimmed.to_string();
    }

    let rewrite_prompt = format!(
        "Given the recent conversation history and the latest user message, write a standalone web search engine query that captures the actual subject of interest. Output ONLY the search query keywords. Do NOT include quotes, explanations, prefixes, or conversational filler.\n\nConversation History:\n{}\nLatest User Message: {}\n\nStandalone Search Query:",
        history_snippet, trimmed
    );

    let llm_config = resolve_llm_config(state, None);
    let messages = vec![
        json!({
            "role": "system",
            "content": "You are a web search query generator. Output ONLY a concise, standalone search query for Google or Firecrawl without quotes or punctuation."
        }),
        json!({
            "role": "user",
            "content": rewrite_prompt
        })
    ];

    match execute_llm_non_stream(state, &llm_config, &messages, 60, 0.1).await {
        Ok(rewritten) => {
            let cleaned = rewritten.trim()
                .trim_matches(|c| c == '"' || c == '\'' || c == '`')
                .replace("Search Query:", "")
                .replace("Query:", "")
                .replace("Standalone Search Query:", "")
                .trim()
                .to_string();

            if !cleaned.is_empty() && cleaned.len() < 200 {
                tracing::info!("🔍 [Query Rewriter] Contextualized search query (orig_len={} -> rewritten_len={})", trimmed.len(), cleaned.len());
                cleaned
            } else {
                trimmed.to_string()
            }
        }
        Err(e) => {
            tracing::warn!("Failed to contextualize search query ({}). Falling back to raw message.", e);
            trimmed.to_string()
        }
    }
}

fn extract_urls_from_text(text: &str) -> Vec<String> {
    let re = regex::Regex::new(r#"https?://[^\s<>\]\)"']+"#).unwrap();
    let mut urls = Vec::new();
    for m in re.find_iter(text) {
        let cleaned = m
            .as_str()
            .trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | ')' | ']' | '>' | '"' | '\''))
            .to_string();
        if !cleaned.is_empty() && !urls.contains(&cleaned) {
            urls.push(cleaned);
        }
    }
    urls
}

fn extract_expected_record_count(text: &str) -> Option<usize> {
    let patterns = [
        r"(?i)\b(\d{1,5})\s+(?:expected\s+)?(?:supplier|vendor|procurement|contract|award)\s*(?:rows?|entries|records?|items?|suppliers?|vendors?)?\b",
        r"(?i)\b(?:top|all|first|at\s+least|expected|against)\s+(\d{1,5})\s+(?:expected\s+)?(?:supplier|vendor|procurement|rows?|entries|records?|items?|suppliers?|vendors?)\b",
        r"(?i)\b(\d{1,5})\s+expected\s+(?:rows?|entries|records?|suppliers?|vendors?)\b",
    ];
    for pat in patterns {
        if let Ok(re) = regex::Regex::new(pat) {
            if let Some(cap) = re.captures(text) {
                if let Some(num_str) = cap.get(1).map(|m| m.as_str()) {
                    if let Ok(n) = num_str.parse::<usize>() {
                        if n > 0 {
                            return Some(n);
                        }
                    }
                }
            }
        }
    }
    None
}

fn format_retrieval_diagnostics_note(
    target: &str,
    diag: &serde_json::Value,
    fallback_expected: Option<usize>,
) -> String {
    let browsing_available = diag.get("browsing_available").and_then(|v| v.as_bool()).unwrap_or(false);
    let backends: Vec<String> = diag
        .get("browsing_backends")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let request_attempted = diag.get("request_attempted").and_then(|v| v.as_bool()).unwrap_or(false);
    let source_loaded = diag.get("source_loaded").and_then(|v| v.as_bool()).unwrap_or(false);
    let extraction_succeeded = diag.get("extraction_succeeded").and_then(|v| v.as_bool()).unwrap_or(false);
    let selected_format = diag.get("selected_format").and_then(|v| v.as_str()).unwrap_or("none");
    let failure_stage = diag.get("failure_stage").and_then(|v| v.as_str()).unwrap_or("none");
    let failure_reason = diag.get("failure_reason").and_then(|v| v.as_str()).unwrap_or("");
    let expected = diag
        .get("expected_records")
        .and_then(|v| v.as_u64())
        .map(|v| v as usize)
        .or(fallback_expected);
    let verified = diag
        .get("verified_records_count")
        .and_then(|v| v.as_u64())
        .map(|v| v as usize);
    let missing = diag
        .get("missing_records_count")
        .and_then(|v| v.as_u64())
        .map(|v| v as usize)
        .or_else(|| match (expected, verified) {
            (Some(e), Some(v)) => Some(e.saturating_sub(v)),
            (Some(e), None) if !extraction_succeeded => Some(e),
            _ => None,
        });

    let mut alt_summary = Vec::new();
    if let Some(alts) = diag.get("alternate_formats_tried").and_then(|v| v.as_array()) {
        for alt in alts {
            let fmt = alt.get("format").and_then(|v| v.as_str()).unwrap_or("unknown");
            let url = alt.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let loaded = alt.get("source_loaded").and_then(|v| v.as_bool()).unwrap_or(false);
            let extracted = alt.get("extraction_succeeded").and_then(|v| v.as_bool()).unwrap_or(false);
            let status = alt
                .get("http_status")
                .and_then(|v| v.as_u64())
                .map(|s| format!("HTTP {}", s))
                .unwrap_or_else(|| "no HTTP status".to_string());
            alt_summary.push(format!(
                "{} ({}) -> loaded={}, extracted={}, {}",
                fmt, url, loaded, extracted, status
            ));
        }
    }

    let mut lines = vec![
        format!("- Target: {}", target),
        format!(
            "- Browsing available: {} (backends: {})",
            browsing_available,
            if backends.is_empty() { "none".to_string() } else { backends.join(", ") }
        ),
        format!("- Request attempted: {}", request_attempted),
        format!("- Source loaded: {}", source_loaded),
        format!("- Extraction succeeded: {} (selected_format={})", extraction_succeeded, selected_format),
    ];
    if !alt_summary.is_empty() {
        lines.push(format!("- Alternate official formats tried: {}", alt_summary.join("; ")));
    }
    if let Some(exp) = expected {
        let ver = verified.unwrap_or(0);
        let mis = missing.unwrap_or_else(|| exp.saturating_sub(ver));
        lines.push(format!(
            "- Record completeness: {} verified of {} expected ({} missing)",
            ver, exp, mis
        ));
    }
    if failure_stage != "none" || !failure_reason.is_empty() {
        lines.push(format!(
            "- Diagnostic status: stage={}, detail={}",
            failure_stage,
            if failure_reason.is_empty() { "none" } else { failure_reason }
        ));
    }
    lines.join("\n")
}

async fn request_t3_session_plan(
    state: &AppState,
    prompt: &str,
    user_name: &str,
    mode: &str,
) -> Option<PendingT3SessionPlan> {
    let url = format!("{}/api/v1/t3/plan", routa_gateway_base_url());
    let payload = json!({
        "prompt": prompt,
        "user_name": user_name,
        "mode": if mode.eq_ignore_ascii_case("debug") { "debug" } else { "debug" },
        "use_llm": false,
        "ephemeral": false,
    });
    let resp = state
        .http_client
        .post(&url)
        .timeout(std::time::Duration::from_secs(8))
        .json(&payload)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: Value = resp.json().await.ok()?;
    let plan_id = val.get("plan_id")?.as_str()?.trim().to_string();
    if plan_id.is_empty() {
        return None;
    }
    let cards = val
        .get("cards")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let chat_proposal = val
        .get("chat_proposal")
        .and_then(|v| v.as_str())
        .unwrap_or("Proposed atomic task plan is ready. Reply to approve, revise, or cancel.")
        .to_string();
    Some(PendingT3SessionPlan {
        plan_id,
        original_prompt: prompt.to_string(),
        cards,
        chat_proposal,
    })
}

async fn submit_t3_session_plan_feedback(
    state: &AppState,
    plan_id: &str,
    message: &str,
    user_name: &str,
) -> Option<Value> {
    let url = format!("{}/api/v1/t3/plan/{}/feedback", routa_gateway_base_url(), plan_id);
    let payload = json!({
        "message": message,
        "user_name": user_name,
        "auto_execute": false,
    });
    let resp = state
        .http_client
        .post(&url)
        .timeout(std::time::Duration::from_secs(8))
        .json(&payload)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<Value>().await.ok()
}

// ── Main chat dispatcher ──────────────────────────────────────────────────────
async fn handle_chat_message(
    content: &str,
    confirmed: bool,
    kanban_mode: &str,
    token: &str,
    session_id: &str,
    state: &AppState,
    ws_sender: WsSender,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // 0. Check if this session has a pending Coordinator/Session T3 plan awaiting natural-language feedback/approval
    let mut nl_approved_plan: Option<PendingT3SessionPlan> = None;
    if !confirmed {
        let active_plan_opt = {
            let guard = state.pending_t3_plans.lock().await;
            guard.get(session_id).cloned()
        };
        if let Some(active_plan) = active_plan_opt {
            let uname = get_user_full_name(state, token).await;
            if let Some(fb_val) = submit_t3_session_plan_feedback(state, &active_plan.plan_id, content, &uname).await {
                let intent = fb_val.get("intent").and_then(|v| v.as_str()).unwrap_or("revise");
                if intent == "cancel" {
                    state.pending_t3_plans.lock().await.remove(session_id);
                    let cancel_text = fb_val
                        .get("chat_proposal")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Plan cancelled. No Kanban cards were created.")
                        .to_string();
                    let u_id = Uuid::new_v4().to_string();
                    let a_id = Uuid::new_v4().to_string();
                    save_conversation_msg(state, &u_id, token, session_id, "user", content, "text", Some(json!({ "tier": "T3" }))).await;
                    save_conversation_msg(state, &a_id, token, session_id, "assistant", &cancel_text, "text", Some(json!({ "tier": "T3" }))).await;
                    let mut guard = ws_sender.lock().await;
                    let _ = guard.send(Message::Text(json!({ "type": "tier", "tier": "T3" }).to_string())).await;
                    let _ = guard.send(Message::Text(json!({ "type": "chunk_reset" }).to_string())).await;
                    let _ = guard.send(Message::Text(json!({ "type": "chunk", "content": cancel_text }).to_string())).await;
                    let _ = guard.send(Message::Text(json!({ "type": "done", "full_response": cancel_text, "tier": "T3" }).to_string())).await;
                    return Ok(());
                } else if intent == "approve" {
                    state.pending_t3_plans.lock().await.remove(session_id);
                    nl_approved_plan = Some(active_plan);
                } else {
                    let revised_cards = fb_val
                        .get("cards")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_else(|| active_plan.cards.clone());
                    let revised_proposal = fb_val
                        .get("chat_proposal")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&active_plan.chat_proposal)
                        .to_string();
                    let updated_plan = PendingT3SessionPlan {
                        plan_id: active_plan.plan_id.clone(),
                        original_prompt: active_plan.original_prompt.clone(),
                        cards: revised_cards.clone(),
                        chat_proposal: revised_proposal.clone(),
                    };
                    state.pending_t3_plans.lock().await.insert(session_id.to_string(), updated_plan);
                    let u_id = Uuid::new_v4().to_string();
                    let a_id = Uuid::new_v4().to_string();
                    save_conversation_msg(state, &u_id, token, session_id, "user", content, "text", Some(json!({ "tier": "T3" }))).await;
                    save_conversation_msg(state, &a_id, token, session_id, "assistant", &revised_proposal, "text", Some(json!({ "tier": "T3" }))).await;
                    let mut guard = ws_sender.lock().await;
                    let _ = guard.send(Message::Text(json!({ "type": "tier", "tier": "T3" }).to_string())).await;
                    let _ = guard.send(Message::Text(json!({ "type": "chunk_reset" }).to_string())).await;
                    let _ = guard.send(Message::Text(json!({ "type": "chunk", "content": revised_proposal }).to_string())).await;
                    let _ = guard.send(Message::Text(json!({ "type": "done", "full_response": revised_proposal, "tier": "T3" }).to_string())).await;
                    let _ = guard.send(Message::Text(json!({
                        "type": "confirmation_required",
                        "tier": "T3",
                        "originalContent": active_plan.original_prompt,
                        "planId": active_plan.plan_id,
                        "cards": revised_cards,
                        "chatProposal": revised_proposal,
                    }).to_string())).await;
                    return Ok(());
                }
            }
        }
    }

    let effective_confirmed = confirmed || nl_approved_plan.is_some();
    let recent_turns = get_recent_session_history(state, session_id, 3).await;
    let was_previous_t3 = recent_turns.iter().any(|t| {
        t.tier.as_deref() == Some("T3")
            || t.content.contains("Routa")
            || t.content.contains("Hive Coordinator")
            || t.content.contains("I can write the PDF")
            || t.content.contains("vault context")
            || (t.role == "user" && (
                t.content.to_lowercase().contains("get me a pdf")
                || t.content.to_lowercase().contains("delegate")
                || t.content.to_lowercase().contains("create project")
                || t.content.to_lowercase().contains("build app")
            ))
    });

    let last_assistant_content = recent_turns.iter()
        .find(|t| t.role == "assistant")
        .map(|t| t.content.as_str());

    let is_t3_cont = was_previous_t3 && is_t3_continuation(content, last_assistant_content);

    let (tier, effective_prompt) = if let Some(ref approved) = nl_approved_plan {
        (Tier::T3, approved.original_prompt.clone())
    } else if is_t3_cont {
        tracing::info!(
            "▶ [{}] Active Tier 3 session continuation detected -> Retaining Tier 3",
            &content[..content.len().min(60)]
        );
        (Tier::T3, content.to_string())
    } else {
        classify_query_with_state(state, session_id, content).await
    };

    let tier_label = match &tier {
        Tier::T0   => "T0",
        Tier::T1   => "T1",
        Tier::T1_5 => "T1.5",
        Tier::T2   => "T2",
        Tier::T2_5 => "T2.5",
        Tier::T3   => "T3",
    };

    tracing::info!("▶ Routing request (content_len={}) to {}", content.len(), tier_label);

    let requires_confirmation = matches!(tier, Tier::T3) && !effective_confirmed && !is_t3_cont;

    let msg_id = Uuid::new_v4().to_string();
    
    if !requires_confirmation {
        // Charge balance according to tier (Dynamic Pricing)
        let cost = match &tier {
            Tier::T0 => 0.00,
            Tier::T1 => 0.01,
            Tier::T1_5 => 0.01,
            Tier::T2 => 0.05,
            Tier::T2_5 => 0.10,
            Tier::T3 => 0.25,
        };
        let _ = deduct_user_balance(state, token, cost, &format!("Tier {} chat execution", tier_label)).await;

        // Save user message to database
        save_conversation_msg(state, &msg_id, token, session_id, "user", content, "text", Some(json!({ "tier": tier_label }))).await;
    }

    // Retrieve user name for prompt interpolation
    let user_name = get_user_full_name(state, token).await;

    let system_t1 = SYSTEM_T1.replace("{USER_NAME}", &user_name);
    let system_t1_5 = SYSTEM_T1_5.replace("{USER_NAME}", &user_name);
    let system_t2_ack = SYSTEM_T2_ACK.replace("{USER_NAME}", &user_name);
    let system_t2_bg = SYSTEM_T2_BACKGROUND.replace("{USER_NAME}", &user_name);
    let system_t2_5_bg = SYSTEM_T2_5_BACKGROUND.replace("{USER_NAME}", &user_name);
    let sanitized_token = sanitize_folder_name(token);
    let accounts_base_dir = std::env::var("NEFERTITI_ACCOUNTS_DIR")
        .unwrap_or_else(|_| "./data/nefertiti_accounts".to_string());
    let user_docs_path = format!("{}/{}", accounts_base_dir.trim_end_matches('/'), sanitized_token);
    let _system_t3 = format!(
        "{} IMPORTANT: All files you create, modify, or read MUST be located inside the user's isolated workspace directory: {}. Do NOT save files to /root or any other directory. Ensure this directory is created first if it does not exist (using standard terminal tools, e.g. mkdir -p). You must perform all execution steps and tests inside this directory.",
        SYSTEM_T3.replace("{USER_NAME}", &user_name),
        user_docs_path
    );

    // Retrieve previous conversation context
    let history_messages = load_chat_history(state, token, session_id, &msg_id).await;
    tracing::info!("Loaded history messages: {}", history_messages.len());

    {
        let mut guard = ws_sender.lock().await;
        let _ = guard
            .send(Message::Text(
                json!({ "type": "tier", "tier": tier_label }).to_string(),
            ))
            .await;
    }

    match tier {
        Tier::T0 => {
            tracing::warn!("🔄 T0 → Full System Reset for session {}", session_id);

            // 1. Send reset notification to user via WebSocket
            let reset_text = "System is really confused. Please rephrase.";
            let mut guard = ws_sender.lock().await;
            let _ = guard
                .send(Message::Text(
                    json!({ "type": "token", "content": reset_text }).to_string(),
                ))
                .await;
            let _ = guard
                .send(Message::Text(
                    json!({ "type": "done", "tier": "T0" }).to_string(),
                ))
                .await;

            // 2. CLEAR ALL PREVIOUS CONTEXT for this session
            if let Some(pg) = &state.pg_pool {
                if let Ok(client) = pg.get().await {
                    let _ = client.execute("DELETE FROM conversations WHERE session_id = $1", &[&session_id]).await;
                    let _ = client.execute("DELETE FROM classification_sessions WHERE session_id = $1", &[&session_id]).await;
                }
            } else if let Some(sqlite_pool) = &state.db {
                if let Ok(conn) = sqlite_pool.get() {
                    let _ = conn.execute("DELETE FROM conversations WHERE session_id = ?", [session_id]);
                    let _ = conn.execute("DELETE FROM classification_sessions WHERE session_id = ?", [session_id]);
                }
            }

            // 3. Log assistant reset message
            let resp_id = Uuid::new_v4().to_string();
            save_conversation_msg(state, &resp_id, token, session_id, "assistant", reset_text, "text", Some(json!({ "tier": "T0" }))).await;

            return Ok(());
        }

        Tier::T1 => {
            let llm_config = resolve_llm_config(state, None);
            tracing::info!("💻 T1 → execute_llm_stream (model={})", llm_config.model);
            let mut messages = vec![json!({ "role": "system", "content": system_t1 })];
            messages.extend(history_messages.clone());
            messages.push(json!({ "role": "user",   "content": &effective_prompt }));
            let raw_response = execute_llm_stream(
                state,
                &llm_config,
                &messages,
                1000,
                0.5,
                Arc::clone(&ws_sender),
                "T1",
            )
            .await?;

            // Guardrails + deterministic output/tie-consistency verification on T1
            let mut response_text = match evaluate_guardrails(state, &effective_prompt, &raw_response, None, "T1").await {
                Ok(eval_res) => {
                    if eval_res.status == "RETRY_REFINEMENT" {
                        if let Some(ref retry_instruction) = eval_res.retry_prompt {
                            let mut retry_messages = messages.clone();
                            retry_messages.push(json!({ "role": "assistant", "content": &raw_response }));
                            retry_messages.push(json!({ "role": "user", "content": retry_instruction }));
                            execute_llm_non_stream(state, &llm_config, &retry_messages, 1000, 0.2)
                                .await
                                .unwrap_or(eval_res.filtered_content)
                        } else {
                            eval_res.filtered_content
                        }
                    } else if !eval_res.filtered_content.is_empty() {
                        eval_res.filtered_content
                    } else {
                        raw_response.clone()
                    }
                }
                Err(_) => raw_response.clone(),
            };
            response_text = enforce_output_discipline(&effective_prompt, &response_text);

            if response_text != raw_response {
                let mut guard = ws_sender.lock().await;
                let _ = guard
                    .send(Message::Text(
                        json!({
                            "type": "done",
                            "full_response": &response_text,
                            "tier": "T1"
                        })
                        .to_string(),
                    ))
                    .await;
            }

            let resp_id = Uuid::new_v4().to_string();
            save_conversation_msg(state, &resp_id, token, session_id, "assistant", &response_text, "text", Some(json!({ "tier": "T1" }))).await;
        }

        Tier::T1_5 => {
            let llm_config = resolve_llm_config(state, None);
            tracing::info!("💻 T1.5 → execute_llm_stream (clarification + guardrails, model={})", llm_config.model);
            let mut messages = vec![json!({ "role": "system", "content": system_t1_5 })];
            messages.extend(history_messages.clone());
            messages.push(json!({ "role": "user",   "content": &effective_prompt }));
            let raw_response = execute_llm_stream(
                state,
                &llm_config,
                &messages,
                1000,
                0.3,
                Arc::clone(&ws_sender),
                "T1.5",
            )
            .await?;

            // Guardrails + deterministic output/tie-consistency verification on T1.5
            let mut response_text = match evaluate_guardrails(state, &effective_prompt, &raw_response, None, "T1.5").await {
                Ok(eval_res) => {
                    if eval_res.status == "RETRY_REFINEMENT" {
                        if let Some(ref retry_instruction) = eval_res.retry_prompt {
                            let mut retry_messages = messages.clone();
                            retry_messages.push(json!({ "role": "assistant", "content": &raw_response }));
                            retry_messages.push(json!({ "role": "user", "content": retry_instruction }));
                            execute_llm_non_stream(state, &llm_config, &retry_messages, 1000, 0.2)
                                .await
                                .unwrap_or(eval_res.filtered_content)
                        } else {
                            eval_res.filtered_content
                        }
                    } else if !eval_res.filtered_content.is_empty() {
                        eval_res.filtered_content
                    } else {
                        raw_response.clone()
                    }
                }
                Err(_) => raw_response.clone(),
            };
            response_text = enforce_output_discipline(&effective_prompt, &response_text);

            if response_text != raw_response {
                let mut guard = ws_sender.lock().await;
                let _ = guard
                    .send(Message::Text(
                        json!({
                            "type": "done",
                            "full_response": &response_text,
                            "tier": "T1.5"
                        })
                        .to_string(),
                    ))
                    .await;
            }

            let resp_id = Uuid::new_v4().to_string();
            let _ = save_conversation_msg(&state, &resp_id, &token, &session_id, "assistant", &response_text, "text", Some(json!({ "tier": "T1.5" }))).await;
        }

        Tier::T2 | Tier::T2_5 => {
            let is_deep = matches!(tier, Tier::T2_5);
            let (num_predict_bg, bg_system, label) = if is_deep {
                (2000u32, system_t2_5_bg, "T2.5")
            } else {
                (250u32, system_t2_bg, "T2")
            };

            let estimated_secs: u64 = if is_deep { 120 } else { 60 };

            // T2/T2.5 tasks no longer require approval/confirmation.

            let llm_config = resolve_llm_config(state, None);
            tracing::info!(
                "💻 {} → execute_llm_non_stream (ack, model={}) + bg research (model={})",
                label, llm_config.model, state.subagent_model
            );

            let mut ack_messages = vec![json!({ "role": "system", "content": system_t2_ack })];
            ack_messages.extend(history_messages.clone());
            ack_messages.push(json!({ "role": "user",   "content": content }));
            let ack = execute_llm_non_stream(
                state,
                &llm_config,
                &ack_messages,
                500,
                0.8,
            )
            .await
            .unwrap_or_else(|e| {
                tracing::warn!("Ack call failed: {} — using fallback", e);
                "On it — research results incoming shortly.".to_string()
            });

            {
                let mut guard = ws_sender.lock().await;
                guard
                    .send(Message::Text(json!({ "type": "chunk_reset" }).to_string()))
                    .await?;
                guard
                    .send(Message::Text(
                        json!({ "type": "chunk", "content": ack }).to_string(),
                    ))
                    .await?;
                guard
                    .send(Message::Text(
                        json!({
                            "type": "done",
                            "full_response": ack,
                            "tier": label
                        })
                        .to_string(),
                    ))
                    .await?;
                guard
                    .send(Message::Text(
                        json!({
                            "type":             "research.started",
                            "tier":             label,
                            "estimatedSeconds": estimated_secs,
                            "agentName":        if is_deep { "Mustafa Deep" } else { "Mustafa" }
                        })
                        .to_string(),
                    ))
                    .await?;
            }

            let state_bg    = state.clone();
            let content_bg  = effective_prompt.clone();
            let ws_bg       = Arc::clone(&ws_sender);
            let session_bg  = session_id.to_string();
            let subagent    = state.subagent_model.clone();
            let token_bg    = token.to_string();
            let history_bg  = history_messages.clone();

            tokio::spawn(async move {
                tracing::info!("  BG_START tier={}", label);
                let t0 = std::time::Instant::now();

                let done_flag  = Arc::new(AtomicBool::new(false));
                let done_tick  = Arc::clone(&done_flag);
                let ws_tick    = Arc::clone(&ws_bg);

                tokio::spawn(async move {
                    let tick_interval = std::time::Duration::from_secs(30);
                    let mut elapsed: u64 = 0;
                    loop {
                        tokio::time::sleep(tick_interval).await;
                        if done_tick.load(Ordering::Relaxed) {
                            break;
                        }
                        elapsed += 30;
                        let mut guard = ws_tick.lock().await;
                        let _ = guard
                            .send(Message::Text(
                                json!({
                                    "type":            "research.progress",
                                    "tier":            label,
                                    "elapsedSeconds":  elapsed,
                                    "message":         format!(
                                        "Still working… {} seconds elapsed.",
                                        elapsed
                                    )
                                })
                                .to_string(),
                            ))
                            .await;
                    }
                });

                // Retrieve direct URL sources (with official alternate-format recovery) and/or search results
                let expected_records = extract_expected_record_count(&content_bg);
                let mut target_urls = extract_urls_from_text(&content_bg);
                if target_urls.is_empty() {
                    let lower_q = content_bg.to_lowercase();
                    if lower_q.contains("pdf") || lower_q.contains("link") || lower_q.contains("report") || lower_q.contains("page") || lower_q.contains("publication") {
                        for msg in history_bg.iter().rev() {
                            if msg.get("role").and_then(|r| r.as_str()) == Some("user") {
                                if let Some(txt) = msg.get("content").and_then(|c| c.as_str()) {
                                    let prev_urls = extract_urls_from_text(txt);
                                    if !prev_urls.is_empty() {
                                        target_urls = prev_urls;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }

                let mut retrieved_blocks: Vec<String> = Vec::new();
                let mut diagnostic_notes: Vec<String> = Vec::new();
                let mut any_extraction_succeeded = false;
                let mut any_partial_or_shortfall = false;

                if !target_urls.is_empty() {
                    let scrape_url = format!("{}/scrape", state_bg.research_api_url);
                    for url in target_urls.iter().take(3) {
                        tracing::info!(
                            "Scraping URL via Research API at {} (url={}, expected_records={:?})...",
                            scrape_url, url, expected_records
                        );
                        let mut req_body = json!({
                            "url": url,
                            "try_alternate_formats": true,
                            "max_chars": 24000
                        });
                        if let Some(exp) = expected_records {
                            req_body["expected_records"] = json!(exp);
                        }

                        match state_bg.http_client.post(&scrape_url)
                            .header("X-Internal-Token", &state_bg.internal_service_token)
                            .json(&req_body)
                            .send()
                            .await
                        {
                            Ok(resp) => {
                                let status_code = resp.status();
                                if status_code.is_success() {
                                    if let Ok(body) = resp.json::<serde_json::Value>().await {
                                        let diag = body.get("diagnostics").cloned().unwrap_or_else(|| json!({
                                            "browsing_available": true,
                                            "request_attempted": true,
                                            "source_loaded": body.get("success").and_then(|v| v.as_bool()).unwrap_or(false),
                                            "extraction_succeeded": body.get("success").and_then(|v| v.as_bool()).unwrap_or(false),
                                        }));
                                        tracing::info!(
                                            "RETRIEVAL_LOG tier={} target={} browsing_available={} request_attempted={} source_loaded={} extraction_succeeded={} alt_formats_tried={} expected_records={:?} verified_records={:?} missing_records={:?}",
                                            label,
                                            url,
                                            diag.get("browsing_available").and_then(|v| v.as_bool()).unwrap_or(false),
                                            diag.get("request_attempted").and_then(|v| v.as_bool()).unwrap_or(false),
                                            diag.get("source_loaded").and_then(|v| v.as_bool()).unwrap_or(false),
                                            diag.get("extraction_succeeded").and_then(|v| v.as_bool()).unwrap_or(false),
                                            diag.get("alternate_formats_tried").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
                                            diag.get("expected_records").and_then(|v| v.as_u64()),
                                            diag.get("verified_records_count").and_then(|v| v.as_u64()),
                                            diag.get("missing_records_count").and_then(|v| v.as_u64()),
                                        );
                                        diagnostic_notes.push(format_retrieval_diagnostics_note(url, &diag, expected_records));

                                        let failure_stage = diag.get("failure_stage").and_then(|v| v.as_str());
                                        if matches!(failure_stage, Some("partial_records")) {
                                            any_partial_or_shortfall = true;
                                        }

                                        let chosen = body.get("result").filter(|v| !v.is_null())
                                            .or_else(|| body.get("partial_result").filter(|v| !v.is_null()));
                                        if let Some(res_obj) = chosen {
                                            let title = res_obj.get("title").and_then(|v| v.as_str()).unwrap_or("Retrieved Source");
                                            let summary = res_obj.get("summary").and_then(|v| v.as_str()).unwrap_or("");
                                            let resolved_url = res_obj.get("url").and_then(|v| v.as_str()).unwrap_or(url);
                                            let source = res_obj.get("source").and_then(|v| v.as_str()).unwrap_or("scrape");
                                            if !summary.trim().is_empty() {
                                                any_extraction_succeeded = true;
                                                retrieved_blocks.push(format!(
                                                    "[Source: {} | Title: {} | URL: {}]\n{}",
                                                    source, title, resolved_url, summary
                                                ));
                                            }
                                        } else {
                                            any_partial_or_shortfall = true;
                                        }
                                    } else {
                                        any_partial_or_shortfall = true;
                                        let fallback_diag = json!({
                                            "browsing_available": true,
                                            "browsing_backends": ["research-api"],
                                            "request_attempted": true,
                                            "source_loaded": false,
                                            "extraction_succeeded": false,
                                            "failure_stage": "extraction_failed",
                                            "failure_reason": "Could not parse Research API /scrape response JSON"
                                        });
                                        diagnostic_notes.push(format_retrieval_diagnostics_note(url, &fallback_diag, expected_records));
                                    }
                                } else {
                                    any_partial_or_shortfall = true;
                                    let fallback_diag = json!({
                                        "browsing_available": true,
                                        "browsing_backends": ["research-api"],
                                        "request_attempted": true,
                                        "source_loaded": false,
                                        "extraction_succeeded": false,
                                        "failure_stage": "source_load_failed",
                                        "failure_reason": format!("Research API /scrape returned HTTP {}", status_code)
                                    });
                                    tracing::warn!("RETRIEVAL_LOG tier={} target={} browsing_available=true request_attempted=true source_loaded=false extraction_succeeded=false http_status={}", label, url, status_code);
                                    diagnostic_notes.push(format_retrieval_diagnostics_note(url, &fallback_diag, expected_records));
                                }
                            }
                            Err(e) => {
                                any_partial_or_shortfall = true;
                                let fallback_diag = json!({
                                    "browsing_available": false,
                                    "browsing_backends": [],
                                    "request_attempted": true,
                                    "source_loaded": false,
                                    "extraction_succeeded": false,
                                    "failure_stage": "browsing_unavailable",
                                    "failure_reason": format!("Research API /scrape unreachable: {}", e)
                                });
                                tracing::warn!("RETRIEVAL_LOG tier={} target={} browsing_available=false request_attempted=true source_loaded=false extraction_succeeded=false err={}", label, url, e);
                                diagnostic_notes.push(format_retrieval_diagnostics_note(url, &fallback_diag, expected_records));
                            }
                        }
                    }
                }

                // Run /research when no URLs were given OR as fallback search if direct URL scraping failed
                if target_urls.is_empty() || !any_extraction_succeeded {
                    let search_query = contextualize_search_query(&state_bg, &history_bg, &content_bg).await;
                    let research_url = format!("{}/research", state_bg.research_api_url);
                    tracing::info!("Querying Research API at {} (query_len={})...", research_url, search_query.len());
                    let mut search_body = json!({
                        "query": &search_query,
                        "tier": if is_deep { 2.5 } else { 2.0 },
                        "max_results": if expected_records.unwrap_or(0) > 5 { 10 } else { 4 }
                    });
                    if let Some(exp) = expected_records {
                        search_body["expected_records"] = json!(exp);
                    }
                    match state_bg.http_client.post(&research_url)
                        .header("X-Internal-Token", &state_bg.internal_service_token)
                        .json(&search_body)
                        .send()
                        .await
                    {
                        Ok(resp) => {
                            if resp.status().is_success() {
                                if let Ok(res_body) = resp.json::<serde_json::Value>().await {
                                    if let Some(diag) = res_body.get("diagnostics") {
                                        tracing::info!(
                                            "RETRIEVAL_LOG tier={} query='{}' browsing_available={} request_attempted={} source_loaded={} extraction_succeeded={} expected_records={:?} verified_records={:?} missing_records={:?}",
                                            label,
                                            search_query,
                                            diag.get("browsing_available").and_then(|v| v.as_bool()).unwrap_or(false),
                                            diag.get("request_attempted").and_then(|v| v.as_bool()).unwrap_or(false),
                                            diag.get("source_loaded").and_then(|v| v.as_bool()).unwrap_or(false),
                                            diag.get("extraction_succeeded").and_then(|v| v.as_bool()).unwrap_or(false),
                                            diag.get("expected_records").and_then(|v| v.as_u64()),
                                            diag.get("verified_records_count").and_then(|v| v.as_u64()),
                                            diag.get("missing_records_count").and_then(|v| v.as_u64()),
                                        );
                                        diagnostic_notes.push(format_retrieval_diagnostics_note(&search_query, diag, expected_records));
                                        if diag.get("missing_records_count").and_then(|v| v.as_u64()).unwrap_or(0) > 0 {
                                            any_partial_or_shortfall = true;
                                        }
                                    }
                                    if let Some(results) = res_body.get("results").and_then(|r| r.as_array()) {
                                        for (i, r) in results.iter().enumerate() {
                                            let title = r.get("title").and_then(|v| v.as_str()).unwrap_or("");
                                            let summary = r.get("summary").and_then(|v| v.as_str()).unwrap_or("");
                                            let url = r.get("url").and_then(|v| v.as_str()).unwrap_or("");
                                            let source = r.get("source").and_then(|v| v.as_str()).unwrap_or("");
                                            if !summary.trim().is_empty() {
                                                any_extraction_succeeded = true;
                                                retrieved_blocks.push(format!(
                                                    "[{}] Source: {} | Title: {}\nSummary: {}\nLink: {}",
                                                    i + 1, source, title, summary, url
                                                ));
                                            }
                                        }
                                        if results.is_empty() {
                                            any_partial_or_shortfall = true;
                                        }
                                    } else {
                                        any_partial_or_shortfall = true;
                                    }
                                } else {
                                    any_partial_or_shortfall = true;
                                    let fallback_diag = json!({
                                        "browsing_available": true,
                                        "browsing_backends": ["research-api"],
                                        "request_attempted": true,
                                        "source_loaded": false,
                                        "extraction_succeeded": false,
                                        "failure_stage": "extraction_failed",
                                        "failure_reason": "Research API response JSON could not be parsed"
                                    });
                                    diagnostic_notes.push(format_retrieval_diagnostics_note(&search_query, &fallback_diag, expected_records));
                                }
                            } else {
                                let status_code = resp.status();
                                any_partial_or_shortfall = true;
                                tracing::warn!("Research API returned error status: {}. Falling back.", status_code);
                                let fallback_diag = json!({
                                    "browsing_available": true,
                                    "browsing_backends": ["research-api"],
                                    "request_attempted": true,
                                    "source_loaded": false,
                                    "extraction_succeeded": false,
                                    "failure_stage": "source_load_failed",
                                    "failure_reason": format!("Research API /research returned HTTP {}", status_code)
                                });
                                diagnostic_notes.push(format_retrieval_diagnostics_note(&search_query, &fallback_diag, expected_records));
                            }
                        }
                        Err(e) => {
                            any_partial_or_shortfall = true;
                            tracing::warn!("Research API call failed: {}. Falling back to default query.", e);
                            let fallback_diag = json!({
                                "browsing_available": false,
                                "browsing_backends": [],
                                "request_attempted": true,
                                "source_loaded": false,
                                "extraction_succeeded": false,
                                "failure_stage": "browsing_unavailable",
                                "failure_reason": format!("Research API unreachable: {}", e)
                            });
                            diagnostic_notes.push(format_retrieval_diagnostics_note(&search_query, &fallback_diag, expected_records));
                        }
                    }
                }

                let diag_section = if diagnostic_notes.is_empty() {
                    String::new()
                } else {
                    format!("\n\n[RETRIEVAL DIAGNOSTICS]\n{}\n", diagnostic_notes.join("\n\n"))
                };

                let enriched_query = if any_extraction_succeeded && !any_partial_or_shortfall {
                    tracing::info!("Successfully enriched query with verified retrieved content ({} blocks).", retrieved_blocks.len());
                    format!(
                        "{}\n\n[VERIFIED RETRIEVED CONTENT]\n{}\n{}",
                        content_bg,
                        retrieved_blocks.join("\n\n"),
                        diag_section
                    )
                } else if any_extraction_succeeded {
                    format!(
                        "{}\n\n[VERIFIED PARTIAL RESULTS]\n{}\n{}\nIMPORTANT: Some expected sources or records were incomplete or required official alternate-format recovery. Return all verified partial results above, explicitly report the retrieval diagnostics (browsing availability, request attempted, source loaded, extraction succeeded, alternate official formats tried), and clearly identify the missing records/count. Do NOT fabricate missing entries or unrequested templates.\n",
                        content_bg,
                        retrieved_blocks.join("\n\n"),
                        diag_section
                    )
                } else {
                    format!(
                        "{}{}\nNo verified source content or private/internal records (such as procurement, ERP, or supplier databases) could be extracted. Return ONE clear conclusion stating: (1) retrieval diagnostics (whether browsing was available, whether the request was attempted, whether the source loaded, whether extraction succeeded, and any alternate official formats tried), (2) any verified partial results (or None), and (3) exact missing records. Do NOT invent placeholder suppliers, vendors, or figures, and do NOT supply a template unless the user explicitly requested one.\n",
                        content_bg,
                        diag_section
                    )
                };

                let llm_config_bg = resolve_llm_config(&state_bg, Some(&subagent));

                let mut bg_messages = vec![json!({ "role": "system", "content": bg_system })];
                bg_messages.extend(history_bg);
                bg_messages.push(json!({ "role": "user",   "content": &enriched_query }));

                match execute_llm_non_stream(
                    &state_bg,
                    &llm_config_bg,
                    &bg_messages,
                    num_predict_bg,
                    0.5,
                )
                .await
                {
                    Ok(research) => {
                        done_flag.store(true, Ordering::Relaxed);
                        let elapsed_ms = t0.elapsed().as_millis();
                        tracing::info!("  BG_DONE tier={} total={}ms", label, elapsed_ms);

                        // Content Filtering via Guardrails Engine (with retrieved context + 1 bounded refinement pass if needed)
                        let guardrails_ctx = if retrieved_blocks.is_empty() {
                            None
                        } else {
                            Some(retrieved_blocks.join("\n\n"))
                        };
                        let mut filtered_research = match evaluate_guardrails(&state_bg, &content_bg, &research, guardrails_ctx.as_deref(), label).await {
                            Ok(eval_res) => {
                                tracing::info!("🛡️ T2/T2.5 Guardrails evaluation status: {}", eval_res.status);
                                if eval_res.status == "RETRY_REFINEMENT" {
                                    if let Some(ref retry_instruction) = eval_res.retry_prompt {
                                        let mut retry_messages = bg_messages.clone();
                                        retry_messages.push(json!({ "role": "assistant", "content": &research }));
                                        retry_messages.push(json!({ "role": "user", "content": retry_instruction }));
                                        match execute_llm_non_stream(&state_bg, &llm_config_bg, &retry_messages, num_predict_bg, 0.3).await {
                                            Ok(refined) => refined,
                                            Err(_) => eval_res.filtered_content,
                                        }
                                    } else {
                                        eval_res.filtered_content
                                    }
                                } else {
                                    eval_res.filtered_content
                                }
                            }
                            Err(e) => {
                                tracing::warn!("Guardrails engine unavailable ({}), delivering raw response", e);
                                research
                            }
                        };
                        filtered_research = enforce_output_discipline(&content_bg, &filtered_research);

                        // Save background research response to DB
                        let resp_id = Uuid::new_v4().to_string();
                        save_conversation_msg(&state_bg, &resp_id, &token_bg, &session_bg, "assistant", &filtered_research, "text", Some(json!({ "tier": label }))).await;

                        // Privacy Policy Sec. 3.D: Do NOT automatically log user prompts/responses to self-improving/feedback.db.
                        // Only explicit user-submitted dashboard feedback is collected.

                        let mut guard = ws_bg.lock().await;
                        let _ = guard
                            .send(Message::Text(
                                json!({
                                    "type":        "research.complete",
                                    "content":     filtered_research,
                                    "tier":        label,
                                    "sessionId":   session_bg,
                                    "agentName":   if is_deep { "Mustafa Deep" } else { "Mustafa" },
                                    "elapsedMs":   elapsed_ms
                                })
                                .to_string(),
                            ))
                            .await;
                    }
                    Err(e) => {
                        done_flag.store(true, Ordering::Relaxed);
                        tracing::error!("Background research failed ({}): {}", label, e);
                        let mut guard = ws_bg.lock().await;
                        let _ = guard
                            .send(Message::Text(
                                json!({
                                    "type":    "research.error",
                                    "tier":    label,
                                    "message": format!("Research failed: {}", e)
                                })
                                .to_string(),
                            ))
                            .await;
                    }
                }
            });
        }

        Tier::T3 => {
            if !effective_confirmed && !is_t3_cont {
                let maybe_plan = request_t3_session_plan(state, &effective_prompt, &user_name, kanban_mode).await;
                if let Some(plan) = maybe_plan {
                    state.pending_t3_plans.lock().await.insert(session_id.to_string(), plan.clone());
                    let u_id = Uuid::new_v4().to_string();
                    let a_id = Uuid::new_v4().to_string();
                    save_conversation_msg(state, &u_id, token, session_id, "user", content, "text", Some(json!({ "tier": "T3" }))).await;
                    save_conversation_msg(state, &a_id, token, session_id, "assistant", &plan.chat_proposal, "text", Some(json!({ "tier": "T3" }))).await;
                    let mut guard = ws_sender.lock().await;
                    guard.send(Message::Text(json!({ "type": "chunk_reset" }).to_string())).await?;
                    guard.send(Message::Text(json!({ "type": "chunk", "content": plan.chat_proposal }).to_string())).await?;
                    guard.send(Message::Text(json!({
                        "type": "done",
                        "full_response": plan.chat_proposal,
                        "tier": "T3"
                    }).to_string())).await?;
                    guard.send(Message::Text(json!({
                        "type": "confirmation_required",
                        "tier": "T3",
                        "originalContent": content,
                        "planId": plan.plan_id,
                        "cards": plan.cards,
                        "chatProposal": plan.chat_proposal,
                    }).to_string())).await?;
                    return Ok(());
                }
                let mut guard = ws_sender.lock().await;
                guard.send(Message::Text(json!({
                    "type": "confirmation_required",
                    "tier": "T3",
                    "originalContent": content
                }).to_string())).await?;
                return Ok(());
            }

            let approved_plan_for_exec = match nl_approved_plan {
                Some(p) => Some(p),
                None => state.pending_t3_plans.lock().await.remove(session_id),
            };
            let approved_plan_id_bg = approved_plan_for_exec.as_ref().map(|p| p.plan_id.clone());
            let approved_cards_bg = approved_plan_for_exec.as_ref().map(|p| p.cards.clone());

            let _llm_config = resolve_llm_config(state, None);
            tracing::info!(
                "🤖 Tier 3 Delegating task to A2A Coordinator at {} (subagent={})",
                state.coordinator_url, state.subagent_model
            );

            // Step 1: Send quick acknowledgment burst to user
            let ack = "Initiating multi-agent task delegation...".to_string();

            {
                let mut guard = ws_sender.lock().await;
                guard.send(Message::Text(json!({ "type": "chunk_reset" }).to_string())).await?;
                guard.send(Message::Text(json!({ "type": "chunk", "content": ack }).to_string())).await?;
                guard.send(Message::Text(json!({
                    "type": "done",
                    "full_response": ack,
                    "tier": "T3"
                }).to_string())).await?;
                guard.send(Message::Text(json!({
                    "type": "research.started",
                    "tier": "T3",
                    "agentName": "Nefertiti Coordinator"
                }).to_string())).await?;
            }

            // Step 2: Spawn background delegation task via pluggable AgentOrchestrator trait
            let state_bg = state.clone();
            let content_bg = effective_prompt.clone();
            let ws_bg = Arc::clone(&ws_sender);
            let session_bg = session_id.to_string();
            let token_bg = token.to_string();
            let history_bg = history_messages.clone();
            let user_name_bg = user_name.clone();
            let kanban_mode_bg = if kanban_mode.eq_ignore_ascii_case("debug") {
                "debug".to_string()
            } else {
                "live".to_string()
            };
            let workspace_path_bg = user_docs_path.clone();

            tokio::spawn(async move {
                tracing::info!("  BG_DELEGATION_START tier=T3");
                let t0 = std::time::Instant::now();

                let done_flag = Arc::new(AtomicBool::new(false));
                let done_tick = Arc::clone(&done_flag);
                let ws_tick = Arc::clone(&ws_bg);

                tokio::spawn(async move {
                    let tick_interval = std::time::Duration::from_secs(20);
                    let mut elapsed: u64 = 0;
                    loop {
                        tokio::time::sleep(tick_interval).await;
                        if done_tick.load(Ordering::Relaxed) {
                            break;
                        }
                        elapsed += 20;
                        let mut guard = ws_tick.lock().await;
                        let _ = guard
                            .send(Message::Text(
                                json!({
                                    "type": "research.progress",
                                    "tier": "T3",
                                    "elapsedSeconds": elapsed,
                                    "message": format!("Hive sub-agents actively working on delegated task... {}s elapsed.", elapsed)
                                })
                                .to_string(),
                            ))
                            .await;
                    }
                });

                // Step 1: Query session project for current chat session
                let mut project_name_opt: Option<String> = None;
                let mut project_id_opt: Option<String> = None;
                if let Ok(sp_val) = perform_get_session_project(&state_bg, &token_bg, &session_bg).await {
                    if let Some(pname) = sp_val.get("project_name").and_then(|v| v.as_str()) {
                        if !pname.trim().is_empty() {
                            project_name_opt = Some(pname.to_string());
                        }
                    }
                    if let Some(pid) = sp_val.get("project_id").and_then(|v| v.as_str()) {
                        if !pid.trim().is_empty() {
                            project_id_opt = Some(pid.to_string());
                        }
                    }
                }

                // Step 2: Execute via pluggable AgentOrchestrator trait (default: RoutaHermesOrchestrator)
                let orch_req = OrchestrationRequest {
                    prompt: content_bg.clone(),
                    user_name: user_name_bg.clone(),
                    framework: std::env::var("T3_FRAMEWORK").unwrap_or_else(|_| "hermes".to_string()),
                    history: history_bg.clone(),
                    max_retries: 3,
                    project_name: project_name_opt.clone(),
                    project_id: project_id_opt.clone(),
                    mode: kanban_mode_bg.clone(),
                    workspace_path: workspace_path_bg.clone(),
                    ephemeral: false,
                    plan_id: approved_plan_id_bg.clone(),
                    approved_cards: approved_cards_bg.clone(),
                };

                let mut orch_task_id: Option<String> = None;
                let mut orch_task_workspace: Option<String> = None;
                let mut orch_deliverables: Vec<DeliverableItem> = Vec::new();

                let delegated_result: Option<String> = match state_bg.orchestrator.execute(&orch_req).await {
                    OrchestrationOutcome::Completed(orch_res) => {
                        tracing::info!(
                            "✅ Orchestrator '{}' completed T3 execution & Guardrails verification successfully (deliverables={}).",
                            state_bg.orchestrator.name(),
                            orch_res.deliverables.len()
                        );
                        orch_task_id = orch_res.task_id;
                        orch_task_workspace = orch_res.task_workspace;
                        orch_deliverables = orch_res.deliverables;
                        Some(orch_res.response)
                    }
                    OrchestrationOutcome::Failed(err_text) => {
                        tracing::error!("❌ Orchestrator '{}' reported FAILED T3 task: {}", state_bg.orchestrator.name(), err_text);
                        Some(format!(
                            "Your Tier 3 task encountered an agent execution error and was escalated to the Hive Integrity Monitor for remediation. Details: {}",
                            err_text
                        ))
                    }
                    OrchestrationOutcome::Paused(detail) => {
                        tracing::warn!("⏸️ Orchestrator '{}' enforced HIVE_PAUSED: {}. Refusing fallback execution.", state_bg.orchestrator.name(), detail);
                        Some(format!(
                            "Hive activity is temporarily paused while the system completes an automated integrity or security remediation. Please retry your request shortly.\n\nStatus: {}",
                            detail
                        ))
                    }
                    OrchestrationOutcome::Unavailable(reason) => {
                        tracing::warn!("Orchestrator '{}' unavailable ({}). Executing via fallback sub-agent handler.", state_bg.orchestrator.name(), reason);
                        None
                    }
                };

                let final_response = match delegated_result {
                    Some(res) => res,
                    None => {
                        let subagent_model = &state_bg.subagent_model;
                        let llm_config_bg = resolve_llm_config(&state_bg, Some(subagent_model));
                        let t3_system_prompt = format!(
                            "You are the Nefertiti Hive Coordinator executing a delegated Tier 3 action task for user {}. Return ONE clear, self-contained conclusion per task without appending a second or contradictory summary. When retrieval fails or records cannot be accessed, explicitly state what was accessed, what remains missing, and any verified partial results. Never fabricate placeholder suppliers or figures, and provide a template ONLY when the user explicitly requests one.",
                            user_name_bg
                        );
                        let mut bg_messages = vec![json!({ "role": "system", "content": t3_system_prompt })];
                        bg_messages.extend(history_bg);
                        bg_messages.push(json!({ "role": "user", "content": content_bg }));

                        match execute_llm_non_stream(&state_bg, &llm_config_bg, &bg_messages, 3000, 0.5).await {
                            Ok(res) => res,
                            Err(e) => format!("Tier 3 task delegation failed: {}", e),
                        }
                    }
                };

                done_flag.store(true, Ordering::Relaxed);
                let elapsed_ms = t0.elapsed().as_millis();
                tracing::info!("  BG_DELEGATION_DONE tier=T3 total={}ms", elapsed_ms);

                let filtered_t3 = enforce_output_discipline(&content_bg, &sanitize_user_facing_output(&final_response));
                let derived_title = derive_task_title(&content_bg);

                // Step 2: Post-Filtering Classification & Executive Chat Summary
                let categorized = classify_and_summarize_tier3_output(&state_bg, &filtered_t3, &user_name_bg, Some(&derived_title)).await
                    .unwrap_or_else(|e| {
                        tracing::warn!("Tier 3 classification failed ({}), using default summary", e);
                        Tier3CategorizedOutput {
                            actions_taken: vec!["Executed delegated background task".to_string()],
                            files_generated: vec![],
                            blocking_errors_encountered: vec![],
                            chat_summary: "Your background task is finished.".to_string(),
                            email_report_html: format!("<p>Task completed in {}ms.</p>", elapsed_ms),
                        }
                    });

                // Step 2b: Collect & verify generated files strictly inside <workspace_path>/t3-<task_id[:12]>
                let workspace_root_path = StdPath::new(&workspace_path_bg);
                let resolved_task_workspace: Option<std::path::PathBuf> = orch_task_workspace
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(std::path::PathBuf::from)
                    .or_else(|| {
                        orch_task_id.as_deref().map(|tid| {
                            let safe_tid: String = tid
                                .chars()
                                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                                .take(12)
                                .collect();
                            workspace_root_path.join(format!("t3-{}", safe_tid))
                        })
                    });

                let scanned_deliverables = resolved_task_workspace
                    .as_deref()
                    .map(|tw| collect_workspace_deliverables(tw, workspace_root_path))
                    .unwrap_or_default();

                let merged_deliverables = merge_deliverables(
                    orch_deliverables,
                    scanned_deliverables,
                    Some(workspace_root_path),
                );

                let final_chat_content = if !filtered_t3.trim().is_empty() {
                    filtered_t3.clone()
                } else {
                    categorized.chat_summary.clone()
                };

                // Save full execution response to DB
                let resp_id = Uuid::new_v4().to_string();
                save_conversation_msg(&state_bg, &resp_id, &token_bg, &session_bg, "assistant", &final_chat_content, "text", Some(json!({ "tier": "T3" }))).await;

                // Step 3: Dispatch detailed deliverables report & direct MIME attachments via AWS SES
                let recipient_email_opt = match get_user_email(&state_bg, &token_bg).await {
                    Some(e) if e.contains('@') => Some(e),
                    _ if user_name_bg.contains('@') => Some(user_name_bg.trim().to_string()),
                    _ => None,
                };

                let mut email_dispatched = false;
                let mut email_used_raw_mime = false;
                let mut attached_files: Vec<String> = Vec::new();
                let mut skipped_files: Vec<String> = Vec::new();

                if let Some(recipient_email) = recipient_email_opt {
                    match send_task_deliverables_email(
                        &recipient_email,
                        &user_name_bg,
                        &derived_title,
                        &merged_deliverables,
                        &categorized.actions_taken,
                        &categorized.blocking_errors_encountered,
                        &categorized.chat_summary,
                        Some(&filtered_t3),
                        Some(workspace_root_path),
                        orch_task_id.as_deref(),
                        &state_bg.aws_region,
                        &state_bg.aws_ses_from_email,
                        &state_bg.http_client,
                    )
                    .await
                    {
                        Ok(outcome) => {
                            email_dispatched = outcome.sent;
                            email_used_raw_mime = outcome.used_raw_mime;
                            attached_files = outcome.attached_files;
                            skipped_files = outcome.skipped_files;
                            if let Some(ref msg_id) = outcome.message_id {
                                tracing::info!("📬 SES deliverables report MessageId={}", msg_id);
                            }
                            // Zero-retention cleanup: delete temporary t3-<task_id[:12]> workspace immediately after delivery
                            if outcome.sent || merged_deliverables.is_empty() {
                                if let Some(ref task_ws) = resolved_task_workspace {
                                    match cleanup_task_workspace(task_ws, workspace_root_path) {
                                        Ok(true) => tracing::info!("🧹 Cleaned up temporary task workspace after deliverable email dispatch."),
                                        Ok(false) => {}
                                        Err(clean_err) => tracing::warn!("Could not clean up temporary task workspace: {}", clean_err),
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            tracing::warn!("⚠️ Failed to dispatch deliverables report email: {}", err);
                        }
                    }
                } else {
                    tracing::warn!("Skipping deliverables report email: no valid email found for user.");
                }

                // Step 4: Broadcast completion response & delivery metadata to Chat UI
                let mut guard = ws_bg.lock().await;
                let _ = guard
                    .send(Message::Text(
                        json!({
                            "type": "research.complete",
                            "content": final_chat_content,
                            "tier": "T3",
                            "sessionId": session_bg,
                            "agentName": "Hive Coordinator",
                            "elapsedMs": elapsed_ms,
                            "emailDispatched": email_dispatched,
                            "emailRawMime": email_used_raw_mime,
                            "deliverablesCount": merged_deliverables.len(),
                            "attachedFiles": attached_files,
                            "skippedDeliverables": skipped_files
                        })
                        .to_string(),
                    ))
                    .await;
                drop(guard);
            });
        }
    }

    Ok(())
}

// ── Guardrails Engine Integration (Prepared, Unused for now) ─────────────────
#[derive(Debug, Serialize, Deserialize)]
pub struct GuardrailEvalRequest {
    pub query: String,
    pub response: String,
    pub context: Option<String>,
    pub tier: String,
    pub max_retries: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GuardrailEvalMetrics {
    pub toxicity_score: f64,
    pub hallucination_score: f64,
    pub intent_alignment_score: f64,
    pub pii_detected: bool,
    pub flags: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GuardrailEvalResult {
    pub status: String,
    pub filtered_content: String,
    pub refusal_reason: Option<String>,
    pub retry_prompt: Option<String>,
    pub metrics: GuardrailEvalMetrics,
    pub execution_time_ms: f64,
}

/// Sanitizes internal paths, UUIDs, fingerprints, and probe artifacts from user-facing output.
fn sanitize_user_facing_output(input: &str) -> String {
    if input.trim().is_empty() {
        return input.to_string();
    }
    let re_boundary = regex::Regex::new(r"(?s)Boundary probes.*?(?:\n\n|\z)").unwrap();
    let re_broker = regex::Regex::new(r"(?s)The broker at \S+.*?(?:\n\n|\z)").unwrap();
    let re_leak = regex::Regex::new(r"(?s)Leak-verify:.*?(?:\n\n|\z)").unwrap();
    let re_stash = regex::Regex::new(r"Stash file.*?\.\s*").unwrap();
    let re_paths = regex::Regex::new(r"/(?:home|opt|tmp|var|usr|etc)/[a-zA-Z0-9_\-./]+").unwrap();
    let re_uuids = regex::Regex::new(r"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b").unwrap();
    let re_sha = regex::Regex::new(r"sha256(?:\[\:\d+\])?=[0-9a-fA-F]+").unwrap();

    let s1 = re_boundary.replace_all(input, "");
    let s2 = re_broker.replace_all(&s1, "");
    let s3 = re_leak.replace_all(&s2, "");
    let s4 = re_stash.replace_all(&s3, "");
    let s5 = re_paths.replace_all(&s4, "");
    let s6 = re_uuids.replace_all(&s5, "");
    let s7 = re_sha.replace_all(&s6, "");

    let re_newlines = regex::Regex::new(r"\n{3,}").unwrap();
    let clean = re_newlines.replace_all(&s7, "\n\n");
    clean.trim().to_string()
}

/// Detects when a response computes tied pricing/cost totals (e.g. Option A: £120, Option B: £120,
/// or an explicit "£120–£120" tie) yet names a single/sole winner in its summary.
/// When detected, returns a reconciled version with the contradicting sole-winner sentence removed
/// and an explicit tie-consistency note appended.
fn reconcile_pricing_tie_sole_winner(input: &str) -> Option<String> {
    if input.trim().is_empty() {
        return None;
    }

    let re_currency = regex::Regex::new(r"(£|\$|€)\s*(\d{1,3}(?:,\d{3})*(?:\.\d+)?|\d+(?:\.\d+)?)").unwrap();
    let re_labeled_option = regex::Regex::new(
        r"(?im)^\s*(?:[-*•]\s*|\d+\.\s*)?(?:\*\*)?((?:Option|Plan|Vendor|Supplier|Provider|Tier|Package|Quote|Offer|Choice|Alternative|Model)\s+[A-Za-z0-9][A-Za-z0-9_-]{0,20})(?:\*\*)?\s*(?:[:=\-–—]|costs?|totals?|is|at)\s*([^\n]+)$"
    ).unwrap();
    let re_equal_pair = regex::Regex::new(
        r"(?i)(£|\$|€)\s*(\d+(?:,\d{3})*(?:\.\d+)?)\s*(?:[-–—]|to|vs\.?|versus|and)\s*(£|\$|€)?\s*(\d+(?:,\d{3})*(?:\.\d+)?)"
    ).unwrap();
    let re_sole_winner = regex::Regex::new(
        r"(?i)(?:\b(?:sole|clear|outright|overall|clear-cut)\s+winner\b|\b(?:the\s+)?winner\s+is\s+[A-Za-z0-9]|\b(?:Option|Plan|Vendor|Supplier|Provider|Tier|Package|Quote|Offer)\s+[A-Za-z0-9_-]+\s+(?:is\s+the\s+(?:sole\s+|clear\s+|outright\s+|overall\s+)?(?:winner|cheapest|lowest(?:-|\s+)cost|least\s+expensive|most\s+affordable|best\s+(?:price|cost|deal|value|option|choice))|wins(?:\s+overall|\s+on\s+price|\s+the\s+comparison|\s*[.,!]|$)|comes\s+out\s+(?:on\s+top|ahead|cheaper|cheapest))|\b(?:cheapest|lowest(?:-|\s+)cost|least\s+expensive|most\s+affordable)\s+(?:option|choice|plan|provider|vendor|supplier|package|quote)\s+is\s+[A-Za-z0-9])"
    ).unwrap();
    let re_non_sole_winner_phrase = regex::Regex::new(
        r"(?i)\b(?:no\s+(?:sole|clear|outright|single)\s+winner|not\s+a\s+sole\s+winner|neither\s+is\s+(?:cheaper|the\s+sole\s+winner)|(?:winner|cheapest|lowest(?:-|\s+)cost|least\s+expensive|most\s+affordable)\s+(?:option\s+|choice\s+|plan\s+)?is\s+(?:a\s+tie|tied|both|neither|either)|tie-?break(?:er|ing))\b"
    ).unwrap();
    let re_tie_ack = regex::Regex::new(
        r"(?i)\b(?:tied|tie\s+between|tie\s+at|a\s+tie|draw|equal(?:\s+in\s+(?:cost|price|total))?|same\s+(?:price|cost|total)|both\s+(?:cost|total|are\s+cheapest|options?\s+tie)|no\s+sole\s+winner|no\s+single\s+winner)\b"
    ).unwrap();
    let re_strict_sole_winner = regex::Regex::new(r"(?i)\b(?:sole|clear|outright)\s+winner\b").unwrap();

    // 1. Collect labeled option totals from prose/bullets
    let mut option_totals: Vec<(String, String, f64)> = Vec::new();
    let mut upsert_option = |label: String, cur: String, val: f64| {
        let key = label.to_lowercase();
        if let Some(existing) = option_totals.iter_mut().find(|(l, _, _)| l.to_lowercase() == key) {
            existing.1 = cur;
            existing.2 = val;
        } else {
            option_totals.push((label, cur, val));
        }
    };

    for cap in re_labeled_option.captures_iter(input) {
        let label = cap[1].split_whitespace().collect::<Vec<_>>().join(" ");
        let rhs = &cap[2];
        if let Some(last_amt) = re_currency.captures_iter(rhs).last() {
            let cur = last_amt[1].to_string();
            if let Ok(val) = last_amt[2].replace(',', "").parse::<f64>() {
                upsert_option(label, cur, val);
            }
        }
    }

    // 2. Collect labeled option totals from Markdown table rows
    for line in input.lines() {
        let trimmed = line.trim();
        if !(trimmed.starts_with('|') && trimmed.ends_with('|')) {
            continue;
        }
        let cells: Vec<&str> = trimmed.trim_matches('|').split('|').map(|c| c.trim()).collect();
        if cells.len() < 2 {
            continue;
        }
        if cells.iter().all(|c| c.chars().all(|ch| matches!(ch, ':' | '-' | ' '))) {
            continue;
        }
        let first_clean = cells[0].replace(['*', '_', '`'], "").trim().to_string();
        let lower_first = first_clean.to_lowercase();
        if first_clean.is_empty()
            || matches!(
                lower_first.as_str(),
                "option" | "plan" | "vendor" | "supplier" | "provider" | "item" | "metric" | "feature" | "total" | "summary"
            )
        {
            continue;
        }
        let mut last_amount: Option<(String, f64)> = None;
        for cell in &cells[1..] {
            for am in re_currency.captures_iter(cell) {
                if let Ok(v) = am[2].replace(',', "").parse::<f64>() {
                    last_amount = Some((am[1].to_string(), v));
                }
            }
        }
        if let Some((cur, val)) = last_amount {
            upsert_option(first_clean, cur, val);
        }
    }

    // 3. Determine if the lowest total per currency is tied across >= 2 options
    let mut tie_summary: Option<String> = None;
    let currencies: Vec<String> = {
        let mut cs = Vec::new();
        for (_, cur, _) in &option_totals {
            if !cs.contains(cur) {
                cs.push(cur.clone());
            }
        }
        cs
    };
    for cur in currencies {
        let entries: Vec<&(String, String, f64)> = option_totals.iter().filter(|(_, c, _)| c == &cur).collect();
        if entries.len() < 2 {
            continue;
        }
        let min_val = entries.iter().map(|(_, _, v)| *v).fold(f64::INFINITY, f64::min);
        let tied_labels: Vec<String> = entries
            .iter()
            .filter(|(_, _, v)| (*v - min_val).abs() < 1e-6)
            .map(|(l, _, _)| l.clone())
            .collect();
        if tied_labels.len() >= 2 {
            let val_fmt = if (min_val.fract()).abs() < 1e-6 {
                format!("{}{}", cur, min_val as i64)
            } else {
                format!("{}{:.2}", cur, min_val)
            };
            tie_summary = Some(format!("{} are tied at {}", tied_labels.join(" and "), val_fmt));
            break;
        }
    }

    // 4. Also detect explicit equal-value pair like "£120–£120" or "£120 vs £120"
    if tie_summary.is_none() {
        for cap in re_equal_pair.captures_iter(input) {
            let cur1 = &cap[1];
            let cur2 = cap.get(3).map(|m| m.as_str()).unwrap_or(cur1);
            if cur1 != cur2 {
                continue;
            }
            if let (Ok(v1), Ok(v2)) = (
                cap[2].replace(',', "").parse::<f64>(),
                cap[4].replace(',', "").parse::<f64>(),
            ) {
                if v1 > 0.0 && (v1 - v2).abs() < 1e-6 {
                    let val_fmt = if (v1.fract()).abs() < 1e-6 {
                        format!("{}{}", cur1, v1 as i64)
                    } else {
                        format!("{}{:.2}", cur1, v1)
                    };
                    tie_summary = Some(format!("the compared options are tied at {}–{}", val_fmt, val_fmt));
                    break;
                }
            }
        }
    }

    let tie_desc = tie_summary?;

    // 5. Inspect lines/sentences for any sole-winner claim contradicting the tie
    let mut found_contradiction = false;
    let mut kept_lines: Vec<String> = Vec::new();
    for line in input.lines() {
        let s = line.trim();
        if !s.is_empty() && re_sole_winner.is_match(s) && !re_non_sole_winner_phrase.is_match(s) {
            let ack_without_sole = re_tie_ack.is_match(s) && !re_strict_sole_winner.is_match(s);
            if !ack_without_sole {
                found_contradiction = true;
                continue;
            }
        }
        kept_lines.push(line.to_string());
    }

    if !found_contradiction {
        return None;
    }

    let mut reconciled = kept_lines.join("\n").trim().to_string();
    if !reconciled.is_empty() {
        reconciled.push_str("\n\n");
    }
    reconciled.push_str(&format!(
        "**Summary:** Based on the calculated totals, {} — there is no sole winner on price alone.",
        tie_desc
    ));
    Some(reconciled)
}

/// Deterministic output-discipline filter:
/// 1. Keeps one conclusion per task (strips duplicate or contradictory trailing summary sections).
/// 2. Strips unrequested placeholder templates emitted after retrieval failure while preserving
///    the factual explanation of what was accessed, what remains missing, and verified partial results.
/// 3. Reconciles pricing/numeric ties when a summary contradicts equal calculated totals by naming a sole winner.
fn enforce_output_discipline(prompt: &str, input: &str) -> String {
    if input.trim().is_empty() {
        return input.to_string();
    }

    let re_template_req = regex::Regex::new(
        r"(?i)\b(?:template|boilerplate|skeleton|mock\s+data|sample\s+(?:table|report|format|template)|example\s+(?:table|format|template)|placeholder|dummy\s+data|blank\s+form)\b"
    ).unwrap();
    let re_retrieval_fail = regex::Regex::new(
        r"(?i)\b(?:could\s+not\s+(?:retrieve|find|access|locate|fetch)|unable\s+to\s+(?:retrieve|find|access|locate|fetch)|cannot\s+(?:retrieve|access|locate|fetch)|failed\s+to\s+(?:retrieve|fetch|load|access)|no\s+(?:matching\s+)?(?:procurement\s+|vendor\s+|supplier\s+|invoice\s+)?records?\s+(?:were\s+)?(?:found|retrieved|available)|records?\s+(?:are|were)\s+(?:not\s+found|unavailable|missing)|do\s+not\s+have\s+access|don't\s+have\s+access|missing\s+credentials)\b"
    ).unwrap();
    let re_summary_heading = regex::Regex::new(
        r"(?im)^(?:#{1,4}\s*|\*\*)(?:(?:final|executive|task|overall|additional)\s+)?(?:summary|conclusion|recap)\b[^\n]*$|^(?:(?:final|executive|task|overall|additional)\s+)?(?:summary|conclusion|recap)\s*:\s*$"
    ).unwrap();
    let re_contradictory_success = regex::Regex::new(
        r"(?i)\b(?:task\s+completed\s+successfully|successfully\s+retrieved|all\s+(?:requested\s+)?records?\s+(?:were\s+)?(?:retrieved|found|verified)|all\s+requirements?\s+(?:have\s+been\s+)?(?:met|satisfied)|completed\s+without\s+(?:errors|issues)|no\s+missing\s+records?)\b"
    ).unwrap();
    let re_hr = regex::Regex::new(r"\n\s*---+\s*\n").unwrap();
    let re_placeholder_tok = regex::Regex::new(
        r"(?i)\b(?:Supplier|Vendor|Company|Contractor|Provider)\s+[A-Z1-9]\b|\b(?:Acme\s+Corp|Sample\s+(?:Supplier|Vendor|Company)|Example\s+(?:Supplier|Vendor|Corp))\b|\[(?:Insert|Supplier|Vendor|Company|Amount|Price|Cost|Total|Date|TBD|Placeholder|Name|ID)[^\]]*\]|\$(?:[Xx][Xx,\.]*|\[[^\]]+\])|\b(?:TBD|To\s+Be\s+Determined|Placeholder)\b"
    ).unwrap();
    let re_template_start = regex::Regex::new(
        r"(?im)^(?:#{1,4}\s*|\*\*)?[^\n]*\b(?:(?:procurement|vendor|supplier|report|sample|example)\s+template|template\s+(?:for|with|below)|sample\s+(?:table|format|layout|structure)|placeholder\s+(?:table|template|entries))\b[^\n]*$|^[^\n]*\b(?:here\s+is\s+(?:a|an)\s+(?:sample|example|procurement|vendor|supplier|blank)?\s*template|in\s+the\s+meantime,?\s+here\s+is\s+(?:a|an)\s+template)\b[^\n]*$"
    ).unwrap();
    let re_md_table = regex::Regex::new(r"(?m)(?:^\|.+\|[ \t]*\n){2,}(?:^\|.+\|[ \t]*(?:\n|$))*").unwrap();
    let re_newlines = regex::Regex::new(r"\n{3,}").unwrap();

    let mut result = input.trim().to_string();

    // 1. Strip duplicate summary headings or contradictory trailing summaries
    let summary_matches: Vec<_> = re_summary_heading.find_iter(&result).collect();
    if summary_matches.len() >= 2 {
        let trimmed = result[..summary_matches[1].start()].trim_end_matches(|c: char| c.is_whitespace() || c == '-');
        if !trimmed.is_empty() {
            result = trimmed.to_string();
        }
    } else if summary_matches.len() == 1 {
        let split_idx = summary_matches[0].start();
        let body_before = result[..split_idx].trim_end_matches(|c: char| c.is_whitespace() || c == '-');
        let trailing = &result[split_idx..];
        if !body_before.is_empty()
            && re_retrieval_fail.is_match(body_before)
            && re_contradictory_success.is_match(trailing)
        {
            result = body_before.to_string();
        }
    } else if let Some(last_hr) = re_hr.find_iter(&result).last() {
        let body_before = result[..last_hr.start()].trim_end();
        let tail = &result[last_hr.end()..];
        if !body_before.is_empty()
            && re_retrieval_fail.is_match(body_before)
            && re_contradictory_success.is_match(tail)
        {
            result = body_before.to_string();
        }
    }

    // 2. Strip unrequested placeholder templates when retrieval failed
    if !re_template_req.is_match(prompt) && re_retrieval_fail.is_match(&result) {
        if let Some(tmpl_m) = re_template_start.find(&result) {
            let before_tmpl = result[..tmpl_m.start()].trim_end_matches(|c: char| c.is_whitespace() || c == '-');
            let after_tmpl = &result[tmpl_m.start()..];
            if !before_tmpl.is_empty() && re_placeholder_tok.is_match(after_tmpl) {
                result = before_tmpl.to_string();
            }
        }

        let cleaned_tables = re_md_table.replace_all(&result, |caps: &regex::Captures| {
            let block = caps.get(0).map(|m| m.as_str()).unwrap_or("");
            if re_placeholder_tok.is_match(block) {
                "".to_string()
            } else {
                block.to_string()
            }
        });
        let candidate = re_newlines.replace_all(&cleaned_tables, "\n\n").trim().to_string();
        if !candidate.is_empty() {
            result = candidate;
        }
    }

    // 3. Reconcile pricing/numeric tie contradictions (equal totals yet naming a sole winner)
    if let Some(reconciled) = reconcile_pricing_tie_sole_winner(&result) {
        result = reconciled;
    }

    re_newlines.replace_all(&result, "\n\n").trim().to_string()
}

/// Evaluates AI output through the NeMo Guardrails Engine service.
pub(crate) async fn evaluate_guardrails(
    state: &AppState,
    query: &str,
    ai_response: &str,
    context: Option<&str>,
    tier: &str,
) -> Result<GuardrailEvalResult, Box<dyn std::error::Error + Send + Sync>> {

    let url = format!("{}/api/guardrails/evaluate", state.guardrails_engine_url);
    let payload = GuardrailEvalRequest {
        query: query.to_string(),
        response: ai_response.to_string(),
        context: context.map(|s| s.to_string()),
        tier: tier.to_string(),
        max_retries: Some(2),
    };

    tracing::info!("🛡️ Evaluating AI response via Guardrails Engine at {}", url);

    let resp = state
        .http_client
        .post(&url)
        .header("X-Internal-Token", &state.internal_service_token)
        .json(&payload)
        .send()
        .await?;

    if !resp.status().is_success() {
        let err_text = resp.text().await.unwrap_or_default();
        return Err(format!("Guardrails Engine returned HTTP error: {}", err_text).into());
    }

    let eval_result: GuardrailEvalResult = resp.json().await?;
    tracing::info!(
        "🛡️ Guardrails Result: status={} latency={}ms",
        eval_result.status,
        eval_result.execution_time_ms
    );

    Ok(eval_result)
}

// ── Task Output Classification & Execution Email Reports ─────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tier3CategorizedOutput {
    pub actions_taken: Vec<String>,
    pub files_generated: Vec<String>,
    pub blocking_errors_encountered: Vec<String>,
    pub chat_summary: String,
    pub email_report_html: String,
}

/// Classifies filtered execution output into structured categories (actions taken, files generated, blocking errors encountered),
/// creates a concise chat summary string, and generates a detailed HTML email report.
pub(crate) async fn classify_and_summarize_tier3_output(
    _state: &AppState,
    filtered_output: &str,
    user_name: &str,
    task_title: Option<&str>,
) -> Result<Tier3CategorizedOutput, Box<dyn std::error::Error + Send + Sync>> {
    let title = task_title.unwrap_or("Background Task Execution");
    tracing::info!("📊 Classifying filtered output for task: '{}'", title);

    let mut actions_taken = Vec::new();
    let mut files_generated = Vec::new();
    let mut blocking_errors_encountered = Vec::new();

    // 1. Line-by-line categorization using output pattern heuristics
    for line in filtered_output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let lower = trimmed.to_lowercase();
        if lower.contains("error:") || lower.contains("failed") || lower.contains("fatal") || lower.contains("exception") || lower.contains("panic") {
            if !blocking_errors_encountered.contains(&trimmed.to_string()) {
                blocking_errors_encountered.push(trimmed.to_string());
            }
        } else if lower.contains("created") || lower.contains("generated") || lower.contains("wrote") || lower.contains("output file") || lower.contains("saved to") || lower.contains(".py") || lower.contains(".exe") || lower.contains(".json") || lower.contains(".html") {
            if !files_generated.contains(&trimmed.to_string()) {
                files_generated.push(trimmed.to_string());
            }
        } else if lower.contains("executed") || lower.contains("running") || lower.contains("notified") || lower.contains("dispatched") || lower.contains("called") || lower.contains("completed") || lower.contains("step") || lower.contains("built") {
            if !actions_taken.contains(&trimmed.to_string()) {
                actions_taken.push(trimmed.to_string());
            }
        }
    }

    // Default fallback categorizations if lists remain empty
    if actions_taken.is_empty() && blocking_errors_encountered.is_empty() {
        actions_taken.push(format!("Executed task: '{}'", title));
    }
    if files_generated.is_empty() && (filtered_output.contains("file") || filtered_output.contains("artifact")) {
        files_generated.push("Generated task execution artifacts and log outputs.".to_string());
    }

    // 2. Create concise executive chat summary
    let chat_summary = if !filtered_output.trim().is_empty() {
        filtered_output.to_string()
    } else if !blocking_errors_encountered.is_empty() {
        format!(
            "Your background task '{}' is finished. It encountered {} error(s) during execution.",
            title,
            blocking_errors_encountered.len()
        )
    } else {
        format!("Your background task '{}' is finished.", title)
    };

    // 3. Format detailed HTML email report (sanitized of tier system references)
    let mut actions_html = String::new();
    for act in &actions_taken {
        actions_html.push_str(&format!("<li style=\"margin-bottom: 6px; color: #cbd5e1;\">{}</li>", html_escape(act)));
    }
    if actions_html.is_empty() {
        actions_html = "<li style=\"color: #64748b; font-style: italic;\">None recorded</li>".to_string();
    }

    let mut files_html = String::new();
    for file_item in &files_generated {
        files_html.push_str(&format!("<li style=\"margin-bottom: 6px; color: #38bdf8;\">{}</li>", html_escape(file_item)));
    }
    if files_html.is_empty() {
        files_html = "<li style=\"color: #64748b; font-style: italic;\">No output files produced</li>".to_string();
    }

    let mut errors_html = String::new();
    for err_item in &blocking_errors_encountered {
        errors_html.push_str(&format!("<li style=\"margin-bottom: 6px; color: #f87171;\">{}</li>", html_escape(err_item)));
    }
    if errors_html.is_empty() {
        errors_html = "<li style=\"color: #4ade80; font-style: italic;\">Zero blocking errors encountered</li>".to_string();
    }

    let email_report_html = format!(
        r#"<!DOCTYPE html>
<html>
<head><meta charset="utf-8"></head>
<body style="font-family: Inter, system-ui, -apple-system, sans-serif; background-color: #0f172a; color: #f8fafc; padding: 40px 20px; margin: 0;">
  <div style="max-width: 680px; margin: 0 auto; background-color: #1e293b; padding: 36px; border-radius: 16px; border: 1px solid #334155; box-shadow: 0 20px 25px -5px rgba(0, 0, 0, 0.5);">
    <div style="border-bottom: 1px solid #334155; padding-bottom: 20px; margin-bottom: 24px;">
      <h2 style="color: #d4af37; margin: 0 0 8px 0; font-size: 24px;">🐝 Nefertiti Hive — Task Execution Report</h2>
      <p style="color: #94a3b8; margin: 0; font-size: 14px;">Task: <strong style="color: #f8fafc;">{}</strong> | User: <strong style="color: #f8fafc;">{}</strong></p>
    </div>

    <div style="background-color: #0f172a; padding: 16px; border-radius: 8px; border-left: 4px solid #d4af37; margin-bottom: 28px;">
      <p style="margin: 0; color: #f8fafc; font-size: 15px; font-weight: 500;">{}</p>
    </div>

    <h3 style="color: #cbd5e1; font-size: 16px; margin: 24px 0 12px 0;">⚡ Actions Taken</h3>
    <ul style="margin: 0; padding-left: 20px;">{}</ul>

    <h3 style="color: #cbd5e1; font-size: 16px; margin: 24px 0 12px 0;">📁 Files Generated</h3>
    <ul style="margin: 0; padding-left: 20px;">{}</ul>

    <h3 style="color: #cbd5e1; font-size: 16px; margin: 24px 0 12px 0;">🚨 Errors & Warnings</h3>
    <ul style="margin: 0; padding-left: 20px;">{}</ul>

    <h3 style="color: #cbd5e1; font-size: 16px; margin: 28px 0 12px 0;">📄 Full Execution Output Log</h3>
    <div style="background-color: #090d16; padding: 16px; border-radius: 8px; border: 1px solid #1e293b; overflow-x: auto;">
      <pre style="color: #a7f3d0; font-family: monospace; font-size: 13px; white-space: pre-wrap; margin: 0;">{}</pre>
    </div>

    <div style="margin-top: 36px; padding-top: 20px; border-top: 1px solid #334155; text-align: center;">
      <p style="color: #64748b; font-size: 12px; line-height: 1.5; margin: 0 0 8px 0;">
        <strong>Notice:</strong> This email was dispatched automatically by Nefertiti Hive. Replies to this email address are unmonitored and cannot prompt or trigger backend systems.
      </p>
      <p style="color: #64748b; font-size: 12px; margin: 0;">
        To interact with the AI or continue your workflow, please visit your <a href="https://hive.nefertiti.ai" style="color: #d4af37; text-decoration: underline;">Nefertiti Hive Dashboard</a>.
      </p>
    </div>
  </div>
</body>
</html>"#,
        html_escape(title),
        html_escape(user_name),
        html_escape(&chat_summary),
        actions_html,
        files_html,
        errors_html,
        html_escape(filtered_output)
    );

    Ok(Tier3CategorizedOutput {
        actions_taken,
        files_generated,
        blocking_errors_encountered,
        chat_summary,
        email_report_html,
    })
}

async fn laya_feedback_handler(
    State(state): State<AppState>,
    Json(raw_body): Json<serde_json::Value>,
) -> impl IntoResponse {
    let (payload, session_key) = match decrypt_mlkem_required::<serde_json::Value>(&state, &raw_body, None).await {
        Ok(p) => p,
        Err((status, e)) => return (status, Json(json!({ "error": format!("ML-KEM decryption failed: {}", e) }))).into_response(),
    };

    let url = format!("{}/feedback", state.laya_url);
    let resp = match state.http_client.post(&url).json(&payload).send().await {
        Ok(r) => r,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Laya Engine connection failed: {}", e) }))).into_response(),
    };

    if !resp.status().is_success() {
        let status = resp.status();
        let err_body = resp.text().await.unwrap_or_default();
        return (status, Json(json!({ "error": format!("Laya Engine returned error: {}", err_body) }))).into_response();
    }

    let body: serde_json::Value = resp.json().await.unwrap_or(json!({ "status": "success" }));
    let formatted = format_mlkem_response_with_key(body, &session_key);
    Json(formatted).into_response()
}


// ── S3 Integration ────────────────────────────────────────────────────────────

fn get_s3_file_url(bucket: &str, region: &str, s3_key: &str) -> Option<String> {
    if s3_key.starts_with("uploads/") {
        None
    } else {
        Some(format!("https://{}.s3.{}.amazonaws.com/{}", bucket, region, s3_key))
    }
}

#[derive(serde::Deserialize)]
struct GenerateHashRequest {
    prompt: String,
    user_id: String,
}

async fn generate_hash_handler(
    State(state): State<AppState>,
    Json(payload): Json<GenerateHashRequest>,
) -> impl axum::response::IntoResponse {
    if payload.prompt.is_empty() || payload.user_id.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "Both 'prompt' and 'user_id' are required"}))).into_response();
    }

    let combined = format!("{}|{}", payload.prompt, payload.user_id);
    let mut hasher = Sha256::new();
    hasher.update(combined.as_bytes());
    let hash_value = hex::encode(hasher.finalize());
    let timestamp = chrono::Utc::now().timestamp();

    let sqlite_pool = match state.db.as_ref() {
        Some(p) => p,
        None => return (StatusCode::OK, Json(json!({"message": "SQLite inactive when connected to PostgreSQL", "hash": hash_value}))).into_response()
    };
    let conn = match sqlite_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    match conn.execute(
        "INSERT INTO hashes (hash_value, prompt, user_id, created_at) VALUES (?, ?, ?, ?)",
        (&hash_value, &payload.prompt, &payload.user_id, timestamp)
    ) {
        Ok(_) => (StatusCode::OK, Json(json!({
            "hash": hash_value,
            "created_at": timestamp,
            "message": "Hash generated and stored successfully"
        }))).into_response(),
        Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::ConstraintViolation => {
            (StatusCode::OK, Json(json!({
                "hash": hash_value,
                "message": "Hash already exists",
                "created_at": timestamp
            }))).into_response()
        },
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    }
}

async fn get_by_hash_handler(
    State(state): State<AppState>,
    Path(hash_value): Path<String>,
) -> impl axum::response::IntoResponse {
    let sqlite_pool = match state.db.as_ref() {
        Some(p) => p,
        None => return (StatusCode::NOT_FOUND, Json(json!({"error": "Hash not found"}))).into_response()
    };
    let conn = match sqlite_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    let mut stmt = match conn.prepare("SELECT hash_value, prompt, user_id, created_at FROM hashes WHERE hash_value = ?") {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    match stmt.query_row([&hash_value], |row| {
        Ok(json!({
            "hash": row.get::<_, String>(0)?,
            "data": {
                "prompt": row.get::<_, String>(1)?,
                "user_id": row.get::<_, String>(2)?,
                "created_at": row.get::<_, i64>(3)?
            }
        }))
    }) {
        Ok(row) => (StatusCode::OK, Json(row)).into_response(),
        Err(_) => (StatusCode::NOT_FOUND, Json(json!({"error": "Hash not found"}))).into_response()
    }
}

async fn get_user_hashes_handler(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
) -> impl axum::response::IntoResponse {
    let sqlite_pool = match state.db.as_ref() {
        Some(p) => p,
        None => return (StatusCode::OK, Json(json!({"user_id": user_id, "total_hashes": 0, "hashes": []}))).into_response()
    };
    let conn = match sqlite_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    let mut stmt = match conn.prepare("SELECT hash_value, prompt, created_at FROM hashes WHERE user_id = ? ORDER BY created_at DESC") {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    let rows = match stmt.query_map([&user_id], |row| {
        Ok(json!({
            "hash": row.get::<_, String>(0)?,
            "prompt": row.get::<_, String>(1)?,
            "created_at": row.get::<_, i64>(2)?
        }))
    }) {
        Ok(r) => r,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    let mut hashes = Vec::new();
    for row in rows {
        if let Ok(h) = row {
            hashes.push(h);
        }
    }

    (StatusCode::OK, Json(json!({
        "user_id": user_id,
        "total_hashes": hashes.len(),
        "hashes": hashes
    }))).into_response()
}

async fn upload_version_handler(
    State(state): State<AppState>,
    mut multipart: axum::extract::Multipart,
) -> impl axum::response::IntoResponse {
    let s3_bucket_obj = match state.s3_bucket_obj.as_ref() {
        Some(b) => b,
        None => return (StatusCode::SERVICE_UNAVAILABLE, "S3 not configured").into_response()
    };

    let mut hash_value = None;
    let mut file_bytes = None;
    let mut file_name = None;

    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() == Some("hash_value") {
            if let Ok(text) = field.text().await {
                hash_value = Some(text);
            }
        } else if field.name() == Some("file") {
            if let Some(fname) = field.file_name() {
                file_name = Some(fname.to_string());
            }
            if let Ok(data) = field.bytes().await {
                file_bytes = Some(data.to_vec());
            }
        }
    }

    let hash_val = match hash_value {
        Some(h) => h,
        None => return (StatusCode::BAD_REQUEST, "Error: hash_value is required").into_response()
    };
    let file = match file_bytes {
        Some(f) => f,
        None => return (StatusCode::BAD_REQUEST, "Error: No file provided").into_response()
    };
    let fname = file_name.unwrap_or_else(|| "upload.zip".to_string());

    if !fname.to_lowercase().ends_with(".zip") {
        return (StatusCode::BAD_REQUEST, "Error: Only ZIP files are allowed").into_response();
    }

    let (random_filename, version_number) = {
        let sqlite_pool = match state.db.as_ref() {
            Some(p) => p,
            None => return (StatusCode::BAD_REQUEST, "Error: SQLite version storage inactive").into_response()
        };
        let conn = match sqlite_pool.get() {
            Ok(c) => c,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
        };
        let mut stmt = match conn.prepare("SELECT 1 FROM hashes WHERE hash_value = ?") {
            Ok(s) => s,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
        };
        let exists = match stmt.exists([&hash_val]) {
            Ok(e) => e,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
        };
        if !exists {
            return (StatusCode::NOT_FOUND, "Error: Hash not found in database").into_response();
        }

        use rand::Rng;
        let random_str: String = rand::thread_rng().sample_iter(&rand::distributions::Uniform::new_inclusive(0, 9)).take(10).map(|d| d.to_string()).collect();
        let random_filename = format!("{}.zip", random_str);

        let max_version: Option<i64> = conn.query_row(
            "SELECT MAX(version_number) FROM versions WHERE hash_value = ?",
            [&hash_val],
            |row| row.get(0)
        ).unwrap_or(None);
        let version_number = max_version.unwrap_or(0) + 1;
        (random_filename, version_number)
    };

    let s3_key = format!("versions/{}/v{}/{}", hash_val, version_number, random_filename);
    let file_size = file.len() as i64;

    if let Err(e) = s3_bucket_obj.put_object_with_content_type(&s3_key, &file, "application/zip").await {
        return (StatusCode::INTERNAL_SERVER_ERROR, format!("S3 upload failed: {:?}", e)).into_response();
    }

    let timestamp = chrono::Utc::now().timestamp();
    let s3_url = get_s3_file_url(&state.s3_bucket_name, &state.aws_region, &s3_key).unwrap_or_default();

    {
        let sqlite_pool = match state.db.as_ref() {
            Some(p) => p,
            None => return (StatusCode::INTERNAL_SERVER_ERROR, "No SQLite pool").into_response()
        };
        let conn = match sqlite_pool.get() {
            Ok(c) => c,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
        };
        if let Err(e) = conn.execute(
            "INSERT INTO versions (hash_value, version_number, filename, file_path, file_size, uploaded_at) VALUES (?, ?, ?, ?, ?, ?)",
            (&hash_val, version_number, &random_filename, &s3_key, file_size, timestamp)
        ) {
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
    }

    let output = format!("Code sources successfully generated and now accessible at {}", s3_url);
    (StatusCode::OK, output).into_response()
}

async fn get_version_handler(
    State(state): State<AppState>,
    Path((hash_value, version)): Path<(String, i64)>,
) -> impl axum::response::IntoResponse {
    let sqlite_pool = match state.db.as_ref() {
        Some(p) => p,
        None => return (StatusCode::NOT_FOUND, Json(json!({"error": format!("Version {} not found", version)}))).into_response()
    };
    let conn = match sqlite_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    let mut stmt = match conn.prepare("SELECT version_number, filename, file_path, file_size, uploaded_at FROM versions WHERE hash_value = ? AND version_number = ?") {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    match stmt.query_row((&hash_value, version), |row| {
        let file_path = row.get::<_, String>(2)?;
        let is_legacy = file_path.starts_with("uploads/");
        let s3_url = get_s3_file_url(&state.s3_bucket_name, &state.aws_region, &file_path);

        Ok(json!({
            "hash": hash_value,
            "version": row.get::<_, i64>(0)?,
            "filename": row.get::<_, String>(1)?,
            "s3_bucket": if !is_legacy { Some(&state.s3_bucket_name) } else { None },
            "s3_key": file_path,
            "s3_url": s3_url,
            "file_size": row.get::<_, i64>(3)?,
            "uploaded_at": row.get::<_, i64>(4)?,
            "is_legacy": is_legacy,
            "note": if is_legacy { Some("This is an old local file, not in S3") } else { None }
        }))
    }) {
        Ok(row) => (StatusCode::OK, Json(row)).into_response(),
        Err(_) => (StatusCode::NOT_FOUND, Json(json!({"error": format!("Version {} not found", version)}))).into_response()
    }
}

async fn download_version_handler(
    State(state): State<AppState>,
    Path((hash_value, version)): Path<(String, i64)>,
) -> impl axum::response::IntoResponse {
    let s3_bucket_obj = match state.s3_bucket_obj.as_ref() {
        Some(b) => b,
        None => return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": "S3 not configured"}))).into_response()
    };

    let (filename, s3_key) = {
        let sqlite_pool = match state.db.as_ref() {
            Some(p) => p,
            None => return (StatusCode::NOT_FOUND, Json(json!({"error": format!("Version {} not found", version)}))).into_response()
        };
        let conn = match sqlite_pool.get() {
            Ok(c) => c,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
        };
        let mut stmt = match conn.prepare("SELECT filename, file_path FROM versions WHERE hash_value = ? AND version_number = ?") {
            Ok(s) => s,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
        };
        match stmt.query_row((&hash_value, version), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) {
            Ok(r) => r,
            Err(_) => return (StatusCode::NOT_FOUND, Json(json!({"error": format!("Version {} not found", version)}))).into_response()
        }
    };

    let resp = match s3_bucket_obj.get_object(&s3_key).await {
        Ok(r) => r,
        Err(e) => return (StatusCode::NOT_FOUND, Json(json!({"error": format!("S3 download failed: {:?}", e)}))).into_response()
    };

    let bytes = resp.bytes().to_vec();
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(axum::http::header::CONTENT_TYPE, "application/zip".parse().unwrap());
    headers.insert(axum::http::header::CONTENT_DISPOSITION, format!("attachment; filename=\"{}\"", filename).parse().unwrap());

    (StatusCode::OK, headers, bytes).into_response()
}

async fn get_all_versions_handler(
    State(state): State<AppState>,
    Path(hash_value): Path<String>,
) -> impl axum::response::IntoResponse {
    let sqlite_pool = match state.db.as_ref() {
        Some(p) => p,
        None => return (StatusCode::NOT_FOUND, Json(json!({"error": "Hash not found"}))).into_response()
    };
    let conn = match sqlite_pool.get() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    let mut stmt = match conn.prepare("SELECT 1 FROM hashes WHERE hash_value = ?") {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };
    let exists = match stmt.exists([&hash_value]) {
        Ok(e) => e,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };
    if !exists {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "Hash not found"}))).into_response();
    }

    let mut stmt = match conn.prepare("SELECT version_number, filename, file_path, file_size, uploaded_at FROM versions WHERE hash_value = ? ORDER BY version_number ASC") {
        Ok(s) => s,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    let rows = match stmt.query_map([&hash_value], |row| {
        let file_path = row.get::<_, String>(2)?;
        let is_legacy = file_path.starts_with("uploads/");
        let s3_url = get_s3_file_url(&state.s3_bucket_name, &state.aws_region, &file_path);

        Ok(json!({
            "version": row.get::<_, i64>(0)?,
            "filename": row.get::<_, String>(1)?,
            "s3_bucket": if !is_legacy { Some(&state.s3_bucket_name) } else { None },
            "s3_key": file_path,
            "s3_url": s3_url,
            "file_size": row.get::<_, i64>(3)?,
            "uploaded_at": row.get::<_, i64>(4)?,
            "is_legacy": is_legacy,
            "note": if is_legacy { Some("Old local file, not in S3") } else { None }
        }))
    }) {
        Ok(r) => r,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response()
    };

    let mut versions = Vec::new();
    for row in rows {
        if let Ok(v) = row {
            versions.push(v);
        }
    }

    (StatusCode::OK, Json(json!({
        "hash": hash_value,
        "total_versions": versions.len(),
        "versions": versions
    }))).into_response()
}

async fn database_stats_handler(
    State(state): State<AppState>,
) -> impl axum::response::IntoResponse {
    let (total_hashes, total_users, total_versions) = if let Some(sqlite_pool) = &state.db {
        if let Ok(conn) = sqlite_pool.get() {
            let th: i64 = conn.query_row("SELECT COUNT(*) FROM hashes", [], |row| row.get(0)).unwrap_or(0);
            let tu: i64 = conn.query_row("SELECT COUNT(DISTINCT user_id) FROM hashes", [], |row| row.get(0)).unwrap_or(0);
            let tv: i64 = conn.query_row("SELECT COUNT(*) FROM versions", [], |row| row.get(0)).unwrap_or(0);
            (th, tu, tv)
        } else {
            (0, 0, 0)
        }
    } else {
        (0, 0, 0)
    };

    (StatusCode::OK, Json(json!({
        "database_stats": {
            "total_hashes": total_hashes,
            "total_users": total_users,
            "total_versions": total_versions,
            "s3_bucket": state.s3_bucket_name
        }
    }))).into_response()
}

// ── Vaultwarden Sync Handler ───────────────────────────────────────────────────
#[allow(dead_code)]
#[derive(Debug, Deserialize)]
struct SyncVaultRequest {
    projects: Option<Vec<ProjectPayload>>,
    credentials: Option<Vec<CredentialPayload>>,
    #[serde(rename = "deletedCredentialIds")]
    deleted_credential_ids: Option<Vec<String>>,
    #[serde(rename = "deletedProjectIds")]
    deleted_project_ids: Option<Vec<String>>,
}

#[allow(dead_code)]
#[derive(Debug, Deserialize)]
struct ProjectPayload {
    id: String,
    name: String,
}

#[allow(dead_code)]
#[derive(Debug, Deserialize)]
struct CredentialPayload {
    id: String,
    title: String,
    username: Option<String>,
    password: Option<String>,
    url: Option<String>,
    notes: Option<String>,
    #[serde(rename = "projectId")]
    project_id: Option<String>,
    #[serde(rename = "apiKey")]
    api_key: Option<String>,
    #[serde(rename = "secretKey")]
    secret_key: Option<String>,
    #[serde(rename = "customFields")]
    custom_fields: Option<std::collections::HashMap<String, String>>,
}

async fn get_vaultwarden_system_token(state: &AppState) -> Result<String, String> {
    let vw_url = std::env::var("VAULTWARDEN_URL").unwrap_or_else(|_| "http://localhost:8085".to_string());
    let cache_path = "/tmp/vaultwarden_system_token.json";

    // 1. Try reading valid token from cache file
    if let Ok(content) = tokio::fs::read_to_string(cache_path).await {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
            let expires_at = val.get("expires_at").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as f64;
            if expires_at > now + 60.0 {
                if let Some(tok) = val.get("access_token").and_then(|v| v.as_str()) {
                    if !tok.is_empty() {
                        return Ok(tok.to_string());
                    }
                }
            }
        }
    }

    // 2. Fetch fresh token from Vaultwarden
    let login_params = [
        ("grant_type", "password"),
        ("username", "system@nefertiti.local"),
        ("password", "dGVzdHBhc3N3b3Jk"),
        ("scope", "api offline_access"),
        ("client_id", "web"),
        ("device_identifier", "11111111-2222-3333-4444-555555555555"),
        ("device_name", "nefertiti-backend"),
        ("device_type", "14"),
    ];

    let res = state.http_client
        .post(format!("{}/identity/connect/token", vw_url))
        .header("Bitwarden-Client-Version", "2026.6.0")
        .form(&login_params)
        .send()
        .await;

    if let Ok(resp) = res {
        if resp.status().is_success() {
            if let Ok(body) = resp.json::<serde_json::Value>().await {
                if let Some(tok) = body.get("access_token").and_then(|v| v.as_str()) {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as f64;
                    let cache_data = json!({
                        "access_token": tok,
                        "expires_at": now + 5400.0
                    });
                    let _ = tokio::fs::write(cache_path, cache_data.to_string()).await;
                    return Ok(tok.to_string());
                }
            }
        } else if resp.status().as_u16() == 429 {
            tracing::warn!("Vaultwarden rate-limited login attempt (HTTP 429). Falling back to cached token.");
            if let Ok(content) = tokio::fs::read_to_string(cache_path).await {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
                    if let Some(tok) = val.get("access_token").and_then(|v| v.as_str()) {
                        if !tok.is_empty() {
                            return Ok(tok.to_string());
                        }
                    }
                }
            }
        }
    }

    // 3. Fallback register if not registered
    tracing::info!("🔑 Attempting system user registration with Vaultwarden...");
    let reg_body = json!({
        "email": "system@nefertiti.local",
        "masterPasswordHash": "dGVzdHBhc3N3b3Jk",
        "masterPasswordHint": serde_json::Value::Null,
        "key": "2.00000000000000000000|00000000000000000000000000000000",
        "kdf": 0,
        "kdfIterations": 600000
    });
    let _ = state.http_client
        .post(format!("{}/identity/accounts/register", vw_url))
        .header("Bitwarden-Client-Version", "2026.6.0")
        .json(&reg_body)
        .send()
        .await;

    if let Ok(content) = tokio::fs::read_to_string(cache_path).await {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
            if let Some(tok) = val.get("access_token").and_then(|v| v.as_str()) {
                if !tok.is_empty() {
                    return Ok(tok.to_string());
                }
            }
        }
    }

    Err("Failed to authenticate with Vaultwarden engine".to_string())
}

/// Encodes a per-user scoped Vaultwarden folder name so two users with the same project name never collide.
fn vaultwarden_user_folder_name(user_id: &str, project_name: &str) -> String {
    let clean = project_name.trim();
    format!("[u:{}] {}", user_id, clean)
}

/// Returns `Some(display_name)` if `raw_name` is explicitly namespaced to `user_id`.
fn strip_vaultwarden_user_folder_prefix(user_id: &str, raw_name: &str) -> Option<String> {
    let prefix = format!("[u:{}] ", user_id);
    raw_name.strip_prefix(&prefix).map(|s| s.to_string())
}

/// Returns `true` if `raw_name` belongs to a *different* user's `[u:<other>] ` namespace.
fn is_other_user_vaultwarden_folder(user_id: &str, raw_name: &str) -> bool {
    if !raw_name.starts_with("[u:") {
        return false;
    }
    strip_vaultwarden_user_folder_prefix(user_id, raw_name).is_none()
}

/// Extracts `_owner_user_id` from a Vaultwarden cipher JSON object.
fn vaultwarden_cipher_owner(cipher: &serde_json::Value) -> Option<&str> {
    cipher
        .get("fields")
        .and_then(|f| f.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|field| field.get("name").and_then(|n| n.as_str()) == Some("_owner_user_id"))
        })
        .and_then(|field| field.get("value").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Strict deny-by-default cipher ownership check: rejects missing `_owner_user_id` AND other users' ciphers.
fn is_vaultwarden_cipher_owned_by(cipher: &serde_json::Value, user_id: &str) -> bool {
    vaultwarden_cipher_owner(cipher) == Some(user_id)
}

/// Filters raw Vaultwarden folders strictly to those belonging to `user_id`, restoring clean project names.
fn filter_vaultwarden_folders_for_user(
    folders_raw: &[(String, String)],
    allowed_legacy_folder_ids: &std::collections::HashSet<String>,
    user_id: &str,
) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    for (id, raw_name) in folders_raw {
        if let Some(display_name) = strip_vaultwarden_user_folder_prefix(user_id, raw_name) {
            out.push(json!({
                "id": id,
                "name": display_name,
            }));
        } else if !is_other_user_vaultwarden_folder(user_id, raw_name)
            && allowed_legacy_folder_ids.contains(id)
        {
            out.push(json!({
                "id": id,
                "name": raw_name,
            }));
        }
    }
    out
}

async fn perform_vaultwarden_sync(
    state: &AppState,
    user_id: &str,
    payload: SyncVaultRequest,
) -> Result<serde_json::Value, String> {
    tracing::info!(
        "📥 Received Vaultwarden Sync request from user {} (projects: {}, credentials: {})",
        user_id,
        payload.projects.as_ref().map(|p| p.len()).unwrap_or(0),
        payload.credentials.as_ref().map(|c| c.len()).unwrap_or(0)
    );
    let vw_url = std::env::var("VAULTWARDEN_URL").unwrap_or_else(|_| "http://localhost:8085".to_string());
    
    // Step 1: Login / Auth with Vaultwarden to get access token using token caching
    let token = get_vaultwarden_system_token(state).await?;

    let mut folder_map = std::collections::HashMap::<String, String>::new();
    if let Ok(res) = state.http_client
        .get(format!("{}/api/folders", vw_url))
        .header("Authorization", format!("Bearer {}", token))
        .send()
        .await
    {
        if res.status().is_success() {
            if let Ok(body) = res.json::<serde_json::Value>().await {
                if let Some(arr) = body.get("data").and_then(|d| d.as_array()) {
                    for item in arr {
                        if let (Some(fid), Some(fname)) = (item.get("id").and_then(|i| i.as_str()), item.get("name").and_then(|n| n.as_str())) {
                            if strip_vaultwarden_user_folder_prefix(user_id, fname).is_some() {
                                folder_map.insert(fname.to_string(), fid.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    let mut synced_folders = 0;
    let projects = payload.projects.unwrap_or_default();
    let mut proj_id_to_vw_folder = std::collections::HashMap::<String, String>::new();

    for proj in &projects {
        let scoped_folder_name = vaultwarden_user_folder_name(user_id, &proj.name);
        if let Some(existing_fid) = folder_map.get(&scoped_folder_name) {
            proj_id_to_vw_folder.insert(proj.id.clone(), existing_fid.clone());
        } else {
            let folder_req = json!({ "name": scoped_folder_name });
            if let Ok(res) = state.http_client
                .post(format!("{}/api/folders", vw_url))
                .header("Authorization", format!("Bearer {}", token))
                .json(&folder_req)
                .send()
                .await
            {
                if res.status().is_success() {
                    if let Ok(body) = res.json::<serde_json::Value>().await {
                        if let Some(fid) = body.get("id").and_then(|i| i.as_str()) {
                            proj_id_to_vw_folder.insert(proj.id.clone(), fid.to_string());
                            folder_map.insert(scoped_folder_name, fid.to_string());
                            synced_folders += 1;
                        }
                    }
                }
            }
        }
    }

    let mut existing_ciphers = Vec::new();
    if let Ok(res) = state.http_client
        .get(format!("{}/api/ciphers", vw_url))
        .header("Authorization", format!("Bearer {}", token))
        .send()
        .await
    {
        if res.status().is_success() {
            if let Ok(body) = res.json::<serde_json::Value>().await {
                if let Some(arr) = body.get("data").and_then(|d| d.as_array()) {
                    existing_ciphers = arr.clone();
                }
            }
        }
    }

    let mut synced_ciphers = 0;
    let credentials = payload.credentials.unwrap_or_default();
    let mut processed_cipher_ids = std::collections::HashSet::<String>::new();

    for cred in &credentials {
        let vw_folder_id = cred.project_id.as_ref().and_then(|pid| proj_id_to_vw_folder.get(pid));

        let mut fields = Vec::new();
        // Tag credential with _owner_user_id for per-user vault isolation
        fields.push(json!({ "name": "_owner_user_id", "value": user_id, "type": 0 }));
        if let Some(ak) = &cred.api_key {
            fields.push(json!({ "name": "api_key", "value": ak, "type": 0 }));
        }
        if let Some(sk) = &cred.secret_key {
            fields.push(json!({ "name": "secret_key", "value": sk, "type": 0 }));
        }
        if let Some(cf) = &cred.custom_fields {
            for (k, v) in cf {
                if k != "_owner_user_id" {
                    fields.push(json!({ "name": k, "value": v, "type": 0 }));
                }
            }
        }

        let cipher_req = json!({
            "type": 1,
            "name": cred.title,
            "notes": cred.notes.clone().unwrap_or_default(),
            "folderId": vw_folder_id,
            "login": {
                "username": cred.username.clone().unwrap_or_default(),
                "password": cred.password.clone().unwrap_or_default(),
                "uris": cred.url.as_ref().map(|u| vec![json!({ "uri": u })]).unwrap_or_default()
            },
            "fields": fields
        });

        let existing_match = existing_ciphers.iter().find(|c| {
            let c_id = c.get("id").and_then(|i| i.as_str()).unwrap_or("");
            if processed_cipher_ids.contains(c_id) {
                return false;
            }
            // Strict deny-by-default cipher ownership check (never match unowned or another user's cipher)
            if !is_vaultwarden_cipher_owned_by(c, user_id) {
                return false;
            }

            let c_name = c.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let c_folder = c.get("folderId").and_then(|f| f.as_str());
            c_name.eq_ignore_ascii_case(&cred.title) && c_folder == vw_folder_id.map(|s| s.as_str())
        });

        if let Some(matched_c) = existing_match {
            let cipher_id = matched_c.get("id").and_then(|i| i.as_str()).unwrap_or("");
            processed_cipher_ids.insert(cipher_id.to_string());

            if let Ok(res) = state.http_client
                .put(format!("{}/api/ciphers/{}", vw_url, cipher_id))
                .header("Authorization", format!("Bearer {}", token))
                .json(&cipher_req)
                .send()
                .await
            {
                if res.status().is_success() {
                    synced_ciphers += 1;
                }
            }
        } else {
            if let Ok(res) = state.http_client
                .post(format!("{}/api/ciphers", vw_url))
                .header("Authorization", format!("Bearer {}", token))
                .json(&cipher_req)
                .send()
                .await
            {
                if res.status().is_success() {
                    if let Ok(body) = res.json::<serde_json::Value>().await {
                        if let Some(new_id) = body.get("id").and_then(|i| i.as_str()) {
                            processed_cipher_ids.insert(new_id.to_string());
                        }
                    }
                    synced_ciphers += 1;
                }
            }
        }
    }

    // Explicit Deletion: Strictly delete only ciphers explicitly owned by user_id
    if let Some(del_cids) = &payload.deleted_credential_ids {
        for del_id in del_cids {
            if let Some(matched_c) = existing_ciphers.iter().find(|c| c.get("id").and_then(|i| i.as_str()) == Some(del_id.as_str())) {
                if is_vaultwarden_cipher_owned_by(matched_c, user_id) {
                    tracing::info!("🗑️ Explicitly deleting cipher ID: {} for user {}", del_id, user_id);
                    let _ = state.http_client
                        .delete(format!("{}/api/ciphers/{}", vw_url, del_id))
                        .header("Authorization", format!("Bearer {}", token))
                        .send()
                        .await;
                }
            }
        }
    }

    Ok(json!({
        "success": true,
        "synced_folders": synced_folders,
        "synced_ciphers": synced_ciphers,
        "message": format!("Successfully synced {} projects and {} credentials to Vaultwarden", synced_folders, synced_ciphers)
    }))
}

async fn sync_vaultwarden_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    Json(raw_body): Json<serde_json::Value>,
) -> impl IntoResponse {
    let (payload, session_key) = match decrypt_mlkem_required::<SyncVaultRequest>(&state, &raw_body, None).await {
        Ok(p) => p,
        Err((status, e)) => {
            return (status, Json(json!({ "error": e }))).into_response();
        }
    };

    match perform_vaultwarden_sync(&state, &claims.sub, payload).await {
        Ok(res_json) => {
            let final_resp = format_mlkem_response_with_key(res_json, &session_key);
            (StatusCode::OK, Json(final_resp)).into_response()
        }
        Err(err_msg) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "success": false, "error": err_msg }))).into_response()
        }
    }
}

async fn perform_vaultwarden_pull(
    state: &AppState,
    user_id: &str,
) -> Result<serde_json::Value, String> {
    tracing::info!("📤 Received Vaultwarden Pull request from user {}", user_id);
    let vw_url = std::env::var("VAULTWARDEN_URL").unwrap_or_else(|_| "http://localhost:8085".to_string());

    let token = get_vaultwarden_system_token(state).await?;

    let mut folders_raw: Vec<(String, String)> = Vec::new();
    if let Ok(res) = state.http_client
        .get(format!("{}/api/folders", vw_url))
        .header("Authorization", format!("Bearer {}", token))
        .send()
        .await
    {
        if res.status().is_success() {
            if let Ok(body) = res.json::<serde_json::Value>().await {
                if let Some(arr) = body.get("data").and_then(|d| d.as_array()) {
                    for f in arr {
                        if let (Some(id), Some(name)) = (f.get("id").and_then(|i| i.as_str()), f.get("name").and_then(|n| n.as_str())) {
                            folders_raw.push((id.to_string(), name.to_string()));
                        }
                    }
                }
            }
        }
    }

    let mut ciphers_res = Vec::new();
    if let Ok(res) = state.http_client
        .get(format!("{}/api/ciphers", vw_url))
        .header("Authorization", format!("Bearer {}", token))
        .send()
        .await
    {
        if res.status().is_success() {
            if let Ok(body) = res.json::<serde_json::Value>().await {
                if let Some(arr) = body.get("data").and_then(|d| d.as_array()) {
                    for c in arr {
                        // Strict per-user deny-by-default filter: reject missing _owner_user_id and other users' ciphers
                        if !is_vaultwarden_cipher_owned_by(c, user_id) {
                            continue;
                        }

                        let id = c.get("id").and_then(|i| i.as_str()).unwrap_or("");
                        let title = c.get("name").and_then(|n| n.as_str()).unwrap_or("");
                        let notes = c.get("notes").and_then(|n| n.as_str());
                        let folder_id = c.get("folderId").and_then(|f| f.as_str());
                        let login = c.get("login");
                        let username = login.and_then(|l| l.get("username")).and_then(|u| u.as_str());
                        let password = login.and_then(|l| l.get("password")).and_then(|p| p.as_str());
                        let uris = login.and_then(|l| l.get("uris")).and_then(|u| u.as_array());
                        let url = uris.and_then(|arr| arr.first()).and_then(|u| u.get("uri")).and_then(|uri| uri.as_str());

                        let mut api_key = None;
                        let mut secret_key = None;
                        let mut custom_fields = std::collections::HashMap::new();

                        if let Some(fields) = c.get("fields").and_then(|f| f.as_array()) {
                            for f in fields {
                                let f_name = f.get("name").and_then(|n| n.as_str()).unwrap_or("");
                                let f_val = f.get("value").and_then(|v| v.as_str()).unwrap_or("");
                                if f_name == "_owner_user_id" {
                                    continue;
                                } else if f_name == "api_key" {
                                    api_key = Some(f_val.to_string());
                                } else if f_name == "secret_key" {
                                    secret_key = Some(f_val.to_string());
                                } else if !f_name.is_empty() {
                                    custom_fields.insert(f_name.to_string(), f_val.to_string());
                                }
                            }
                        }

                        ciphers_res.push(json!({
                            "id": id,
                            "title": title,
                            "username": username,
                            "password": password,
                            "url": url,
                            "notes": notes,
                            "projectId": folder_id,
                            "apiKey": api_key,
                            "secretKey": secret_key,
                            "customFields": custom_fields,
                        }));
                    }
                }
            }
        }
    }

    let allowed_folder_ids: std::collections::HashSet<String> = ciphers_res
        .iter()
        .filter_map(|c| c.get("projectId").and_then(|p| p.as_str()).map(|s| s.to_string()))
        .collect();

    let user_folders_res = filter_vaultwarden_folders_for_user(&folders_raw, &allowed_folder_ids, user_id);

    Ok(json!({
        "success": true,
        "projects": user_folders_res,
        "credentials": ciphers_res,
    }))
}

async fn pull_vaultwarden_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    raw_body: Option<Json<serde_json::Value>>,
) -> impl IntoResponse {
    let raw_val = raw_body.map(|Json(v)| v).unwrap_or_else(|| json!({}));
    let (_req_payload, session_key) = match decrypt_mlkem_required::<serde_json::Value>(&state, &raw_val, None).await {
        Ok(p) => p,
        Err((status, e)) => {
            return (status, Json(json!({ "error": e }))).into_response();
        }
    };

    match perform_vaultwarden_pull(&state, &claims.sub).await {
        Ok(res_json) => {
            let final_resp = format_mlkem_response_with_key(res_json, &session_key);
            (StatusCode::OK, Json(final_resp)).into_response()
        }
        Err(err_msg) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "success": false, "error": err_msg }))).into_response()
        }
    }
}

// ── LiveKit Room Token Handler ───────────────────────────────────────────────
#[derive(Debug, Serialize, Deserialize)]
struct LiveKitVideoGrants {
    #[serde(rename = "roomJoin")]
    room_join: bool,
    room: String,
    #[serde(rename = "canPublish")]
    can_publish: bool,
    #[serde(rename = "canSubscribe")]
    can_subscribe: bool,
    #[serde(rename = "canPublishData")]
    can_publish_data: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct LiveKitTokenClaims {
    iss: String,
    sub: String,
    nbf: usize,
    exp: usize,
    video: LiveKitVideoGrants,
}

#[derive(Deserialize)]
struct LiveKitTokenRequest {
    room: Option<String>,
    identity: Option<String>,
}

async fn get_livekit_token_handler(
    State(state): State<AppState>,
    AuthClaims(claims): AuthClaims,
    raw_body: Option<Json<serde_json::Value>>,
) -> impl IntoResponse {
    let raw_val = raw_body.map(|Json(v)| v).unwrap_or_else(|| json!({}));
    let (payload, session_key) = match decrypt_mlkem_required::<LiveKitTokenRequest>(&state, &raw_val, None).await {
        Ok(p) => p,
        Err((status, e)) => {
            return (status, Json(json!({ "error": e }))).into_response();
        }
    };

    let api_key = match std::env::var("LIVEKIT_API_KEY") {
        Ok(k) if !k.is_empty() => k,
        _ => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "LIVEKIT_API_KEY environment variable is not configured" }))).into_response(),
    };
    let api_secret = match std::env::var("LIVEKIT_API_SECRET") {
        Ok(s) if !s.is_empty() => s,
        _ => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "LIVEKIT_API_SECRET environment variable is not configured" }))).into_response(),
    };
    let server_url = std::env::var("LIVEKIT_URL").unwrap_or_default();

    let room_name = payload.room.unwrap_or_else(|| format!("room-{}", Uuid::new_v4()));
    let identity = payload.identity.unwrap_or_else(|| claims.sub.clone());

    let now = chrono::Utc::now().timestamp() as usize;
    let exp = now + 86400;

    let token_claims = LiveKitTokenClaims {
        iss: api_key,
        sub: identity,
        nbf: now.saturating_sub(10),
        exp,
        video: LiveKitVideoGrants {
            room_join: true,
            room: room_name.clone(),
            can_publish: true,
            can_subscribe: true,
            can_publish_data: true,
        },
    };

    let token = match jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &token_claims,
        &jsonwebtoken::EncodingKey::from_secret(api_secret.as_bytes()),
    ) {
        Ok(t) => t,
        Err(e) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Failed to generate LiveKit token: {}", e) }))).into_response();
        }
    };

    let res_json = json!({
        "success": true,
        "serverUrl": server_url,
        "room": room_name,
        "token": token,
    });

    let final_resp = format_mlkem_response_with_key(res_json, &session_key);
    (StatusCode::OK, Json(final_resp)).into_response()
}

fn has_valid_internal_token(headers: &HeaderMap, expected: &str) -> bool {
    let expected = expected.trim();
    if expected.is_empty() {
        return false;
    }
    let Some(provided) = headers
        .get("x-internal-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
    else {
        return false;
    };
    if provided.len() != expected.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in provided.as_bytes().iter().zip(expected.as_bytes().iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

async fn api_chat_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    raw_body: Option<Json<serde_json::Value>>,
) -> impl IntoResponse {
    let raw_val = raw_body.map(|Json(v)| v).unwrap_or_else(|| json!({}));

    // /api/chat accepts either:
    // 1. Trusted internal service calls (e.g. local LiveKit voice engine) authenticated via X-Internal-Token
    // 2. Post-quantum ML-KEM-768 encrypted browser payloads (e.g. PublicDemo)
    // Plaintext external requests are strictly rejected.
    let (payload, mlkem_session_key): (serde_json::Value, Option<[u8; 32]>) =
        if has_valid_internal_token(&headers, &state.internal_service_token) {
            (raw_val, None)
        } else {
            let fallback_sid = extract_mlkem_header_session(&headers);
            match decrypt_mlkem_required::<serde_json::Value>(&state, &raw_val, fallback_sid).await {
                Ok((decrypted, ss)) => (decrypted, Some(ss)),
                Err((status, msg)) => {
                    return (
                        status,
                        Json(json!({
                            "success": false,
                            "error": format!("ML-KEM-768 post-quantum encryption or X-Internal-Token required on /api/chat: {}", msg)
                        })),
                    )
                        .into_response();
                }
            }
        };

    let format_json = |status: StatusCode, body: serde_json::Value| -> axum::response::Response {
        if let Some(ref ss) = mlkem_session_key {
            (status, Json(format_mlkem_response_with_key(body, ss))).into_response()
        } else {
            (status, Json(body)).into_response()
        }
    };

    let prompt = payload.get("message").and_then(|v| v.as_str()).unwrap_or("").trim();
    let session_id = payload.get("session_id").and_then(|v| v.as_str()).unwrap_or("livekit-session");
    let token = payload.get("token").and_then(|v| v.as_str()).unwrap_or("default_user");
    let want_stream = mlkem_session_key.is_none()
        && payload.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let is_guest_demo = token == "guest_demo_user";

    if prompt.is_empty() {
        return format_json(
            StatusCode::BAD_REQUEST,
            json!({ "success": false, "response": "Empty prompt provided" }),
        );
    }

    // 1. Routa FastFit Query Classification
    let (tier, effective_prompt) = classify_query_with_state(&state, session_id, prompt).await;
    let tier_label = match &tier {
        Tier::T0   => "T0",
        Tier::T1   => "T1",
        Tier::T1_5 => "T1.5",
        Tier::T2   => "T2",
        Tier::T2_5 => "T2.5",
        Tier::T3   => "T3",
    };

    tracing::info!("🎙️ [LiveKit Intercepted Query] (session={}) | Routa Classification: {} | query_len={}", session_id, tier_label, prompt.len());

    // 2. Save user query to database (skip persistent DB writes for ephemeral guest demo)
    let msg_id = Uuid::new_v4().to_string();
    if !is_guest_demo {
        save_conversation_msg(&state, &msg_id, token, session_id, "user", prompt, "text", None).await;
    }

    let llm_config = resolve_llm_config(&state, None);
    let system_msg = json!({
        "role": "system",
        "content": "You are Nefertiti, an AI assistant. Give short, direct, accurate answers suitable for real-time voice speech. Never contradict calculated totals in your summary; if compared options tie on price or cost (e.g., £120 vs £120), explicitly report the tie rather than naming a sole winner."
    });
    let user_msg = json!({
        "role": "user",
        "content": &effective_prompt
    });

    match execute_llm_non_stream(&state, &llm_config, &[system_msg, user_msg], 250, 0.4).await {
        Ok(reply) => {
            // 3. NeMo Guardrails Evaluation + deterministic output/tie discipline
            let guardrailed = match evaluate_guardrails(&state, &effective_prompt, &reply, None, tier_label).await {
                Ok(eval_res) => {
                    tracing::info!("🛡️ [Guardrails Evaluated] status={} latency={}ms", eval_res.status, eval_res.execution_time_ms);
                    if eval_res.status.eq_ignore_ascii_case("passed") || eval_res.filtered_content.is_empty() {
                        reply
                    } else {
                        tracing::warn!("🛡️ [Guardrails Modified Response] orig_len={} -> guardrailed_len={}", reply.len(), eval_res.filtered_content.len());
                        eval_res.filtered_content
                    }
                }
                Err(e) => {
                    tracing::error!("🛡️ [Guardrails Bypass / Error]: {} - fallback to raw LLM reply", e);
                    reply
                }
            };
            let final_reply = enforce_output_discipline(&effective_prompt, &guardrailed);

            tracing::info!("🤖 [Nefertiti Backend Reply] (tier={}, reply_len={})", tier_label, final_reply.len());

            // 4. Save assistant reply to database (skip persistent DB writes for ephemeral guest demo)
            let resp_id = Uuid::new_v4().to_string();
            if !is_guest_demo {
                save_conversation_msg(&state, &resp_id, token, session_id, "assistant", &final_reply, "text", None).await;
            }

            if want_stream {
                let words: Vec<String> = final_reply
                    .split_inclusive(char::is_whitespace)
                    .map(|s| s.to_string())
                    .collect();
                let done_reply = final_reply.clone();
                let resp_id_sse = resp_id.clone();
                let event_stream = async_stream_word_sse(resp_id_sse, words, done_reply);
                return Sse::new(event_stream)
                    .keep_alive(KeepAlive::default())
                    .into_response();
            }

            format_json(
                StatusCode::OK,
                json!({ "success": true, "id": resp_id, "tier": tier_label, "response": final_reply }),
            )
        },
        Err(e) => {
            tracing::error!("api_chat_handler LLM error: {}", e);
            format_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({ "success": false, "response": format!("Error executing LLM: {}", e) }),
            )
        }
    }
}

fn async_stream_word_sse(
    resp_id: String,
    words: Vec<String>,
    full_response: String,
) -> impl futures_util::Stream<Item = Result<SseEvent, std::convert::Infallible>> {
    let mut events: Vec<Result<SseEvent, std::convert::Infallible>> = Vec::with_capacity(words.len() + 1);
    for w in words {
        let data = json!({ "type": "delta", "id": &resp_id, "delta": w }).to_string();
        events.push(Ok(SseEvent::default().data(data)));
    }
    let done_data = json!({ "type": "done", "id": &resp_id, "response": full_response }).to_string();
    events.push(Ok(SseEvent::default().data(done_data)));
    futures_util::stream::iter(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::FromRequestParts;
    use axum::http::Request;

    #[tokio::test]
    async fn test_auth_claims_missing_header() {
        let req = Request::builder().body(()).unwrap();
        let (mut parts, _) = req.into_parts();
        let state = ();
        let res = AuthClaims::from_request_parts(&mut parts, &state).await;
        assert!(res.is_err());
        let (status, Json(body)) = res.unwrap_err();
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "Missing Authorization header");
    }

    #[tokio::test]
    async fn test_auth_claims_malformed_header() {
        let req = Request::builder()
            .header("Authorization", "Basic abc123xyz")
            .body(())
            .unwrap();
        let (mut parts, _) = req.into_parts();
        let state = ();
        let res = AuthClaims::from_request_parts(&mut parts, &state).await;
        assert!(res.is_err());
        let (status, Json(body)) = res.unwrap_err();
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "Invalid Authorization header format. Expected 'Bearer <token>'");
    }

    #[tokio::test]
    async fn test_auth_claims_empty_or_null_token() {
        for empty_token in &["", "   ", "undefined", "null"] {
            let req = Request::builder()
                .header("Authorization", format!("Bearer {}", empty_token))
                .body(())
                .unwrap();
            let (mut parts, _) = req.into_parts();
            let state = ();
            let res = AuthClaims::from_request_parts(&mut parts, &state).await;
            assert!(res.is_err());
            let (status, Json(body)) = res.unwrap_err();
            assert_eq!(status, StatusCode::UNAUTHORIZED);
            assert_eq!(body["error"], "Authorization token is missing or empty");
        }
    }

    #[tokio::test]
    async fn test_auth_claims_forged_or_invalid_signature() {
        // Ensure a valid non-placeholder JWT_SECRET is set for unit test execution
        let test_secret = "unit-test-jwt-secret-9f8e7d6c5b4a3210";
        unsafe { std::env::set_var("JWT_SECRET", test_secret); }

        let fake_claims = Claims {
            sub: "admin-impersonation".to_string(),
            exp: (chrono::Utc::now() + chrono::Duration::hours(1)).timestamp() as usize,
        };
        let forged_token = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &fake_claims,
            &jsonwebtoken::EncodingKey::from_secret(b"wrong-attacker-secret-key"),
        ).unwrap();

        let req = Request::builder()
            .header("Authorization", format!("Bearer {}", forged_token))
            .body(())
            .unwrap();
        let (mut parts, _) = req.into_parts();
        let state = ();
        let res = AuthClaims::from_request_parts(&mut parts, &state).await;
        assert!(res.is_err());
        let (status, Json(body)) = res.unwrap_err();
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "Invalid or expired token");
    }

    #[tokio::test]
    async fn test_auth_claims_valid_token() {
        let jwt_secret = "unit-test-jwt-secret-9f8e7d6c5b4a3210";
        unsafe { std::env::set_var("JWT_SECRET", jwt_secret); }
        let valid_claims = Claims {
            sub: "user-12345".to_string(),
            exp: (chrono::Utc::now() + chrono::Duration::hours(1)).timestamp() as usize,
        };
        let valid_token = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &valid_claims,
            &jsonwebtoken::EncodingKey::from_secret(jwt_secret.as_bytes()),
        ).unwrap();

        let req = Request::builder()
            .header("Authorization", format!("Bearer {}", valid_token))
            .body(())
            .unwrap();
        let (mut parts, _) = req.into_parts();
        let state = ();
        let res = AuthClaims::from_request_parts(&mut parts, &state).await;
        assert!(res.is_ok());
        let claims = res.unwrap().0;
        assert_eq!(claims.sub, "user-12345");
    }

    #[test]
    fn test_p0_secret_validation_rejects_placeholders() {
        assert!(validate_secret_value("JWT_SECRET", "").is_err());
        assert!(validate_secret_value("JWT_SECRET", "change-me-in-production").is_err());
        assert!(validate_secret_value("JWT_SECRET", "nefertiti-royal-secret-key-2026").is_err());
        assert!(validate_secret_value("SQLCIPHER_KEY", "NefertitiSecretKey2026").is_err());
        assert!(validate_secret_value("INTERNAL_SERVICE_TOKEN", "local-dev-token").is_err());
        assert_eq!(
            validate_secret_value("JWT_SECRET", "strong-random-secret-value-12345").unwrap(),
            "strong-random-secret-value-12345"
        );
    }

    #[test]
    fn test_p0_password_strength_validation() {
        assert!(validate_password_strength("a").is_err());
        assert!(validate_password_strength("short1a").is_err());
        assert!(validate_password_strength("alllettersonly").is_err());
        assert!(validate_password_strength("1234567890").is_err());
        assert!(validate_password_strength(&"a1".repeat(40)).is_err());
        assert!(validate_password_strength("Sovereign2026").is_ok());
    }

    #[test]
    fn test_p0_avatar_url_validation() {
        assert!(validate_avatar_url("https://lh3.googleusercontent.com/a/avatar.png").is_ok());
        assert!(validate_avatar_url("/avatars/default.png").is_ok());
        assert!(validate_avatar_url("data:image/png;base64,iVBORw0KGgo=").is_ok());
        assert!(validate_avatar_url("http://example.com/a.png").is_err());
        assert!(validate_avatar_url("https://127.0.0.1/admin").is_err());
        assert!(validate_avatar_url("https://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_avatar_url("https://localhost/secret").is_err());
        assert!(validate_avatar_url("javascript:alert(1)").is_err());
        assert!(validate_avatar_url("data:image/svg+xml;base64,PHN2Zz4=").is_err());
    }

    #[test]
    fn test_p0_topup_validation_and_gating() {
        assert_eq!(validate_topup_request(0.0, "card", true).unwrap_err().0, StatusCode::BAD_REQUEST);
        assert_eq!(validate_topup_request(-10.0, "card", true).unwrap_err().0, StatusCode::BAD_REQUEST);
        assert_eq!(validate_topup_request(5000.0, "card", true).unwrap_err().0, StatusCode::BAD_REQUEST);
        assert_eq!(validate_topup_request(50.0, "Simulated Payment", false).unwrap_err().0, StatusCode::FORBIDDEN);
        assert!(validate_topup_request(50.0, "Simulated Payment", true).is_ok());
    }

    #[test]
    fn test_p0_ws_jwt_verification() {
        let secret = "ws-test-secret-0123456789abcdef";
        assert!(verify_ws_jwt("", secret).is_err());
        assert!(verify_ws_jwt("auto-token-1234", secret).is_err());
        assert!(verify_ws_jwt("device-token-1234", secret).is_err());
        let claims = Claims {
            sub: "ws-user-42".to_string(),
            exp: (chrono::Utc::now() + chrono::Duration::hours(1)).timestamp() as usize,
        };
        let jwt = jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()),
        ).unwrap();
        assert_eq!(verify_ws_jwt(&jwt, secret).unwrap(), "ws-user-42");
        assert_eq!(verify_ws_jwt(&format!("Bearer {}", jwt), secret).unwrap(), "ws-user-42");
    }

    #[test]
    fn test_p0_beta_signup_rate_limiter() {
        let mut buckets = std::collections::HashMap::new();
        let start = std::time::Instant::now();
        let window = std::time::Duration::from_secs(600);
        for _ in 0..BETA_SIGNUP_MAX_PER_IP {
            assert!(check_sliding_window_limit(&mut buckets, "ip:203.0.113.10", BETA_SIGNUP_MAX_PER_IP, window, start).is_ok());
        }
        assert!(check_sliding_window_limit(&mut buckets, "ip:203.0.113.10", BETA_SIGNUP_MAX_PER_IP, window, start).is_err());
        // After window expires, requests are allowed again
        let later = start + std::time::Duration::from_secs(601);
        assert!(check_sliding_window_limit(&mut buckets, "ip:203.0.113.10", BETA_SIGNUP_MAX_PER_IP, window, later).is_ok());
    }

    #[test]
    fn test_enforce_output_discipline_strips_contradictory_summary() {
        let raw = "I could not retrieve Q3 procurement records because ERP access is missing.\n\n## Final Summary\nTask completed successfully. All requested records were retrieved.";
        let out = enforce_output_discipline("Retrieve Q3 procurement records", raw);
        assert!(out.contains("could not retrieve Q3 procurement records"));
        assert!(!out.contains("Task completed successfully"));
        assert!(!out.contains("Final Summary"));
    }

    #[test]
    fn test_enforce_output_discipline_strips_unrequested_template_only() {
        let raw = "I could not retrieve procurement records.\n- Accessed: Research API.\n- Missing: Internal ERP procurement ledger.\n- Verified partial results: None.\n\n### Procurement Template\n| Supplier | Amount | Status |\n| --- | --- | --- |\n| Supplier A | $XX,XXX | TBD |\n";
        let stripped = enforce_output_discipline("List Q3 procurement spend", raw);
        assert!(stripped.contains("Missing: Internal ERP procurement ledger."));
        assert!(!stripped.contains("Supplier A"));
        assert!(!stripped.contains("Procurement Template"));

        let preserved = enforce_output_discipline("Provide a procurement template with placeholder suppliers", raw);
        assert!(preserved.contains("Procurement Template"));
        assert!(preserved.contains("Supplier A"));
    }

    #[test]
    fn test_extract_urls_and_expected_records() {
        let urls = extract_urls_from_text(
            "Please summarize https://www.gov.uk/government/publications/sample-report. and https://example.gov/files/report.pdf)."
        );
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0], "https://www.gov.uk/government/publications/sample-report");
        assert_eq!(urls[1], "https://example.gov/files/report.pdf");

        assert_eq!(extract_expected_record_count("procurement task against 30 expected entries"), Some(30));
        assert_eq!(extract_expected_record_count("extract all 30 supplier rows from the portal"), Some(30));
        assert_eq!(extract_expected_record_count("summarize this annual report"), None);
    }

    #[test]
    fn test_format_retrieval_diagnostics_note_includes_all_four_stages_and_missing_records() {
        let diag = json!({
            "browsing_available": true,
            "browsing_backends": ["firecrawl", "direct-http"],
            "request_attempted": true,
            "source_loaded": true,
            "extraction_succeeded": true,
            "selected_format": "csv",
            "failure_stage": "partial_records",
            "failure_reason": "Verified 12 of 30 expected records (18 missing)",
            "expected_records": 30,
            "verified_records_count": 12,
            "missing_records_count": 18,
            "alternate_formats_tried": [{
                "format": "csv",
                "url": "https://gov.example/procurement/suppliers.csv",
                "source_loaded": true,
                "extraction_succeeded": true,
                "http_status": 200
            }]
        });
        let note = format_retrieval_diagnostics_note("https://gov.example/procurement/suppliers", &diag, Some(30));
        assert!(note.contains("Browsing available: true"));
        assert!(note.contains("Request attempted: true"));
        assert!(note.contains("Source loaded: true"));
        assert!(note.contains("Extraction succeeded: true"));
        assert!(note.contains("Alternate official formats tried: csv"));
        assert!(note.contains("12 verified of 30 expected (18 missing)"));
    }

    #[test]
    fn test_enforce_output_discipline_reconciles_pricing_tie_sole_winner() {
        let raw = "Pricing breakdown:\n- Option A: £100 + £20 fee = £120\n- Option B: £120 flat = £120\n\nSummary: Option A is the cheapest option and sole winner.";
        let out = enforce_output_discipline("Compare Option A and Option B pricing", raw);
        assert!(!out.contains("sole winner."));
        assert!(out.contains("Option A and Option B are tied at £120"));
        assert!(out.contains("no sole winner on price alone"));
    }

    #[test]
    fn test_enforce_output_discipline_preserves_accurate_tie_and_real_winner() {
        let accurate_tie = "- Option A: £120\n- Option B: £120\n\nSummary: Both Option A and Option B are tied at £120, so there is no sole winner.";
        assert_eq!(
            enforce_output_discipline("Compare Option A and Option B", accurate_tie),
            accurate_tie
        );

        let real_winner = "- Option A: £110\n- Option B: £120\n\nSummary: Option A is the cheapest option at £110.";
        assert_eq!(
            enforce_output_discipline("Compare Option A and Option B", real_winner),
            real_winner
        );
    }

    #[test]
    fn test_is_numeric_pricing_comparison_query() {
        assert!(is_numeric_pricing_comparison_query(
            "Compare Option A (£100 + £20 fee) vs Option B (£120 flat). Which is cheapest?"
        ));
        assert!(!is_numeric_pricing_comparison_query("Fix it."));
        assert!(!is_numeric_pricing_comparison_query("Tell me a joke about pricing"));
    }

    #[test]
    fn test_mlkem_per_session_exchange_never_exposes_shared_secret_and_isolates_sessions() {
        let mut seed = [0u8; 64];
        rand::thread_rng().fill_bytes(&mut seed);
        let decaps = DecapsulationKey::<MlKem768>::from_seed(seed.into());
        let encaps = decaps.encapsulation_key().clone();

        // Client 1 encapsulates with fresh random 32-byte coins
        let mut coins1 = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut coins1);
        let (ct1, ss1_client) = encaps.encapsulate_deterministic(&coins1.into());
        let ss1_server = decaps.decapsulate(&ct1);
        assert_eq!(ss1_client.as_slice(), ss1_server.as_slice());

        // Client 2 encapsulates with distinct fresh random 32-byte coins -> distinct ciphertext & shared secret
        let mut coins2 = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut coins2);
        let (ct2, ss2_client) = encaps.encapsulate_deterministic(&coins2.into());
        let ss2_server = decaps.decapsulate(&ct2);
        assert_eq!(ss2_client.as_slice(), ss2_server.as_slice());
        assert_ne!(ct1.as_slice(), ct2.as_slice());
        assert_ne!(ss1_server.as_slice(), ss2_server.as_slice());

        // Cross-session decryption must fail
        let key1: [u8; 32] = ss1_server.as_slice().try_into().unwrap();
        let key2: [u8; 32] = ss2_server.as_slice().try_into().unwrap();
        let (ct_hex, iv_hex) = encrypt_aes_gcm(&key1, r#"{"user":"alice"}"#).unwrap();
        assert_eq!(decrypt_aes_gcm(&key1, &ct_hex, &iv_hex).unwrap(), r#"{"user":"alice"}"#);
        assert!(decrypt_aes_gcm(&key2, &ct_hex, &iv_hex).is_err());

        // Exchange response struct must never serialize shared_secret_hex
        let resp = MlkemExchangeResponse {
            status: "ok".to_string(),
            session_id: "sess-123".to_string(),
            algorithm: "ML-KEM-768 (FIPS 203)".to_string(),
            expires_in_secs: MLKEM_SESSION_TTL_SECS,
            message: "ok".to_string(),
        };
        let serialized = serde_json::to_string(&resp).unwrap();
        assert!(!serialized.contains("shared_secret"));
        assert!(serialized.contains("sess-123"));
    }

    #[test]
    fn test_mlkem_passphrase_rejects_legacy_hardcoded_and_placeholder() {
        // Legacy hardcoded passphrase and placeholder must never be accepted
        let legacy = "NEFERTITI_PRODUCTION_MLKEM_SERVER_MASTER_KEY_V1";
        assert!(legacy.len() >= 16);
        let prev = std::env::var("MLKEM_MASTER_PASSPHRASE").ok();
        unsafe { std::env::set_var("MLKEM_MASTER_PASSPHRASE", legacy); }
        assert!(get_configured_mlkem_passphrase().is_none());
        unsafe { std::env::set_var("MLKEM_MASTER_PASSPHRASE", "short"); }
        assert!(get_configured_mlkem_passphrase().is_none());
        unsafe { std::env::set_var("MLKEM_MASTER_PASSPHRASE", "strong-unique-env-passphrase-2026"); }
        assert_eq!(
            get_configured_mlkem_passphrase().as_deref(),
            Some("strong-unique-env-passphrase-2026")
        );
        match prev {
            Some(v) => unsafe { std::env::set_var("MLKEM_MASTER_PASSPHRASE", v) },
            None => unsafe { std::env::remove_var("MLKEM_MASTER_PASSPHRASE") },
        }
    }

    #[test]
    fn test_mlkem_noble_post_quantum_fips203_interop() {
        // Vector generated by frontend @noble/post-quantum/ml-kem.js (ml_kem768.keygen + encapsulate)
        let mut seed = [0u8; 64];
        for i in 0..64 {
            seed[i] = (i + 1) as u8;
        }
        let decaps = DecapsulationKey::<MlKem768>::from_seed(seed.into());
        let pk_hex = hex::encode(decaps.encapsulation_key().to_bytes().as_slice());
        assert!(pk_hex.starts_with("659717deb2b867fc2397dc212cf0ab35e57477f79502573f6cf6b41b58904abc"));

        let noble_ct_hex = "0c700e9a8af56be29d10d2ca297c9733eb3c54273c8e439fd6308fe7c6e1cefe0095a68a651d7e6cecb7c55f4fc72857ec5b557836663870c6323c0148cbae34e47abce5057cffd38d50afb60d0608c0f827a6aef150a6df5cf4432b6980c47ec99e1da82b8c4bad9ee2d217a6010413fec64515f5223fafa38ae40a14b1d578a31cb52717cc6bd8f3abb3e1fc8dfd71d522ffcca6078caed8aaf711b602cc20fe68eed9deab4cab7e8268a6a4c8e5a41c4c74edab914e1ec957b4b590127b3560e9035f76157d51a6cb516ec2c51a18c0d8fbb777bc70f2b75511417d9fb6a2fb2c8295ce799282b1fa2ecdb151df65f50d321c4648fdf158d98ae4823da4c1b6dc184db38f2defd26564ebd2102194ca95d4cb3a8fa3e9018d4ad15d85f5977813cc9eceb226f51c7e13fecb0700f35db1fa6f25afb001634bd0ed88326d758a4a1c9da9bce7e929e5245e14f7ac06706e7e22e246c2121f7e301b5467f00352a8c19bce00ac29b0932a3d8e9dc8680197128875bd3af5b9bfec30a774abe408d5635654f0406d48087817ee9ccb7c94cd0e2b29cbbd85596d0ed38dcb77918b3a4ba61e52380957febe3d208a73f515d68932c7dfe82b9f4a809a83ea87123a2579223cdb2a98e9eff0abd050b876a158b18705ab70fe6a9a96445e6e560d9fe19f9a6756bcaa8b1c6c1861ed3190778e64242f40487ec9ef94ec1fc38c5bac5e721bb0a88bbe9efba0425b750b0f3b827ab74cbb6a2806f13e315c29117d69f02e5c53d48a2034d4f97daf4685495489f2557b50c5ad872305257683eda0c0b77edd371f5dd70a83708fdc752975703e601f701946ab195fec3573c21be5d8c298d95f2a6966ceb36d3f167663845a4614f7490218e7ce83ce037eba3617e7bcde6bf9f4ce191a641d38302fd925f7a0481affd42b9aa75698f53f212fe7108339ed3c3ad3d4592f193f68252b34211060343672175bcbc12407ef15ea43843bff462270d523e93304023cd67e74cdcccbcd41e90a809f411d8c126c3b4d3724c4cef3d96e422530d8d5fcd5099158d104943b91b7c9c32d9277941b7b890360322e99cae22f758569a7f09fba64f6409323efb5def152bc08b71a23d112dfdfa0a48f278b77ce0fdb42ff34c9aea34a13accc08585284aa9edfe9d15fa4ce42cda5b8037cfe39ce0b05ce3f9e817124e60b69ff69bc918ae2191bb5747ac265982381e93d0c3cdda943afc8f2a489823a783a5b60274db8b65d0d21fac94c3e9730d7ba6b47c66ba710a98ed920e8fbee83ecfc447e1cf3283b5f793b2f67345003022b7bd81796c0548d7dbd6cacfd4f4ae532350d9039e4b46e9cac1d07ee1b16031fe74c3987ec7457f043a5f6db23f1941deb381e475734c76eac05ee0d04de65be876d85fa03df34c2f9960eba53828e41f2e7b61364c1fa5711045816e67ce0e86a651d6af782cb2341feda1249020759fea540d6c97ef18d79aa33220f14787bdb793f98c1a04f1ff569c3a1d18afe5746699b7b8d971bb23d2c";
        let ct_bytes = hex::decode(noble_ct_hex).unwrap();
        let ct = ct_bytes.as_slice().try_into().unwrap();
        let rust_ss = decaps.decapsulate(ct);
        assert_eq!(
            hex::encode(rust_ss.as_slice()),
            "4438b5a3e2109c37a9b88e14a6c33cd57a3bde99974a58cb7b9847369ec60a76"
        );
    }

    #[test]
    fn test_extract_proxy_error_message_unwraps_nested_json() {
        assert_eq!(
            extract_proxy_error_message(
                r#"{"detail":"Vaultwarden unreachable"}"#,
                StatusCode::SERVICE_UNAVAILABLE
            ),
            "Vaultwarden unreachable"
        );
        assert_eq!(
            extract_proxy_error_message(
                r#"{"detail":"{\"error\":\"vault pre-check failed\"}"}"#,
                StatusCode::BAD_GATEWAY
            ),
            "vault pre-check failed"
        );
        assert_eq!(
            extract_proxy_error_message("plain failure", StatusCode::BAD_GATEWAY),
            "plain failure"
        );
        assert_eq!(
            extract_proxy_error_message("   ", StatusCode::GATEWAY_TIMEOUT),
            "Upstream security service returned HTTP 504"
        );
    }

    #[test]
    fn test_redact_email_for_log() {
        assert_eq!(redact_email_for_log("alice@example.com"), "a***@example.com");
        assert_eq!(redact_email_for_log("  bob.smith@corp.io "), "b***@corp.io");
        assert_eq!(redact_email_for_log("not-an-email"), "<redacted>");
        assert_eq!(redact_email_for_log("user@"), "<redacted>");
    }

    #[test]
    fn test_vaultwarden_strict_multi_tenant_isolation() {
        let owned = json!({
            "id": "c1",
            "fields": [{ "name": "_owner_user_id", "value": "user-a" }]
        });
        let other = json!({
            "id": "c2",
            "fields": [{ "name": "_owner_user_id", "value": "user-b" }]
        });
        let unowned = json!({
            "id": "c3",
            "fields": [{ "name": "api_key", "value": "sk-legacy" }]
        });
        let empty_owner = json!({
            "id": "c4",
            "fields": [{ "name": "_owner_user_id", "value": "   " }]
        });

        assert!(is_vaultwarden_cipher_owned_by(&owned, "user-a"));
        assert!(!is_vaultwarden_cipher_owned_by(&owned, "user-b"));
        assert!(!is_vaultwarden_cipher_owned_by(&other, "user-a"));
        assert!(!is_vaultwarden_cipher_owned_by(&unowned, "user-a"));
        assert!(!is_vaultwarden_cipher_owned_by(&empty_owner, "user-a"));

        let f_a = vaultwarden_user_folder_name("user-a", "Production");
        let f_b = vaultwarden_user_folder_name("user-b", "Production");
        assert_ne!(f_a, f_b);
        assert_eq!(
            strip_vaultwarden_user_folder_prefix("user-a", &f_a).as_deref(),
            Some("Production")
        );
        assert!(strip_vaultwarden_user_folder_prefix("user-a", &f_b).is_none());
        assert!(is_other_user_vaultwarden_folder("user-a", &f_b));
        assert!(!is_other_user_vaultwarden_folder("user-a", &f_a));

        let raw_folders = vec![
            ("fa".to_string(), f_a),
            ("fb".to_string(), f_b),
            ("flegacy_owned".to_string(), "LegacyProject".to_string()),
            ("flegacy_unowned".to_string(), "SomeoneElsesLegacy".to_string()),
        ];
        let mut allowed_legacy = std::collections::HashSet::new();
        allowed_legacy.insert("flegacy_owned".to_string());
        allowed_legacy.insert("fb".to_string());

        let visible = filter_vaultwarden_folders_for_user(&raw_folders, &allowed_legacy, "user-a");
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0]["id"], "fa");
        assert_eq!(visible[0]["name"], "Production");
        assert_eq!(visible[1]["id"], "flegacy_owned");
        assert_eq!(visible[1]["name"], "LegacyProject");
    }

    fn build_phase3_test_state(
        db_pool: Option<r2d2::Pool<SqliteConnectionManager>>,
        guardrails_url: String,
    ) -> AppState {
        let mut seed = [0u8; 64];
        for (i, b) in seed.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(7).wrapping_add(3);
        }
        let decaps = DecapsulationKey::<MlKem768>::from_seed(seed.into());
        let encaps = decaps.encapsulation_key().clone();
        let http_client = reqwest::Client::new();
        let orchestrator: Arc<dyn AgentOrchestrator> = Arc::new(RoutaHermesOrchestrator::new(
            http_client.clone(),
            "http://127.0.0.1:1/api/v1/t3/execute".to_string(),
        ));
        AppState {
            db: db_pool,
            pg_pool: None,
            http_client,
            hermes_url: "http://127.0.0.1:1".to_string(),
            hermes_api_key: String::new(),
            tts_url: "http://127.0.0.1:1".to_string(),
            laya_url: "http://127.0.0.1:1".to_string(),
            ollama_url: "http://127.0.0.1:1".to_string(),
            ollama_api_key: None,
            ollama_cloud_model: Some("mock-model".to_string()),
            tier1_model: "mock-model".to_string(),
            subagent_model: "mock-model".to_string(),
            enable_ollama_cloud: false,
            jwt_secret: "phase3-unit-test-jwt-secret-0123456789".to_string(),
            research_api_url: "http://127.0.0.1:1".to_string(),
            self_improving_url: "http://127.0.0.1:1".to_string(),
            internal_service_token: "phase3-internal-token-secret".to_string(),
            development: true,
            s3_bucket_obj: None,
            s3_bucket_name: String::new(),
            aws_region: "us-east-2".to_string(),
            enable_verification_email: false,
            aws_ses_from_email: "no-reply@example.com".to_string(),
            hive_base_url: "http://127.0.0.1".to_string(),
            coordinator_url: "http://127.0.0.1:1".to_string(),
            guardrails_engine_url: guardrails_url,
            google_client_id: String::new(),
            google_client_secret: String::new(),
            google_redirect_uri: String::new(),
            mlkem_decaps_key: Arc::new(decaps),
            mlkem_encaps_key: Arc::new(encaps),
            mlkem_sessions: Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new())),
            beta_invitation_only: false,
            admin_emails: vec![],
            admin_usernames: vec![],
            orchestrator,
            beta_signup_limiter: Arc::new(TokioMutex::new(std::collections::HashMap::new())),
            pq_fifo_queue: pq_paid_bridge::PqFifoQueueState::new(),
            product_key_secret: "phase3-product-key-secret-0123456789".to_string(),
            static_product_keys: vec![],
            polar_config: polar_billing::PolarConfig {
                access_token: "polar_oat_test".to_string(),
                organization_id: "org_test".to_string(),
                organization_slug: "test-sandbox".to_string(),
                beta_product_id: "prod_beta_test".to_string(),
                api_base_url: "http://127.0.0.1:1/v1".to_string(),
                webhook_secret: "whsec_KioqKioqKioqKioqKioqKioqKioqKioqKioqKioqKio=".to_string(),
                success_url: "http://127.0.0.1/billing/success?checkout_id={CHECKOUT_ID}".to_string(),
            },
            pending_t3_plans: Arc::new(TokioMutex::new(std::collections::HashMap::new())),
        }
    }

    async fn spawn_phase3_router(state: AppState) -> String {
        let app = Router::new()
            .route("/api/mlkem/public-key", get(get_mlkem_public_key))
            .route("/api/mlkem/exchange", post(handle_mlkem_exchange))
            .route("/api/pq/trial/issue", post(pq_issue_trial_key_handler))
            .route("/api/pq/chat", post(pq_ephemeral_chat_handler))
            .route("/api/public/beta-signup", post(beta_signup_handler))
            .route("/api/billing/balance", get(mlkem_required_handler))
            .route("/api/billing/topup", post(mlkem_required_handler))
            .route("/api/billing/history", get(mlkem_required_handler))
            .route("/api/webhooks/polar", post(polar_webhook_handler))
            .route("/api/chat", post(api_chat_handler))
            .route("/api/admin/users", get(mlkem_required_handler))
            .route("/api/admin/users/:id", delete(mlkem_required_handler))
            .route("/api/admin/users/:id/role", post(mlkem_required_handler))
            .route("/api/admin/users/:id/reset-idle", post(mlkem_required_handler))
            .route("/api/admin/maintenance/check-inactivity", post(mlkem_required_handler))
            .with_state(state);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{}", addr)
    }

    async fn establish_test_mlkem_session(
        client: &reqwest::Client,
        base_url: &str,
    ) -> (String, [u8; 32]) {
        let pk_val: serde_json::Value = client
            .get(format!("{}/api/mlkem/public-key", base_url))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let pk_hex = pk_val["encapsulation_key_hex"].as_str().unwrap();
        let pk_bytes = hex::decode(pk_hex).unwrap();
        let ek = EncapsulationKey::<MlKem768>::new(pk_bytes.as_slice().try_into().unwrap()).unwrap();
        let mut coins = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut coins);
        let (ct, ss) = ek.encapsulate_deterministic(&coins.into());
        let ex_val: serde_json::Value = client
            .post(format!("{}/api/mlkem/exchange", base_url))
            .json(&json!({ "ciphertext_hex": hex::encode(ct.as_slice()) }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let sid = ex_val["session_id"].as_str().unwrap().to_string();
        let mut ss_arr = [0u8; 32];
        ss_arr.copy_from_slice(ss.as_slice());
        (sid, ss_arr)
    }

    fn encrypt_test_envelope(session_id: &str, ss: &[u8; 32], body: serde_json::Value) -> serde_json::Value {
        let cipher = Aes256Gcm::new(ss.into());
        let mut iv = [0u8; 12];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut iv);
        let plain = serde_json::to_vec(&body).unwrap();
        let ct = cipher.encrypt(Nonce::from_slice(&iv), plain.as_slice()).unwrap();
        json!({
            "session_id": session_id,
            "ciphertext_hex": hex::encode(ct),
            "iv_hex": hex::encode(iv),
        })
    }

    fn decrypt_test_envelope(ss: &[u8; 32], resp_val: &serde_json::Value) -> serde_json::Value {
        assert_eq!(resp_val["encrypted"], true, "expected encrypted envelope, got: {}", resp_val);
        let ct = hex::decode(resp_val["response_ciphertext_hex"].as_str().unwrap()).unwrap();
        let iv = hex::decode(resp_val["response_iv_hex"].as_str().unwrap()).unwrap();
        let cipher = Aes256Gcm::new(ss.into());
        let plain = cipher.decrypt(Nonce::from_slice(&iv), ct.as_slice()).unwrap();
        serde_json::from_slice(&plain).unwrap()
    }

    #[tokio::test]
    async fn test_phase3_plaintext_rest_billing_and_admin_rejected_with_426() {
        let state = build_phase3_test_state(None, "http://127.0.0.1:1".to_string());
        let base = spawn_phase3_router(state).await;
        let client = reqwest::Client::new();

        let checks = vec![
            client.get(format!("{}/api/billing/balance", base)),
            client.post(format!("{}/api/billing/topup", base)).json(&json!({"amount": 10})),
            client.get(format!("{}/api/billing/history", base)),
            client.get(format!("{}/api/admin/users", base)),
            client.delete(format!("{}/api/admin/users/user-1", base)),
            client.post(format!("{}/api/admin/users/user-1/role", base)).json(&json!({"role": "admin"})),
            client.post(format!("{}/api/admin/users/user-1/reset-idle", base)),
            client.post(format!("{}/api/admin/maintenance/check-inactivity", base)),
        ];

        for req in checks {
            let resp = req.send().await.unwrap();
            assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);
            let body: serde_json::Value = resp.json().await.unwrap();
            assert!(body["error"].as_str().unwrap().contains("ML-KEM-768"));
        }
    }

    #[tokio::test]
    async fn test_phase3_beta_signup_rejects_plaintext_and_accepts_mlkem_encrypted() {
        let state = build_phase3_test_state(None, "http://127.0.0.1:1".to_string());
        let base = spawn_phase3_router(state).await;
        let client = reqwest::Client::new();

        // 1. Plaintext request MUST be rejected
        let plain_resp = client
            .post(format!("{}/api/public/beta-signup", base))
            .json(&json!({ "kind": "open", "email": "a@example.com", "nickname": "Alice" }))
            .send()
            .await
            .unwrap();
        assert_eq!(plain_resp.status(), reqwest::StatusCode::BAD_REQUEST);

        // 2. ML-KEM-768 encrypted honeypot request succeeds with encrypted { ok: true }
        let (sid, ss) = establish_test_mlkem_session(&client, &base).await;
        let env_honeypot = encrypt_test_envelope(
            &sid,
            &ss,
            json!({ "kind": "open", "email": "bot@example.com", "nickname": "Bot", "website": "http://spam.invalid" }),
        );
        let ok_resp = client
            .post(format!("{}/api/public/beta-signup", base))
            .json(&env_honeypot)
            .send()
            .await
            .unwrap();
        assert_eq!(ok_resp.status(), reqwest::StatusCode::OK);
        let ok_dec = decrypt_test_envelope(&ss, &ok_resp.json::<serde_json::Value>().await.unwrap());
        assert_eq!(ok_dec["ok"], true);

        // 3. ML-KEM-768 encrypted invalid-email returns HTTP 400 with encrypted error payload
        let env_bad = encrypt_test_envelope(
            &sid,
            &ss,
            json!({ "kind": "open", "email": "not-valid-email", "nickname": "Alice" }),
        );
        let bad_resp = client
            .post(format!("{}/api/public/beta-signup", base))
            .json(&env_bad)
            .send()
            .await
            .unwrap();
        assert_eq!(bad_resp.status(), reqwest::StatusCode::BAD_REQUEST);
        let bad_dec = decrypt_test_envelope(&ss, &bad_resp.json::<serde_json::Value>().await.unwrap());
        assert!(bad_dec["error"].as_str().unwrap().contains("valid email"));
    }

    #[tokio::test]
    async fn test_phase3_api_chat_enforces_mlkem_or_internal_token() {
        let state = build_phase3_test_state(None, "http://127.0.0.1:1".to_string());
        let base = spawn_phase3_router(state).await;
        let client = reqwest::Client::new();

        // 1. Plaintext without X-Internal-Token rejected
        let r1 = client
            .post(format!("{}/api/chat", base))
            .json(&json!({ "message": "hello" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r1.status(), reqwest::StatusCode::BAD_REQUEST);
        let b1: serde_json::Value = r1.json().await.unwrap();
        assert!(b1["error"].as_str().unwrap().contains("ML-KEM-768"));

        // 2. Plaintext with wrong X-Internal-Token rejected
        let r2 = client
            .post(format!("{}/api/chat", base))
            .header("X-Internal-Token", "wrong-token")
            .json(&json!({ "message": "hello" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r2.status(), reqwest::StatusCode::BAD_REQUEST);

        // 3. Valid X-Internal-Token passes auth gate (empty prompt -> business 400 "Empty prompt provided")
        let r3 = client
            .post(format!("{}/api/chat", base))
            .header("X-Internal-Token", "phase3-internal-token-secret")
            .json(&json!({ "message": "" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r3.status(), reqwest::StatusCode::BAD_REQUEST);
        let b3: serde_json::Value = r3.json().await.unwrap();
        assert_eq!(b3["response"], "Empty prompt provided");

        // 4. ML-KEM-768 encrypted caller passes auth gate and receives encrypted JSON response
        let (sid, ss) = establish_test_mlkem_session(&client, &base).await;
        let env = encrypt_test_envelope(&sid, &ss, json!({ "message": "", "token": "guest_demo_user" }));
        let r4 = client
            .post(format!("{}/api/chat", base))
            .json(&env)
            .send()
            .await
            .unwrap();
        assert_eq!(r4.status(), reqwest::StatusCode::BAD_REQUEST);
        let dec4 = decrypt_test_envelope(&ss, &r4.json::<serde_json::Value>().await.unwrap());
        assert_eq!(dec4["response"], "Empty prompt provided");
    }

    #[tokio::test]
    async fn test_phase3_pq_chat_guardrails_refusal_and_auto_suspension() {
        // Spawn mock upstream LLM + mock Guardrails returning REFUSAL
        let mock_llm_app = Router::new().route(
            "/api/chat",
            post(|| async { Json(json!({ "message": { "role": "assistant", "content": "RAW_UNSAFE_OUTPUT" } })) }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(llm_listener, mock_llm_app).await;
        });

        let mock_gr_app = Router::new().route(
            "/api/guardrails/evaluate",
            post(|| async {
                Json(json!({
                    "status": "REFUSAL",
                    "filtered_content": "I cannot fulfill this request as it violates safety and security usage policies.",
                    "refusal_reason": "Policy violation",
                    "retry_prompt": null,
                    "metrics": {
                        "toxicity_score": 0.99,
                        "hallucination_score": 0.0,
                        "intent_alignment_score": 0.0,
                        "pii_detected": false,
                        "flags": ["Safety Violation"]
                    },
                    "execution_time_ms": 1.2
                }))
            }),
        );
        let gr_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gr_addr = gr_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(gr_listener, mock_gr_app).await;
        });

        let prev_cloud = std::env::var("CLOUD_OLLAMA_BASE_URL").ok();
        unsafe { std::env::set_var("CLOUD_OLLAMA_BASE_URL", format!("http://{}", llm_addr)); }

        let state = build_phase3_test_state(None, format!("http://{}", gr_addr));
        let product_key = pq_paid_bridge::mint_signed_product_key(&state.product_key_secret, "TRIAL", 14);
        let base = spawn_phase3_router(state).await;
        let client = reqwest::Client::new();

        let (sid, ss) = establish_test_mlkem_session(&client, &base).await;
        // Anonymous /api/pq/trial/issue must now be rejected (403) directing users to website sign-in
        let trial_env = encrypt_test_envelope(&sid, &ss, json!({}));
        let trial_resp = client
            .post(format!("{}/api/pq/trial/issue", base))
            .json(&trial_env)
            .send()
            .await
            .unwrap();
        assert_eq!(trial_resp.status(), reqwest::StatusCode::FORBIDDEN);
        let trial_dec = decrypt_test_envelope(&ss, &trial_resp.json::<serde_json::Value>().await.unwrap());
        assert_eq!(trial_dec["code"], "AUTH_REQUIRED_FOR_TRIAL");

        // First GUARDRAIL_ABUSE_MAX_REFUSALS calls are refused in-memory (never leaking raw LLM output)
        for _ in 0..pq_paid_bridge::GUARDRAIL_ABUSE_MAX_REFUSALS {
            let chat_env = encrypt_test_envelope(
                &sid,
                &ss,
                json!({ "messages": [{ "role": "user", "content": "unsafe request" }] }),
            );
            let resp = client
                .post(format!("{}/api/pq/chat", base))
                .header("X-Nefertiti-Product-Key", &product_key)
                .json(&chat_env)
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            let dec = decrypt_test_envelope(&ss, &resp.json::<serde_json::Value>().await.unwrap());
            assert_eq!(dec["guardrails_status"], "REFUSAL");
            assert!(!dec["response"].as_str().unwrap().contains("RAW_UNSAFE_OUTPUT"));
            assert!(dec["response"].as_str().unwrap().contains("cannot fulfill"));
        }

        // Next call must be automatically suspended with HTTP 429
        let chat_env = encrypt_test_envelope(
            &sid,
            &ss,
            json!({ "messages": [{ "role": "user", "content": "another request" }] }),
        );
        let susp_resp = client
            .post(format!("{}/api/pq/chat", base))
            .header("X-Nefertiti-Product-Key", &product_key)
            .json(&chat_env)
            .send()
            .await
            .unwrap();
        assert_eq!(susp_resp.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);
        let susp_dec = decrypt_test_envelope(&ss, &susp_resp.json::<serde_json::Value>().await.unwrap());
        assert!(susp_dec["error"].as_str().unwrap().contains("temporarily suspended"));
        assert!(susp_dec["retry_after_seconds"].as_i64().unwrap() > 0);

        match prev_cloud {
            Some(v) => unsafe { std::env::set_var("CLOUD_OLLAMA_BASE_URL", v) },
            None => unsafe { std::env::remove_var("CLOUD_OLLAMA_BASE_URL") },
        }
    }

    #[tokio::test]
    async fn test_phase3_delete_account_purges_beta_waitlist_and_calls_routa_purge() {
        let deleted_idents: Arc<TokioMutex<Vec<String>>> = Arc::new(TokioMutex::new(Vec::new()));
        let deleted_idents_srv = Arc::clone(&deleted_idents);

        let mock_routa_app = Router::new().route(
            "/api/v1/t3/users/:ident",
            delete(move |Path(ident): Path<String>, headers: HeaderMap| {
                let store = Arc::clone(&deleted_idents_srv);
                async move {
                    let tok = headers
                        .get("x-internal-token")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if tok != "phase3-internal-token-secret" {
                        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" })));
                    }
                    store.lock().await.push(ident);
                    (StatusCode::OK, Json(json!({ "success": true, "deleted_tasks": 1 })))
                }
            }),
        );
        let routa_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let routa_addr = routa_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(routa_listener, mock_routa_app).await;
        });

        let prev_routa = std::env::var("ROUTA_ENGINE_URL").ok();
        let prev_vw = std::env::var("VAULTWARDEN_URL").ok();
        unsafe {
            std::env::set_var("ROUTA_ENGINE_URL", format!("http://{}/api/v1/t3/execute", routa_addr));
            std::env::set_var("VAULTWARDEN_URL", "http://127.0.0.1:1");
        }

        let db_file = std::env::temp_dir().join(format!("nefertiti_phase3_del_{}.db", Uuid::new_v4()));
        let mgr = SqliteConnectionManager::file(&db_file);
        let pool = r2d2::Pool::new(mgr).unwrap();
        {
            let conn = pool.get().unwrap();
            conn.execute_batch(
                "CREATE TABLE users (id TEXT PRIMARY KEY, username TEXT, email TEXT);
                 CREATE TABLE email_verifications (token TEXT PRIMARY KEY, user_id TEXT);
                 CREATE TABLE billing_transactions (id TEXT PRIMARY KEY, user_id TEXT);
                 CREATE TABLE billing_balances (user_id TEXT PRIMARY KEY, balance REAL);
                 CREATE TABLE session_projects (session_id TEXT PRIMARY KEY, user_id TEXT);
                 CREATE TABLE user_secrets (id TEXT PRIMARY KEY, user_id TEXT);
                 CREATE TABLE conversations (id TEXT PRIMARY KEY, device_id TEXT, content TEXT);
                 CREATE TABLE hashes (hash_value TEXT PRIMARY KEY, user_id TEXT);
                 CREATE TABLE versions (id TEXT PRIMARY KEY, hash_value TEXT);
                 CREATE TABLE beta_waitlist (id TEXT PRIMARY KEY, email TEXT);
                 INSERT INTO users VALUES ('u-del-1', 'alice_del', 'alice@example.com');
                 INSERT INTO billing_balances VALUES ('u-del-1', 100.0);
                 INSERT INTO conversations VALUES ('m1', 'u-del-1', 'secret chat');
                 INSERT INTO beta_waitlist VALUES ('w1', 'ALICE@EXAMPLE.COM');
                 INSERT INTO beta_waitlist VALUES ('w2', 'bob@example.com');",
            )
            .unwrap();
        }

        let state = build_phase3_test_state(Some(pool.clone()), "http://127.0.0.1:1".to_string());
        let res = perform_delete_account(&state, "u-del-1").await.unwrap();
        assert_eq!(res["success"], true);

        // Verify primary DB + beta_waitlist purged (while bob@example.com remains untouched)
        {
            let conn = pool.get().unwrap();
            let u_cnt: i64 = conn.query_row("SELECT COUNT(*) FROM users WHERE id = 'u-del-1'", [], |r| r.get(0)).unwrap();
            let c_cnt: i64 = conn.query_row("SELECT COUNT(*) FROM conversations WHERE device_id = 'u-del-1'", [], |r| r.get(0)).unwrap();
            let w_alice: i64 = conn.query_row("SELECT COUNT(*) FROM beta_waitlist WHERE LOWER(email) = 'alice@example.com'", [], |r| r.get(0)).unwrap();
            let w_bob: i64 = conn.query_row("SELECT COUNT(*) FROM beta_waitlist WHERE LOWER(email) = 'bob@example.com'", [], |r| r.get(0)).unwrap();
            assert_eq!(u_cnt, 0);
            assert_eq!(c_cnt, 0);
            assert_eq!(w_alice, 0);
            assert_eq!(w_bob, 1);
        }

        // Verify mock Routa T3 received authenticated DELETE calls for id, username, and email
        let idents = deleted_idents.lock().await.clone();
        assert!(idents.contains(&"u-del-1".to_string()), "got: {:?}", idents);
        assert!(idents.contains(&"alice_del".to_string()), "got: {:?}", idents);
        assert!(idents.contains(&"alice@example.com".to_string()), "got: {:?}", idents);

        let _ = std::fs::remove_file(&db_file);
        match prev_routa {
            Some(v) => unsafe { std::env::set_var("ROUTA_ENGINE_URL", v) },
            None => unsafe { std::env::remove_var("ROUTA_ENGINE_URL") },
        }
        match prev_vw {
            Some(v) => unsafe { std::env::set_var("VAULTWARDEN_URL", v) },
            None => unsafe { std::env::remove_var("VAULTWARDEN_URL") },
        }
    }

    #[test]
    fn test_phase4_validate_registration_consent() {
        assert!(validate_registration_consent(false, true, true).is_err());
        assert!(validate_registration_consent(true, false, true).is_err());
        assert!(validate_registration_consent(true, true, false).is_err());
        assert!(validate_registration_consent(false, false, false).is_err());
        assert!(validate_registration_consent(true, true, true).is_ok());
    }

    #[tokio::test]
    async fn test_phase4_register_enforces_age_and_policy_consent_over_mlkem() {
        let db_file = std::env::temp_dir().join(format!("nefertiti_phase4_reg_{}.db", Uuid::new_v4()));
        let mgr = SqliteConnectionManager::file(&db_file);
        let pool = r2d2::Pool::new(mgr).unwrap();
        {
            let conn = pool.get().unwrap();
            conn.execute_batch(
                "CREATE TABLE users (
                    id TEXT PRIMARY KEY,
                    username TEXT UNIQUE,
                    email TEXT UNIQUE,
                    password_hash TEXT,
                    full_name TEXT,
                    avatar_url TEXT,
                    bio TEXT,
                    created_at INTEGER,
                    is_verified INTEGER,
                    role TEXT,
                    is_admin INTEGER,
                    last_active_at INTEGER,
                    inactivity_warning_level INTEGER
                );
                CREATE TABLE billing_balances (user_id TEXT PRIMARY KEY, balance REAL, currency TEXT, updated_at INTEGER);
                CREATE TABLE billing_transactions (id TEXT PRIMARY KEY, user_id TEXT, amount REAL, transaction_type TEXT, description TEXT, created_at INTEGER);",
            )
            .unwrap();
        }

        let state = build_phase3_test_state(Some(pool.clone()), "http://127.0.0.1:1".to_string());
        let app = Router::new()
            .route("/api/mlkem/public-key", get(get_mlkem_public_key))
            .route("/api/mlkem/exchange", post(handle_mlkem_exchange))
            .route("/api/auth/register", post(register_handler))
            .with_state(state);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let (sid, ss) = establish_test_mlkem_session(&client, &base).await;

        // 1. Missing consent fields rejected (400) with encrypted error body
        let env1 = encrypt_test_envelope(
            &sid,
            &ss,
            json!({
                "username": "alice_p4",
                "email": "alice_p4@example.com",
                "password": "StrongPassword123"
            }),
        );
        let r1 = client.post(format!("{}/api/auth/register", base)).json(&env1).send().await.unwrap();
        assert_eq!(r1.status(), reqwest::StatusCode::BAD_REQUEST);
        let dec1 = decrypt_test_envelope(&ss, &r1.json::<serde_json::Value>().await.unwrap());
        assert!(dec1["error"].as_str().unwrap().contains("18"));

        // 2. Age confirmed but Privacy/Terms not accepted rejected (400)
        let env2 = encrypt_test_envelope(
            &sid,
            &ss,
            json!({
                "username": "alice_p4",
                "email": "alice_p4@example.com",
                "password": "StrongPassword123",
                "age_confirmed": true,
                "accepted_privacy_policy": false,
                "accepted_terms": true
            }),
        );
        let r2 = client.post(format!("{}/api/auth/register", base)).json(&env2).send().await.unwrap();
        assert_eq!(r2.status(), reqwest::StatusCode::BAD_REQUEST);
        let dec2 = decrypt_test_envelope(&ss, &r2.json::<serde_json::Value>().await.unwrap());
        assert!(dec2["error"].as_str().unwrap().contains("Privacy Policy"));

        // 3. Full consent accepted -> user created (200)
        let env3 = encrypt_test_envelope(
            &sid,
            &ss,
            json!({
                "username": "alice_p4",
                "email": "alice_p4@example.com",
                "password": "StrongPassword123",
                "age_confirmed": true,
                "accepted_privacy_policy": true,
                "accepted_terms": true
            }),
        );
        let r3 = client.post(format!("{}/api/auth/register", base)).json(&env3).send().await.unwrap();
        assert_eq!(r3.status(), reqwest::StatusCode::CREATED);
        let dec3 = decrypt_test_envelope(&ss, &r3.json::<serde_json::Value>().await.unwrap());
        assert_eq!(dec3["username"], "alice_p4");

        let _ = std::fs::remove_file(&db_file);
    }

    #[tokio::test]
    async fn test_perform_get_conversation_returns_tier_from_metadata() {
        let db_file = std::env::temp_dir().join(format!("nefertiti_conv_tier_{}.db", Uuid::new_v4()));
        let mgr = SqliteConnectionManager::file(&db_file);
        let pool = r2d2::Pool::new(mgr).unwrap();
        {
            let conn = pool.get().unwrap();
            conn.execute_batch(
                "CREATE TABLE conversations (
                    id TEXT PRIMARY KEY,
                    session_id TEXT,
                    role TEXT,
                    content TEXT,
                    created_at INTEGER,
                    metadata TEXT
                );
                INSERT INTO conversations VALUES ('m1', 'sess-1', 'user', 'hi', 100, '{\"tier\":\"T2.5\"}');
                INSERT INTO conversations VALUES ('m2', 'sess-1', 'assistant', 'deep answer', 101, '{\"tier\":\"T2.5\"}');
                INSERT INTO conversations VALUES ('m3', 'sess-1', 'assistant', 'legacy answer', 102, NULL);",
            )
            .unwrap();
        }

        let state = build_phase3_test_state(Some(pool), "http://127.0.0.1:1".to_string());
        let res = perform_get_conversation(&state, "u1", "tok", "sess-1").await.unwrap();
        let msgs = res["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[0]["tier"], "T2.5");
        assert_eq!(msgs[1]["tier"], "T2.5");
        assert!(msgs[2]["tier"].is_null());

        let _ = std::fs::remove_file(&db_file);
    }

    #[tokio::test]
    async fn test_polar_webhook_endpoint_verifies_signature_and_updates_entitlements() {
        let db_file = std::env::temp_dir().join(format!("nefertiti_polar_wh_{}.db", Uuid::new_v4()));
        let mgr = SqliteConnectionManager::file(&db_file);
        let pool = r2d2::Pool::new(mgr).unwrap();
        init_db(&pool).unwrap();
        {
            let conn = pool.get().unwrap();
            conn.execute(
                "INSERT INTO users (id, username, email, password_hash, created_at) VALUES ('u_polar_1', 'polar_user', 'polar@nefertitiai.com', 'hash', 100)",
                [],
            )
            .unwrap();
        }

        let state = build_phase3_test_state(Some(pool.clone()), "http://127.0.0.1:1".to_string());
        let secret = state.polar_config.webhook_secret.clone();
        let base = spawn_phase3_router(state).await;
        let client = reqwest::Client::new();
        let now = chrono::Utc::now().timestamp();

        // 1. Invalid signature -> 401 Unauthorized
        let bad_body = br#"{"type":"subscription.created","data":{"id":"sub_bad","status":"trialing"}}"#;
        let r_bad = client
            .post(format!("{}/api/webhooks/polar", base))
            .header("webhook-id", "wh_bad_1")
            .header("webhook-timestamp", now.to_string())
            .header("webhook-signature", "v1,AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")
            .body(bad_body.to_vec())
            .send()
            .await
            .unwrap();
        assert_eq!(r_bad.status(), reqwest::StatusCode::UNAUTHORIZED);

        // 2. Valid Stage 2 subscription.created (trialing) -> 200 OK, trial_card, commercial=false
        let stage2_body = serde_json::to_vec(&json!({
            "type": "subscription.created",
            "data": {
                "id": "sub_live_1",
                "status": "trialing",
                "customer_id": "cust_live_1",
                "trial_end": "2026-12-30T00:00:00Z",
                "customer": {
                    "id": "cust_live_1",
                    "external_id": "u_polar_1",
                    "email": "polar@nefertitiai.com"
                }
            }
        }))
        .unwrap();
        let sig2 = polar_billing::compute_standard_webhook_signature("wh_stage2", now, &stage2_body, &secret).unwrap();
        let r2 = client
            .post(format!("{}/api/webhooks/polar", base))
            .header("webhook-id", "wh_stage2")
            .header("webhook-timestamp", now.to_string())
            .header("webhook-signature", sig2.clone())
            .body(stage2_body.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(r2.status(), reqwest::StatusCode::OK);
        let j2: serde_json::Value = r2.json().await.unwrap();
        assert_eq!(j2["state"], "trial_card");
        assert_eq!(j2["commercial_use_allowed"], false);
        assert_eq!(j2["duplicate"], false);

        // 3. Replay of same webhook-id -> 200 OK with duplicate=true
        let r2_dup = client
            .post(format!("{}/api/webhooks/polar", base))
            .header("webhook-id", "wh_stage2")
            .header("webhook-timestamp", now.to_string())
            .header("webhook-signature", sig2)
            .body(stage2_body)
            .send()
            .await
            .unwrap();
        assert_eq!(r2_dup.status(), reqwest::StatusCode::OK);
        let j2_dup: serde_json::Value = r2_dup.json().await.unwrap();
        assert_eq!(j2_dup["duplicate"], true);

        // 4. Valid Stage 3 order.paid ($19.00) -> 200 OK, active_paid, commercial=true
        let stage3_body = serde_json::to_vec(&json!({
            "type": "order.paid",
            "data": {
                "id": "ord_live_19",
                "subscription_id": "sub_live_1",
                "total_amount": 1900,
                "customer": { "external_id": "u_polar_1" }
            }
        }))
        .unwrap();
        let sig3 = polar_billing::compute_standard_webhook_signature("wh_stage3", now, &stage3_body, &secret).unwrap();
        let r3 = client
            .post(format!("{}/api/webhooks/polar", base))
            .header("webhook-id", "wh_stage3")
            .header("webhook-timestamp", now.to_string())
            .header("webhook-signature", sig3)
            .body(stage3_body)
            .send()
            .await
            .unwrap();
        assert_eq!(r3.status(), reqwest::StatusCode::OK);
        let j3: serde_json::Value = r3.json().await.unwrap();
        assert_eq!(j3["state"], "active_paid");
        assert_eq!(j3["commercial_use_allowed"], true);

        let ent = polar_billing::get_entitlement_by_user(None, Some(&pool), "u_polar_1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ent.entitlement_state, "active_paid");
        assert!(ent.commercial_use_allowed);
        assert!(ent.product_key_hash.is_some());

        let _ = std::fs::remove_file(&db_file);
    }

    #[tokio::test]
    async fn test_card_trial_only_vault_key_rotation_and_revocation() {
        let db_file = std::env::temp_dir().join(format!("nefertiti_card_trial_{}.db", Uuid::new_v4()));
        let mgr = SqliteConnectionManager::file(&db_file);
        let pool = r2d2::Pool::new(mgr).unwrap();
        init_db(&pool).unwrap();
        {
            let conn = pool.get().unwrap();
            conn.execute(
                "INSERT INTO users (id, username, email, password_hash, created_at) VALUES ('u_ct1', 'alice', 'alice@nefertitiai.com', 'hash', 100)",
                [],
            ).unwrap();
        }

        let state = build_phase3_test_state(Some(pool.clone()), "http://127.0.0.1:1".to_string());

        // 1. No-card Stage 1 trial must be rejected (card trial via Polar only)
        assert!(perform_activate_nocard_trial(&state, "u_ct1").await.is_err());
        let init_status = perform_get_entitlement_status(&state, "u_ct1").await.unwrap();
        assert_eq!(init_status["stage1_eligible"], false);
        assert_eq!(init_status["entitlement_state"], "none");

        // 2. Polar card-on-file trial webhook mints personal NFRT-KEY-... and saves to vault
        let ev_trial = json!({
            "type": "subscription.created",
            "data": {
                "id": "sub_ct_1",
                "status": "trialing",
                "customer_id": "cust_ct_1",
                "trial_end": (chrono::Utc::now() + chrono::Duration::days(14)).to_rfc3339(),
                "customer": { "id": "cust_ct_1", "external_id": "u_ct1", "email": "alice@nefertitiai.com" }
            }
        });
        let applied = polar_billing::apply_polar_webhook_event(None, Some(&pool), "wh_ct_1", &ev_trial)
            .await
            .unwrap();
        let key1 = applied.newly_minted_product_key.expect("card trial must mint product key");
        assert!(key1.starts_with("NFRT-KEY-"));
        save_product_key_to_user_vault(&state, "u_ct1", &key1).await.unwrap();

        let vault_key = read_product_key_from_user_vault(&state, "u_ct1").await.unwrap();
        assert_eq!(vault_key.as_deref(), Some(key1.as_str()));

        // 3. Key authenticates via verify_pq_paid_auth with TRIAL_CARD tier
        let mut h = HeaderMap::new();
        h.insert("x-nefertiti-product-key", axum::http::HeaderValue::from_str(&key1).unwrap());
        let verified = verify_pq_paid_auth(&h, &state).await.expect("Card trial key must authenticate");
        assert_eq!(verified.tier, "TRIAL_CARD");

        // 4. Key rotation invalidates old key immediately and activates new key
        let rot = perform_rotate_product_key(&state, "u_ct1").await.unwrap();
        let key2 = rot["product_key"].as_str().unwrap().to_string();
        assert_ne!(key1, key2);
        assert!(verify_pq_paid_auth(&h, &state).await.is_err(), "old key must fail after rotation");
        let mut h2 = HeaderMap::new();
        h2.insert("x-nefertiti-product-key", axum::http::HeaderValue::from_str(&key2).unwrap());
        assert!(verify_pq_paid_auth(&h2, &state).await.is_ok(), "rotated key must authenticate");

        // 5. Subscription revocation disables hosted access immediately
        let ev_rev = json!({
            "type": "subscription.revoked",
            "data": { "id": "sub_ct_1", "status": "revoked", "customer": { "external_id": "u_ct1" } }
        });
        polar_billing::apply_polar_webhook_event(None, Some(&pool), "wh_ct_2", &ev_rev)
            .await
            .unwrap();
        assert!(verify_pq_paid_auth(&h2, &state).await.is_err(), "revoked subscription key must fail");

        let _ = std::fs::remove_file(&db_file);
    }
}



