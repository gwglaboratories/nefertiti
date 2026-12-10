//! Offline-First Local Encrypted Credential Vault (Native Rust).
//!
//! Stores user passwords, API keys, and the pre-built **Nefertiti Paid Subscription Product Key**
//! container strictly on the local PC using:
//! - PBKDF2-HMAC-SHA256 (200,000 iterations) key derivation from the user's Master Password
//! - AES-256-GCM authenticated encryption with a fresh 96-bit CSPRNG nonce per save
//! - Restrictive `0600` file permissions on Unix
//!
//! Plaintext secrets exist only in RAM while the vault is explicitly unlocked and are cleared
//! immediately on `lock()`. Zero credentials are ever synced to cloud storage.

use crate::models::{SubscriptionKeyStatus, VaultEntryInput, VaultEntrySummary, VaultStatus};
use chrono::Utc;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const VAULT_MAGIC: &[u8; 8] = b"NFRTVLT1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const PBKDF2_ITERS: u32 = 200_000;

pub const RESERVED_SUBSCRIPTION_CONTAINER_ID: &str = "nefertiti-paid-subscription-key";
pub const RESERVED_SUBSCRIPTION_CONTAINER_LABEL: &str = "Nefertiti Paid Subscription Key";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VaultEntry {
    id: String,
    label: String,
    service: String,
    username: String,
    secret: String,
    notes: String,
    #[serde(default)]
    is_reserved: bool,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct VaultPayload {
    entries: Vec<VaultEntry>,
}

pub struct LocalVault {
    vault_path: PathBuf,
    master_key: Option<[u8; 32]>,
    salt: Option<[u8; SALT_LEN]>,
    entries: Vec<VaultEntry>,
}

impl LocalVault {
    pub fn new(vault_path: PathBuf) -> Self {
        Self {
            vault_path,
            master_key: None,
            salt: None,
            entries: Vec::new(),
        }
    }

    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("nefertiti-hive-gui").join("vault.enc")
    }

    pub fn is_initialized(&self) -> bool {
        self.vault_path.exists()
    }

    pub fn is_unlocked(&self) -> bool {
        self.master_key.is_some()
    }

    pub fn status(&self) -> VaultStatus {
        VaultStatus {
            initialized: self.is_initialized(),
            unlocked: self.is_unlocked(),
            entry_count: if self.is_unlocked() {
                self.entries.len()
            } else {
                0
            },
            vault_path: self.vault_path.display().to_string(),
        }
    }

    /// Ensures the pre-built Subscription Product Key container always exists once unlocked.
    fn ensure_prebuilt_subscription_container(&mut self) -> bool {
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|e| e.id == RESERVED_SUBSCRIPTION_CONTAINER_ID)
        {
            existing.is_reserved = true;
            return false;
        }
        let now = Utc::now().to_rfc3339();
        self.entries.insert(
            0,
            VaultEntry {
                id: RESERVED_SUBSCRIPTION_CONTAINER_ID.to_string(),
                label: RESERVED_SUBSCRIPTION_CONTAINER_LABEL.to_string(),
                service: "nefertitiai.com (Paid Plan / 14-Day Trial)".to_string(),
                username: "anonymous-product-key".to_string(),
                secret: String::new(),
                notes: "Pre-built container for your Nefertiti Paid Subscription or 14-Day Trial product key. Used automatically by the Post-Quantum Encrypted Bridge (zero account/email required)."
                    .to_string(),
                is_reserved: true,
                created_at: now.clone(),
                updated_at: now,
            },
        );
        true
    }

    /// Initializes a brand-new local encrypted vault OR unlocks an existing one with `master_password`.
    pub fn unlock_or_init(&mut self, master_password: &str) -> Result<VaultStatus, String> {
        let pw = master_password.trim();
        if pw.len() < 6 {
            return Err("Master password must be at least 6 characters.".to_string());
        }

        if self.vault_path.exists() {
            let raw = std::fs::read(&self.vault_path)
                .map_err(|e| format!("Failed to read vault file: {}", e))?;
            if raw.len() < VAULT_MAGIC.len() + SALT_LEN + NONCE_LEN + 16 {
                return Err("Local vault file is corrupted or truncated.".to_string());
            }
            if &raw[..VAULT_MAGIC.len()] != VAULT_MAGIC {
                return Err("Invalid vault file header.".to_string());
            }
            let salt_start = VAULT_MAGIC.len();
            let nonce_start = salt_start + SALT_LEN;
            let ct_start = nonce_start + NONCE_LEN;

            let mut salt = [0u8; SALT_LEN];
            salt.copy_from_slice(&raw[salt_start..nonce_start]);
            let mut nonce_bytes = [0u8; NONCE_LEN];
            nonce_bytes.copy_from_slice(&raw[nonce_start..ct_start]);

            let key_bytes = derive_key(pw, &salt);
            let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes)
                .map_err(|_| "Failed to initialize AES-256-GCM key".to_string())?;
            let key = LessSafeKey::new(unbound);
            let nonce = Nonce::assume_unique_for_key(nonce_bytes);

            let mut in_out = raw[ct_start..].to_vec();
            let plaintext = key
                .open_in_place(nonce, Aad::from(VAULT_MAGIC.as_slice()), &mut in_out)
                .map_err(|_| "Incorrect master password (decryption failed).".to_string())?;

            let payload: VaultPayload = serde_json::from_slice(plaintext)
                .map_err(|e| format!("Failed to parse decrypted vault data: {}", e))?;

            self.master_key = Some(key_bytes);
            self.salt = Some(salt);
            self.entries = payload.entries;
            if self.ensure_prebuilt_subscription_container() {
                self.persist()?;
            }
            return Ok(self.status());
        }

        // Create new encrypted vault on disk with the pre-built Subscription Key container
        let rng = SystemRandom::new();
        let mut salt = [0u8; SALT_LEN];
        rng.fill(&mut salt)
            .map_err(|_| "OS CSPRNG failure generating vault salt".to_string())?;
        let key_bytes = derive_key(pw, &salt);

        self.master_key = Some(key_bytes);
        self.salt = Some(salt);
        self.entries = Vec::new();
        self.ensure_prebuilt_subscription_container();
        self.persist()?;
        Ok(self.status())
    }

    pub fn lock(&mut self) -> VaultStatus {
        if let Some(ref mut k) = self.master_key {
            k.fill(0);
        }
        for e in &mut self.entries {
            e.secret.clear();
        }
        self.master_key = None;
        self.salt = None;
        self.entries.clear();
        self.status()
    }

    pub fn subscription_key_status(&self) -> SubscriptionKeyStatus {
        if !self.is_unlocked() {
            return SubscriptionKeyStatus {
                container_id: RESERVED_SUBSCRIPTION_CONTAINER_ID.to_string(),
                container_label: RESERVED_SUBSCRIPTION_CONTAINER_LABEL.to_string(),
                vault_unlocked: false,
                configured: false,
                key_preview: None,
                plan_tier: None,
                updated_at: None,
            };
        }
        match self
            .entries
            .iter()
            .find(|e| e.id == RESERVED_SUBSCRIPTION_CONTAINER_ID)
        {
            Some(entry) if !entry.secret.trim().is_empty() => {
                let raw = entry.secret.trim();
                let preview = mask_product_key(raw);
                let plan_tier = infer_plan_tier(raw);
                SubscriptionKeyStatus {
                    container_id: entry.id.clone(),
                    container_label: entry.label.clone(),
                    vault_unlocked: true,
                    configured: true,
                    key_preview: Some(preview),
                    plan_tier: Some(plan_tier),
                    updated_at: Some(entry.updated_at.clone()),
                }
            }
            _ => SubscriptionKeyStatus {
                container_id: RESERVED_SUBSCRIPTION_CONTAINER_ID.to_string(),
                container_label: RESERVED_SUBSCRIPTION_CONTAINER_LABEL.to_string(),
                vault_unlocked: true,
                configured: false,
                key_preview: None,
                plan_tier: None,
                updated_at: None,
            },
        }
    }

    pub fn set_subscription_key(&mut self, product_key: &str) -> Result<SubscriptionKeyStatus, String> {
        if !self.is_unlocked() {
            return Err("Unlock your Local Vault first to store your subscription product key.".to_string());
        }
        let clean = product_key.trim();
        if clean.len() < 8 {
            return Err("Product key appears too short (minimum 8 characters).".to_string());
        }
        self.ensure_prebuilt_subscription_container();
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.id == RESERVED_SUBSCRIPTION_CONTAINER_ID)
        {
            entry.secret = clean.to_string();
            entry.updated_at = Utc::now().to_rfc3339();
        }
        self.persist()?;
        Ok(self.subscription_key_status())
    }

    pub fn clear_subscription_key(&mut self) -> Result<SubscriptionKeyStatus, String> {
        if !self.is_unlocked() {
            return Err("Vault is locked.".to_string());
        }
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.id == RESERVED_SUBSCRIPTION_CONTAINER_ID)
        {
            entry.secret.clear();
            entry.updated_at = Utc::now().to_rfc3339();
        }
        self.persist()?;
        Ok(self.subscription_key_status())
    }

    pub fn get_subscription_key(&self) -> Option<String> {
        if !self.is_unlocked() {
            return None;
        }
        self.entries
            .iter()
            .find(|e| e.id == RESERVED_SUBSCRIPTION_CONTAINER_ID)
            .map(|e| e.secret.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn list_summaries(&self) -> Result<Vec<VaultEntrySummary>, String> {
        if !self.is_unlocked() {
            return Err("Vault is locked. Unlock with your master password first.".to_string());
        }
        Ok(self
            .entries
            .iter()
            .map(|e| VaultEntrySummary {
                id: e.id.clone(),
                label: e.label.clone(),
                service: e.service.clone(),
                username: e.username.clone(),
                notes: e.notes.clone(),
                is_reserved: e.is_reserved || e.id == RESERVED_SUBSCRIPTION_CONTAINER_ID,
                has_secret: !e.secret.trim().is_empty(),
                created_at: e.created_at.clone(),
                updated_at: e.updated_at.clone(),
            })
            .collect())
    }

    pub fn upsert_entry(&mut self, input: VaultEntryInput) -> Result<VaultEntrySummary, String> {
        if !self.is_unlocked() {
            return Err("Vault is locked. Unlock with your master password first.".to_string());
        }
        let label = input.label.trim().to_string();
        let service = input.service.trim().to_string();
        if label.is_empty() || input.secret.is_empty() {
            return Err("Credential label and secret value are required.".to_string());
        }

        let now = Utc::now().to_rfc3339();
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|e| e.label.eq_ignore_ascii_case(&label))
        {
            if !existing.is_reserved {
                existing.service = service;
                existing.username = input.username.trim().to_string();
                existing.notes = input.notes.trim().to_string();
            }
            existing.secret = input.secret;
            existing.updated_at = now;
            let summary = VaultEntrySummary {
                id: existing.id.clone(),
                label: existing.label.clone(),
                service: existing.service.clone(),
                username: existing.username.clone(),
                notes: existing.notes.clone(),
                is_reserved: existing.is_reserved,
                has_secret: !existing.secret.trim().is_empty(),
                created_at: existing.created_at.clone(),
                updated_at: existing.updated_at.clone(),
            };
            self.persist()?;
            return Ok(summary);
        }

        let entry = VaultEntry {
            id: Uuid::new_v4().to_string(),
            label,
            service,
            username: input.username.trim().to_string(),
            secret: input.secret,
            notes: input.notes.trim().to_string(),
            is_reserved: false,
            created_at: now.clone(),
            updated_at: now,
        };
        let summary = VaultEntrySummary {
            id: entry.id.clone(),
            label: entry.label.clone(),
            service: entry.service.clone(),
            username: entry.username.clone(),
            notes: entry.notes.clone(),
            is_reserved: false,
            has_secret: true,
            created_at: entry.created_at.clone(),
            updated_at: entry.updated_at.clone(),
        };
        self.entries.push(entry);
        self.persist()?;
        Ok(summary)
    }

    pub fn reveal_secret(&self, id: &str) -> Result<String, String> {
        if !self.is_unlocked() {
            return Err("Vault is locked.".to_string());
        }
        self.entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.secret.clone())
            .ok_or_else(|| "Credential entry not found.".to_string())
    }

    pub fn delete_entry(&mut self, id: &str) -> Result<VaultStatus, String> {
        if !self.is_unlocked() {
            return Err("Vault is locked.".to_string());
        }
        if id == RESERVED_SUBSCRIPTION_CONTAINER_ID {
            // Preserve the pre-built container; only clear its secret
            self.clear_subscription_key()?;
            return Ok(self.status());
        }
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        if self.entries.len() == before {
            return Err("Credential entry not found.".to_string());
        }
        self.persist()?;
        Ok(self.status())
    }

    fn persist(&self) -> Result<(), String> {
        let key_bytes = self
            .master_key
            .ok_or_else(|| "Vault is locked.".to_string())?;
        let salt = self.salt.ok_or_else(|| "Missing vault salt.".to_string())?;

        if let Some(parent) = self.vault_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create vault directory: {}", e))?;
        }

        let payload = VaultPayload {
            entries: self.entries.clone(),
        };
        let mut plaintext = serde_json::to_vec(&payload)
            .map_err(|e| format!("Failed to serialize vault payload: {}", e))?;

        let rng = SystemRandom::new();
        let mut nonce_bytes = [0u8; NONCE_LEN];
        rng.fill(&mut nonce_bytes)
            .map_err(|_| "OS CSPRNG failure generating nonce".to_string())?;

        let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes)
            .map_err(|_| "Failed to build AES-256-GCM key".to_string())?;
        let key = LessSafeKey::new(unbound);
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);

        key.seal_in_place_append_tag(nonce, Aad::from(VAULT_MAGIC.as_slice()), &mut plaintext)
            .map_err(|_| "AES-256-GCM encryption failed".to_string())?;

        let mut blob = Vec::with_capacity(VAULT_MAGIC.len() + SALT_LEN + NONCE_LEN + plaintext.len());
        blob.extend_from_slice(VAULT_MAGIC);
        blob.extend_from_slice(&salt);
        blob.extend_from_slice(&nonce_bytes);
        blob.extend_from_slice(&plaintext);

        write_file_restricted(&self.vault_path, &blob)
    }
}

