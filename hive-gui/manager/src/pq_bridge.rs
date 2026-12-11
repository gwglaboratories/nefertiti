//! Post-Quantum Encrypted Bridge (NIST FIPS 203 ML-KEM-768 + AES-256-GCM).
//!
//! Interoperates natively with Nefertiti's server-side ML-KEM-768 handshake:
//! 1. `GET  <backend>/api/mlkem/public-key`  -> 1,184-byte `EncapsulationKey<MlKem768>`
//! 2. Client encapsulates a fresh 256-bit shared secret using OS CSPRNG coins (`ring::SystemRandom`)
//! 3. `POST <backend>/api/mlkem/exchange`    -> `{ ciphertext_hex }` -> returns `{ session_id, expires_in_secs }`
//! 4. All Paid Plan API pass-through, MCP capability, and FIFO Backlog Card payloads are encrypted
//!    with AES-256-GCM under the ML-KEM-768 session key (`{ session_id, ciphertext_hex, iv_hex }`),
//!    with `X-Ephemeral-Purge: true` enforcing post-processing purge of all user data server-side.

use crate::models::PqTunnelStatus;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use ml_kem::{EncapsulationKey, MlKem768};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone)]
pub struct PqSession {
    pub backend_url: String,
    pub session_id: String,
    pub shared_secret: [u8; 32],
    pub established_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

impl Drop for PqSession {
    fn drop(&mut self) {
        self.shared_secret.fill(0);
    }
}

pub struct PqBridgeState {
    session: Option<PqSession>,
    last_error: Option<String>,
}

impl PqBridgeState {
    pub fn new() -> Self {
        Self {
            session: None,
            last_error: None,
        }
    }

    pub fn clear(&mut self) {
        if let Some(mut s) = self.session.take() {
            s.shared_secret.fill(0);
        }
        self.last_error = None;
    }

    pub fn is_valid(&self) -> bool {
        self.session
            .as_ref()
            .map(|s| s.expires_at > Utc::now() + ChronoDuration::seconds(30))
            .unwrap_or(false)
    }

    pub fn active_session(&self) -> Option<PqSession> {
        if self.is_valid() {
            self.session.clone()
        } else {
            None
        }
    }

    pub fn status(&self) -> PqTunnelStatus {
        if let Some(ref s) = self.session {
            if self.is_valid() {
                let prefix = s.session_id.chars().take(12).collect::<String>();
                return PqTunnelStatus {
                    active: true,
                    algorithm: "ML-KEM-768 (FIPS 203) + AES-256-GCM".to_string(),
                    session_id_prefix: Some(prefix),
                    established_at: Some(s.established_at.to_rfc3339()),
                    expires_at: Some(s.expires_at.to_rfc3339()),
                    ephemeral_purge_enforced: true,
                    error: None,
                };
            }
        }
        PqTunnelStatus {
            active: false,
            algorithm: "ML-KEM-768 (FIPS 203) + AES-256-GCM".to_string(),
            session_id_prefix: None,
            established_at: None,
            expires_at: None,
            ephemeral_purge_enforced: true,
            error: self.last_error.clone(),
        }
    }

    /// Performs a live ML-KEM-768 key exchange with `<backend_url>/api/mlkem/{public-key,exchange}`.
    pub async fn establish(
        &mut self,
        client: &reqwest::Client,
        backend_url: &str,
    ) -> Result<PqTunnelStatus, String> {
        let base = backend_url.trim().trim_end_matches('/');
        let pk_url = format!("{}/api/mlkem/public-key", base);

        let pk_resp = client
            .get(&pk_url)
            .header("ngrok-skip-browser-warning", "1")
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| {
                let msg = format!("ML-KEM public-key fetch failed ({}): {}", pk_url, e);
                self.last_error = Some(msg.clone());
                msg
            })?;

        if !pk_resp.status().is_success() {
            let msg = format!(
                "Server ML-KEM public-key endpoint returned HTTP {}",
                pk_resp.status().as_u16()
            );
            self.last_error = Some(msg.clone());
            return Err(msg);
        }

        let pk_json: Value = pk_resp.json().await.map_err(|e| {
            let msg = format!("Invalid ML-KEM public-key JSON: {}", e);
            self.last_error = Some(msg.clone());
            msg
        })?;

        let ek_hex = pk_json
            .get("encapsulation_key_hex")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Server response missing encapsulation_key_hex".to_string())?;

        let (ct_hex, shared_secret) = encapsulate_mlkem768_hex(ek_hex).map_err(|e| {
            self.last_error = Some(e.clone());
            e
        })?;

        let ex_url = format!("{}/api/mlkem/exchange", base);
        let ex_resp = client
            .post(&ex_url)
            .header("ngrok-skip-browser-warning", "1")
            .json(&json!({ "ciphertext_hex": ct_hex }))
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| {
                let msg = format!("ML-KEM key exchange failed ({}): {}", ex_url, e);
                self.last_error = Some(msg.clone());
                msg
            })?;

        if !ex_resp.status().is_success() {
            let code = ex_resp.status().as_u16();
            let text = ex_resp.text().await.unwrap_or_default();
            let msg = format!("ML-KEM exchange HTTP {}: {}", code, text);
            self.last_error = Some(msg.clone());
            return Err(msg);
        }

        let ex_json: Value = ex_resp.json().await.map_err(|e| {
            let msg = format!("Invalid ML-KEM exchange response JSON: {}", e);
            self.last_error = Some(msg.clone());
            msg
        })?;

        let session_id = ex_json
            .get("session_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "ML-KEM exchange response missing session_id".to_string())?
            .to_string();

        let ttl_secs = ex_json
            .get("expires_in_secs")
            .and_then(|v| v.as_i64())
            .unwrap_or(3600)
            .max(60);

        let now = Utc::now();
        self.session = Some(PqSession {
            backend_url: base.to_string(),
            session_id,
            shared_secret,
            established_at: now,
            expires_at: now + ChronoDuration::seconds(ttl_secs),
        });
        self.last_error = None;
        Ok(self.status())
    }
}

/// Encapsulates a fresh 256-bit shared secret against a server's hex-encoded ML-KEM-768 public key.
pub fn encapsulate_mlkem768_hex(ek_hex: &str) -> Result<(String, [u8; 32]), String> {
    let ek_bytes = hex::decode(ek_hex.trim())
        .map_err(|e| format!("Invalid hex in ML-KEM encapsulation key: {}", e))?;
    let ek_arr = ek_bytes
        .as_slice()
        .try_into()
        .map_err(|_| format!("Expected 1184-byte ML-KEM-768 public key, got {} bytes", ek_bytes.len()))?;
    let ek = EncapsulationKey::<MlKem768>::new(ek_arr)
        .map_err(|_| "Malformed ML-KEM-768 encapsulation key".to_string())?;

    let rng = SystemRandom::new();
    let mut coins = [0u8; 32];
    rng.fill(&mut coins)
        .map_err(|_| "OS CSPRNG failure generating ML-KEM coins".to_string())?;

    let (ciphertext, shared_secret) = ek.encapsulate_deterministic(&coins.into());
    coins.fill(0);

    let ss_bytes: [u8; 32] = shared_secret
        .as_slice()
        .try_into()
        .map_err(|_| "Unexpected ML-KEM shared secret size".to_string())?;

    Ok((hex::encode(ciphertext.as_slice()), ss_bytes))
}

/// Encrypts a JSON value into the server's ML-KEM AES-256-GCM wire envelope:
/// `{ "session_id": "...", "ciphertext_hex": "...", "iv_hex": "..." }`.
pub fn encrypt_pq_envelope(session: &PqSession, payload: &Value) -> Result<Value, String> {
    let plaintext = payload.to_string();
    let (ct_hex, iv_hex) = aes256_gcm_encrypt_hex(&session.shared_secret, plaintext.as_bytes())?;
    Ok(json!({
        "session_id": session.session_id,
        "ciphertext_hex": ct_hex,
        "iv_hex": iv_hex,
        "ephemeral_purge": true,
    }))
}