fn mask_product_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 10 {
        return "••••••••".to_string();
    }
    let head: String = chars[..6].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{}••••••{}", head, tail)
}

fn infer_plan_tier(key: &str) -> String {
    let upper = key.to_ascii_uppercase();
    if upper.contains("TRIAL") {
        "14-Day Free Trial".to_string()
    } else if upper.contains("ENT") {
        "Enterprise Paid Plan".to_string()
    } else {
        "Paid Subscription".to_string()
    }
}

fn derive_key(password: &str, salt: &[u8; SALT_LEN]) -> [u8; 32] {
    let mut key = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PBKDF2_ITERS).unwrap(),
        salt,
        password.as_bytes(),
        &mut key,
    );
    key
}

fn write_file_restricted(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("enc.tmp");
    std::fs::write(&tmp, data).map_err(|e| format!("Failed to write vault temp file: {}", e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }

    std::fs::rename(&tmp, path).map_err(|e| format!("Failed to commit vault file: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_local_vault_encrypt_persist_unlock_and_wrong_password() {
        let dir = std::env::temp_dir().join(format!("nefertiti_vault_test_{}", Uuid::new_v4()));
        let path = dir.join("vault.enc");

        let mut vault = LocalVault::new(path.clone());
        assert!(!vault.is_initialized());
        let st = vault.unlock_or_init("SuperSecretMaster123!").expect("init vault");
        assert!(st.initialized && st.unlocked);
        // Pre-built Subscription Key container is auto-created
        assert_eq!(st.entry_count, 1);
        assert!(!vault.subscription_key_status().configured);

        // Store subscription product key in pre-built container
        let sub = vault
            .set_subscription_key("NFRT-PRO-DEMO-1234-5678")
            .expect("set product key");
        assert!(sub.configured);
        assert_eq!(sub.plan_tier.as_deref(), Some("Paid Subscription"));
        assert_eq!(
            vault.get_subscription_key().as_deref(),
            Some("NFRT-PRO-DEMO-1234-5678")
        );

        // Deleting reserved container only clears its secret, never deletes the container
        vault.delete_entry(RESERVED_SUBSCRIPTION_CONTAINER_ID).unwrap();
        assert!(!vault.subscription_key_status().configured);
        assert_eq!(vault.list_summaries().unwrap().len(), 1);

        let added = vault
            .upsert_entry(VaultEntryInput {
                label: "GitHub PAT".to_string(),
                service: "github.com".to_string(),
                username: "gwglaboratories".to_string(),
                secret: "dummy_example_value_98765".to_string(),
                notes: "Local repo push token".to_string(),
            })
            .expect("add entry");
        assert_eq!(vault.reveal_secret(&added.id).unwrap(), "dummy_example_value_98765");

        // Ensure ciphertext on disk does NOT contain plaintext secret
        let raw = std::fs::read(&path).unwrap();
        let raw_str = String::from_utf8_lossy(&raw);
        assert!(!raw_str.contains("dummy_example_value_98765"));

        // Lock clears RAM
        let locked = vault.lock();
        assert!(!locked.unlocked);
        assert!(vault.list_summaries().is_err());

        // Wrong password fails cleanly
        assert!(vault.unlock_or_init("WrongPassword!").is_err());

        // Correct password restores both pre-built container + user entry
        let unlocked = vault.unlock_or_init("SuperSecretMaster123!").expect("re-unlock");
        assert_eq!(unlocked.entry_count, 2);
        assert_eq!(vault.reveal_secret(&added.id).unwrap(), "dummy_example_value_98765");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