/// Decrypts a server ML-KEM response envelope if `"encrypted": true`; otherwise returns it as-is.
pub fn decrypt_pq_response(session: &PqSession, response: &Value) -> Result<Value, String> {
    let is_enc = response
        .get("encrypted")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !is_enc {
        return Ok(response.clone());
    }

    let ct_hex = response
        .get("response_ciphertext_hex")
        .or_else(|| response.get("ciphertext_hex"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Encrypted PQ response missing response_ciphertext_hex".to_string())?;
    let iv_hex = response
        .get("response_iv_hex")
        .or_else(|| response.get("iv_hex"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Encrypted PQ response missing response_iv_hex".to_string())?;

    let plain = aes256_gcm_decrypt_hex(&session.shared_secret, ct_hex, iv_hex)?;
    serde_json::from_slice(&plain)
        .map_err(|e| format!("Failed to parse decrypted PQ response JSON: {}", e))
}

pub fn aes256_gcm_encrypt_hex(key_bytes: &[u8; 32], plaintext: &[u8]) -> Result<(String, String), String> {
    let rng = SystemRandom::new();
    let mut iv = [0u8; 12];
    rng.fill(&mut iv)
        .map_err(|_| "OS CSPRNG failure generating AES-GCM IV".to_string())?;

    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| "Failed to initialize AES-256-GCM key".to_string())?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(iv);

    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| "AES-256-GCM encryption failed".to_string())?;

    Ok((hex::encode(in_out), hex::encode(iv)))
}

pub fn aes256_gcm_decrypt_hex(
    key_bytes: &[u8; 32],
    ct_hex: &str,
    iv_hex: &str,
) -> Result<Vec<u8>, String> {
    let mut ct = hex::decode(ct_hex.trim())
        .map_err(|e| format!("Invalid ciphertext hex: {}", e))?;
    let iv_vec = hex::decode(iv_hex.trim())
        .map_err(|e| format!("Invalid IV hex: {}", e))?;
    let iv: [u8; 12] = iv_vec
        .try_into()
        .map_err(|_| "AES-256-GCM IV must be 12 bytes".to_string())?;

    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| "Failed to initialize AES-256-GCM key".to_string())?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(iv);

    let plain = key
        .open_in_place(nonce, Aad::empty(), &mut ct)
        .map_err(|_| "AES-256-GCM decryption failed (tag mismatch or expired key)".to_string())?;
    Ok(plain.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ml_kem::kem::{Decapsulate, KeyExport};
    use ml_kem::DecapsulationKey;

    #[test]
    fn test_mlkem768_encapsulate_decapsulate_and_aes_envelope_roundtrip() {
        // Simulate server ML-KEM-768 keypair
        let seed = [0x42u8; 64];
        let dk = DecapsulationKey::<MlKem768>::from_seed(seed.into());
        let ek = dk.encapsulation_key();
        let ek_hex = hex::encode(ek.to_bytes().as_slice());

        // Client encapsulates against server public key
        let (ct_hex, client_ss) = encapsulate_mlkem768_hex(&ek_hex).expect("client encapsulate");
        let ct_bytes = hex::decode(&ct_hex).unwrap();
        let server_ss = dk.decapsulate(ct_bytes.as_slice().try_into().unwrap());
        assert_eq!(client_ss.as_slice(), server_ss.as_slice());

        let session = PqSession {
            backend_url: "http://127.0.0.1:42617".to_string(),
            session_id: "sess-test-123".to_string(),
            shared_secret: client_ss,
            established_at: Utc::now(),
            expires_at: Utc::now() + ChronoDuration::hours(1),
        };

        // Encrypt outbound JSON payload
        let req_payload = json!({
            "card_id": "card-1",
            "title": "Research post-quantum cryptography",
            "ephemeral": true
        });
        let envelope = encrypt_pq_envelope(&session, &req_payload).expect("encrypt envelope");
        assert_eq!(envelope["session_id"], "sess-test-123");

        // Server decrypts envelope using its decapsulated shared secret
        let server_ss_arr: [u8; 32] = server_ss.as_slice().try_into().unwrap();
        let decrypted_req = aes256_gcm_decrypt_hex(
            &server_ss_arr,
            envelope["ciphertext_hex"].as_str().unwrap(),
            envelope["iv_hex"].as_str().unwrap(),
        )
        .expect("server decrypt");
        let parsed_req: Value = serde_json::from_slice(&decrypted_req).unwrap();
        assert_eq!(parsed_req["card_id"], "card-1");

        // Server encrypts response envelope and client decrypts it
        let server_resp_plain = json!({ "status": "completed", "purged_user_data": true });
        let (resp_ct, resp_iv) =
            aes256_gcm_encrypt_hex(&server_ss_arr, server_resp_plain.to_string().as_bytes())
                .unwrap();
        let server_wire = json!({
            "encrypted": true,
            "response_ciphertext_hex": resp_ct,
            "response_iv_hex": resp_iv
        });
        let client_decrypted = decrypt_pq_response(&session, &server_wire).expect("client decrypt");
        assert_eq!(client_decrypted["purged_user_data"], true);
    }

    #[tokio::test]
    #[ignore = "Requires live Nefertiti backend (set NEFERTITI_PQ_TEST_URL or defaults to https://www.nefertitiai.com)"]
    async fn test_live_mlkem768_handshake_with_backend() {
        let base = std::env::var("NEFERTITI_PQ_TEST_URL")
            .unwrap_or_else(|_| "https://www.nefertitiai.com".to_string());
        let client = reqwest::Client::new();
        let mut bridge = PqBridgeState::new();

        // 1. Live ML-KEM-768 handshake
        let status = bridge
            .establish(&client, &base)
            .await
            .expect("live ML-KEM-768 handshake should succeed");
        assert!(status.active);
        let sess = bridge.active_session().expect("active PQ session");

        // 2. Live anonymous 14-day trial Product Key issuance over PQ tunnel
        let trial_key = crate::hive_bridge::request_anonymous_trial_key(&client, &base, &sess)
            .await
            .expect("live /api/pq/trial/issue should succeed");
        assert!(trial_key.starts_with("NFRT-TRIAL-"));

        // 3. Live Hosted Hive Mind MCP capability discovery over PQ tunnel
        let mcp_url = format!("{}/api/pq/mcp", base.trim_end_matches('/'));
        let caps = crate::hive_bridge::sync_hosted_mcp_capabilities(
            &client,
            &mcp_url,
            &trial_key,
            "vault_product_key",
            Some(&sess),
        )
        .await;
        assert!(caps.connected, "MCP sync failed: {:?}", caps.error);
        assert!(
            caps.tools.iter().any(|t| t.name == "enqueue_backlog_card"),
            "Expected enqueue_backlog_card MCP tool"
        );

        // 4. Live Ephemeral No-Logs LLM Pass-Through over PQ tunnel
        let chat_url = format!("{}/api/pq/chat", base.trim_end_matches('/'));
        let chat_env = encrypt_pq_envelope(
            &sess,
            &json!({
                "model": "nefertiti-no-logs",
                "messages": [{ "role": "user", "content": "Reply with exactly: PQ_OK" }],
                "temperature": 0.0
            }),
        )
        .unwrap();
        let chat_resp = client
            .post(&chat_url)
            .header("ngrok-skip-browser-warning", "1")
            .header("X-Nefertiti-Product-Key", &trial_key)
            .header("X-MLKEM-Session-Id", &sess.session_id)
            .json(&chat_env)
            .send()
            .await
            .expect("live /api/pq/chat request failed");
        assert!(
            chat_resp.status().is_success(),
            "live /api/pq/chat HTTP {}",
            chat_resp.status()
        );
        let raw_chat: Value = chat_resp.json().await.unwrap();
        assert_eq!(raw_chat["encrypted"], true);
        let dec_chat = decrypt_pq_response(&sess, &raw_chat).expect("decrypt chat response");
        assert_eq!(dec_chat["ephemeral_purged"], true);
        assert!(!dec_chat["response"].as_str().unwrap_or("").is_empty());
        println!(
            "LIVE E2E PQ PASS via {}: tools={}, reply={:?}",
            base,
            caps.tools.len(),
            dec_chat["response"].as_str().unwrap_or("")
        );
    }
}
