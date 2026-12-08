//! Detailed Deliverable Report Email Delivery with Direct MIME Attachments (AWS SES v2).
//!
//! Zero-retention design:
//! 1. Collects generated deliverable files strictly inside `<workspace_path>/t3-<task_id[:12]>`.
//! 2. Packages deliverables for AWS SES `Content.Raw` MIME delivery:
//!    - 0 files: sends `Content.Simple` HTML + plain-text report.
//!    - 1 file (<= 7 MB): attaches the file directly with its real filename & MIME type.
//!    - Multiple files: bundles files (up to 7 MB raw budget) into a single `.zip` archive
//!      so the final base64-encoded MIME payload stays safely under AWS SES's 10 MB limit.
//! 3. Immediately cleans up the per-task temporary subdirectory `t3-<task_id[:12]>` after
//!    successful email dispatch so no user deliverables remain persisted on disk or cloud storage.

use chrono::Utc;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Raw attachment byte budget before base64 expansion (~33% overhead) and MIME framing,
/// leaving generous headroom below AWS SES's 10 MB raw message ceiling.
pub const MAX_RAW_ATTACHMENT_BYTES: usize = 7 * 1024 * 1024;
pub const MAX_FILES_TO_COLLECT: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeliverableItem {
    pub name: String,
    pub file_type: String,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub local_path: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedAttachment {
    pub filename: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct PackagedDeliverables {
    pub attachments: Vec<PreparedAttachment>,
    pub attached_names: Vec<String>,
    pub skipped_notes: Vec<String>,
    pub total_raw_bytes: usize,
}

#[derive(Debug, Clone, Default)]
pub struct EmailDispatchOutcome {
    pub sent: bool,
    pub used_raw_mime: bool,
    pub attached_files: Vec<String>,
    pub skipped_files: Vec<String>,
    pub message_id: Option<String>,
}

/// Resolves the AWS region consistently from `AWS_REGION`, then `AWS_DEFAULT_REGION`,
/// falling back to `us-east-2`.
pub fn resolve_aws_region() -> String {
    for key in ["AWS_REGION", "AWS_DEFAULT_REGION"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    "us-east-2".to_string()
}

/// Resolves the Reply-To address for non-promptable deliverable reports.
pub fn resolve_reply_to_email(from_email: &str) -> String {
    if let Ok(val) = std::env::var("AWS_SES_REPLY_TO") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return sanitize_header_value(trimmed);
        }
    }
    sanitize_header_value(from_email)
}

/// Derives a concise, user-safe task title from the original user prompt without exposing tier labels.
pub fn derive_task_title(prompt: &str) -> String {
    let first_line = prompt
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Completed Task");

    let scrubbed = strip_internal_tier_labels(first_line);
    let collapsed: String = scrubbed.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return "Completed Task".to_string();
    }

    let chars: Vec<char> = collapsed.chars().collect();
    if chars.len() <= 72 {
        collapsed
    } else {
        let truncated: String = chars[..69].iter().collect();
        format!("{}...", truncated.trim_end())
    }
}

/// Strips internal tier labels (e.g. "Tier 3", "T2.5") from user-facing email titles/summaries.
pub fn strip_internal_tier_labels(input: &str) -> String {
    let re = regex::Regex::new(r"(?i)\b(?:tier\s*[0-3](?:\.5)?|t[0-3](?:\.5)?)\b").unwrap();
    let replaced = re.replace_all(input, "");
    replaced
        .replace("  ", " ")
        .trim_matches(|c: char| c.is_whitespace() || c == ':' || c == '-')
        .to_string()
}

pub fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Prevents CRLF header injection in RFC 5322 headers.
pub fn sanitize_header_value(input: &str) -> String {
    input
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect::<String>()
        .trim()
        .to_string()
}

/// Sanitizes an attachment filename for `Content-Type` / `Content-Disposition` headers.
pub fn sanitize_mime_filename(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("deliverable.bin");
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '_' | '-' | ' ' => c,
            _ => '_',
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "deliverable.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Normalizes a relative path for inclusion inside a ZIP archive (forward slashes, no leading slash or `..`).
fn sanitize_zip_entry_name(name: &str) -> String {
    let normalized = name.replace('\\', "/");
    let parts: Vec<String> = normalized
        .split('/')
        .filter(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
        .map(|seg| {
            seg.chars()
                .map(|c| if c.is_control() || c == '\0' { '_' } else { c })
                .collect::<String>()
        })
        .collect();
    if parts.is_empty() {
        "deliverable.bin".to_string()
    } else {
        parts.join("/")
    }
}

/// Infers a standard MIME type from filename extension or declared file_type.
pub fn guess_mime_type(name: &str, declared_type: &str) -> String {
    let declared = declared_type.trim();
    if declared.contains('/') && !declared.contains('\r') && !declared.contains('\n') {
        return declared.to_string();
    }

    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "pdf" => "application/pdf",
        "csv" => "text/csv",
        "json" => "application/json",
        "md" | "markdown" => "text/markdown",
        "txt" | "log" => "text/plain",
        "html" | "htm" => "text/html",
        "xml" => "application/xml",
        "yaml" | "yml" => "application/x-yaml",
        "zip" => "application/zip",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "py" => "text/x-python",
        "rs" | "go" | "js" | "ts" | "tsx" | "jsx" | "css" | "sql" | "sh" => "text/plain",
        _ => "application/octet-stream",
    }
    .to_string()
}

pub fn format_human_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// RFC 4648 standard Base64 encoder (zero external crate dependency).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    let mut chunks = input.chunks_exact(3);

    for chunk in chunks.by_ref() {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(TABLE[(n & 0x3F) as usize] as char);
    }

    let rem = chunks.remainder();
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
            out.push('=');
        }
        _ => {}
    }

    out
}

/// Encodes bytes as RFC 2045 Base64 wrapped at 76 characters with CRLF line endings.
pub fn base64_encode_mime(input: &[u8]) -> String {
    let raw = base64_encode(input);
    let mut wrapped = String::with_capacity(raw.len() + (raw.len() / 76) * 2 + 2);
    for (i, chunk) in raw.as_bytes().chunks(76).enumerate() {
        if i > 0 {
            wrapped.push_str("\r\n");
        }
        wrapped.push_str(std::str::from_utf8(chunk).unwrap_or(""));
    }
    wrapped
}

/// Standard IEEE 802.3 CRC-32 used by PKZIP headers.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

/// Builds a standard PKZIP 2.0 (Store, method 0, UTF-8 flag) archive in memory.
pub fn build_zip_archive(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    if entries.is_empty() {
        return Err("Cannot create empty ZIP archive".to_string());
    }
    if entries.len() > u16::MAX as usize {
        return Err("Too many files for standard ZIP archive".to_string());
    }

    let mut archive: Vec<u8> = Vec::new();
    let mut central_dir: Vec<u8> = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut entry_count: u16 = 0;

    for (raw_name, data) in entries {
        if data.len() > u32::MAX as usize {
            return Err(format!("File '{}' exceeds 4 GiB ZIP32 limit", raw_name));
        }

        let mut safe_name = sanitize_zip_entry_name(raw_name);
        if seen_names.contains(&safe_name) {
            let mut idx = 2usize;
            loop {
                let candidate = format!("{}_{}", idx, safe_name);
                if !seen_names.contains(&candidate) {
                    safe_name = candidate;
                    break;
                }
                idx += 1;
            }
        }
        seen_names.insert(safe_name.clone());

        let name_bytes = safe_name.as_bytes();
        if name_bytes.len() > u16::MAX as usize {
            return Err(format!("Filename '{}' is too long for ZIP header", safe_name));
        }

        let local_offset = archive.len() as u32;
        let checksum = crc32(data);
        let size_u32 = data.len() as u32;
        let name_len_u16 = name_bytes.len() as u16;
        let utf8_flags: u16 = 0x0800; // EFS UTF-8 filename flag

        // Local file header (30 bytes + filename + data)
        archive.extend_from_slice(&0x0403_4b50u32.to_le_bytes()); // signature
        archive.extend_from_slice(&20u16.to_le_bytes()); // version needed (2.0)
        archive.extend_from_slice(&utf8_flags.to_le_bytes()); // general purpose bit flag
        archive.extend_from_slice(&0u16.to_le_bytes()); // compression method: 0 (store)
        archive.extend_from_slice(&0u16.to_le_bytes()); // mod time
        archive.extend_from_slice(&0x0021u16.to_le_bytes()); // mod date (1980-01-01)
        archive.extend_from_slice(&checksum.to_le_bytes()); // CRC-32
        archive.extend_from_slice(&size_u32.to_le_bytes()); // compressed size
        archive.extend_from_slice(&size_u32.to_le_bytes()); // uncompressed size
        archive.extend_from_slice(&name_len_u16.to_le_bytes()); // filename length
        archive.extend_from_slice(&0u16.to_le_bytes()); // extra field length
        archive.extend_from_slice(name_bytes);
        archive.extend_from_slice(data);

        // Central directory header (46 bytes + filename)
        central_dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes()); // signature
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central_dir.extend_from_slice(&utf8_flags.to_le_bytes()); // flags
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // compression method: store
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central_dir.extend_from_slice(&0x0021u16.to_le_bytes()); // mod date
        central_dir.extend_from_slice(&checksum.to_le_bytes()); // CRC-32
        central_dir.extend_from_slice(&size_u32.to_le_bytes()); // compressed size
        central_dir.extend_from_slice(&size_u32.to_le_bytes()); // uncompressed size
        central_dir.extend_from_slice(&name_len_u16.to_le_bytes()); // filename length
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra length
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // comment length
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk number start
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal file attributes
        central_dir.extend_from_slice(&0u32.to_le_bytes()); // external file attributes
        central_dir.extend_from_slice(&local_offset.to_le_bytes()); // local header offset
        central_dir.extend_from_slice(name_bytes);

        entry_count += 1;
    }

    let cd_offset = archive.len() as u32;
    let cd_size = central_dir.len() as u32;
    archive.extend_from_slice(&central_dir);

    // End of central directory record (22 bytes)
    archive.extend_from_slice(&0x0605_4b50u32.to_le_bytes()); // EOCD signature
    archive.extend_from_slice(&0u16.to_le_bytes()); // disk number
    archive.extend_from_slice(&0u16.to_le_bytes()); // disk where CD starts
    archive.extend_from_slice(&entry_count.to_le_bytes()); // entries on this disk
    archive.extend_from_slice(&entry_count.to_le_bytes()); // total entries
    archive.extend_from_slice(&cd_size.to_le_bytes()); // size of CD
    archive.extend_from_slice(&cd_offset.to_le_bytes()); // offset of CD
    archive.extend_from_slice(&0u16.to_le_bytes()); // comment length

    Ok(archive)
}

fn should_skip_entry_name(name: &str) -> bool {
    if name.starts_with('.') {
        return true;
    }
    matches!(
        name,
        "__pycache__" | "node_modules" | ".git" | ".venv" | "venv" | "target"
    ) || name.ends_with(".tmp")
        || name.ends_with(".swp")
        || name.ends_with(".pyc")
}

/// Validates that `candidate` resolves inside `allowed_root` (preventing path traversal / symlink escapes).
fn resolve_confined_file(candidate: &Path, allowed_root: &Path) -> Option<PathBuf> {
    let canon_root = fs::canonicalize(allowed_root).ok()?;
    let canon_file = fs::canonicalize(candidate).ok()?;
    if !canon_file.starts_with(&canon_root) {
        return None;
    }
    let meta = fs::metadata(&canon_file).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some(canon_file)
}

/// Scans a per-task workspace directory (`<workspace_path>/t3-<task_id[:12]>`) for generated deliverables.
pub fn collect_workspace_deliverables(
    task_workspace: &Path,
    allowed_root: &Path,
) -> Vec<DeliverableItem> {
    let canon_root = match fs::canonicalize(allowed_root) {
        Ok(p) => p,
        Err(_) => return Vec::new(),
    };
    let canon_task_ws = match fs::canonicalize(task_workspace) {
        Ok(p) if p.starts_with(&canon_root) && p.is_dir() => p,
        _ => return Vec::new(),
    };

    let mut stack = vec![canon_task_ws.clone()];
    let mut found: Vec<DeliverableItem> = Vec::new();

    while let Some(dir) = stack.pop() {
        if found.len() >= MAX_FILES_TO_COLLECT {
            break;
        }
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };

        let mut dir_entries: Vec<fs::DirEntry> = entries.flatten().collect();
        dir_entries.sort_by_key(|e| e.file_name());

        for entry in dir_entries {
            if found.len() >= MAX_FILES_TO_COLLECT {
                break;
            }
            let file_name = entry.file_name();
            let name_str = file_name.to_string_lossy();
            if should_skip_entry_name(&name_str) {
                continue;
            }

            let path = entry.path();
            // Reject symlinks that escape the per-task workspace
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.file_type().is_symlink() {
                continue;
            }

            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                if let Some(canon_file) = resolve_confined_file(&path, &canon_task_ws) {
                    let rel = canon_file
                        .strip_prefix(&canon_task_ws)
                        .unwrap_or(&canon_file)
                        .to_string_lossy()
                        .replace('\\', "/");
                    let size = meta.len();
                    let mime = guess_mime_type(&rel, "");
                    found.push(DeliverableItem {
                        name: rel,
                        file_type: mime,
                        download_url: None,
                        description: Some(format!("Generated deliverable ({})", format_human_size(size))),
                        local_path: Some(canon_file.to_string_lossy().to_string()),
                        size_bytes: Some(size),
                    });
                }
            }
        }
    }

    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// Merges Routa-reported deliverables with workspace-scanned deliverables, deduplicating by canonical path/name
/// and enforcing `allowed_root` confinement on all local paths.
pub fn merge_deliverables(
    reported: Vec<DeliverableItem>,
    scanned: Vec<DeliverableItem>,
    allowed_root: Option<&Path>,
) -> Vec<DeliverableItem> {
    let mut merged: Vec<DeliverableItem> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    for mut item in reported.into_iter().chain(scanned.into_iter()) {
        if let Some(raw_path) = item.local_path.clone() {
            let p = Path::new(&raw_path);
            let verified = match allowed_root {
                Some(root) => resolve_confined_file(p, root),
                None => fs::canonicalize(p).ok().filter(|cp| cp.is_file()),
            };
            match verified {
                Some(canon) => {
                    let canon_str = canon.to_string_lossy().to_string();
                    if !seen_paths.insert(canon_str.clone()) {
                        continue;
                    }
                    if item.size_bytes.is_none() {
                        item.size_bytes = fs::metadata(&canon).ok().map(|m| m.len());
                    }
                    item.local_path = Some(canon_str);
                }
                None => {
                    // Reject unverified/escaped local paths; keep only if there's an external download_url
                    item.local_path = None;
                    if item.download_url.is_none() {
                        continue;
                    }
                }
            }
        }

        let norm_name = item.name.trim().to_string();
        if norm_name.is_empty() || !seen_names.insert(norm_name.to_lowercase()) {
            continue;
        }
        item.file_type = guess_mime_type(&item.name, &item.file_type);
        merged.push(item);
    }

    merged
}

/// Reads local deliverable files and packages them for AWS SES `Content.Raw` attachment delivery:
/// - 1 file (<= 7 MB): attached directly with original sanitized filename and MIME type.
/// - Multiple files: bundled into a single `.zip` archive within the 7 MB raw budget.
/// - Oversized files: skipped cleanly with explanatory notes recorded for the email body.
pub fn package_deliverables_for_email(
    deliverables: &[DeliverableItem],
    allowed_root: Option<&Path>,
    task_id_hint: Option<&str>,
) -> PackagedDeliverables {
    let mut result = PackagedDeliverables::default();
    let mut readable_files: Vec<(String, String, Vec<u8>)> = Vec::new();

    for item in deliverables {
        let Some(ref raw_path) = item.local_path else {
            continue;
        };
        let path = Path::new(raw_path);
        let verified = match allowed_root {
            Some(root) => resolve_confined_file(path, root),
            None => fs::canonicalize(path).ok().filter(|cp| cp.is_file()),
        };

        let Some(canon_path) = verified else {
            result.skipped_notes.push(format!(
                "{} (skipped: file unavailable or outside task workspace)",
                item.name
            ));
            continue;
        };

        let meta = match fs::metadata(&canon_path) {
            Ok(m) => m,
            Err(_) => {
                result
                    .skipped_notes
                    .push(format!("{} (skipped: unreadable metadata)", item.name));
                continue;
            }
        };

        if meta.len() as usize > MAX_RAW_ATTACHMENT_BYTES {
            result.skipped_notes.push(format!(
                "{} ({} — exceeds {} email attachment limit)",
                item.name,
                format_human_size(meta.len()),
                format_human_size(MAX_RAW_ATTACHMENT_BYTES as u64)
            ));
            continue;
        }

        match fs::read(&canon_path) {
            Ok(bytes) => {
                let mime = guess_mime_type(&item.name, &item.file_type);
                readable_files.push((item.name.clone(), mime, bytes));
            }
            Err(_) => {
                result
                    .skipped_notes
                    .push(format!("{} (skipped: failed to read file)", item.name));
            }
        }
    }

    if readable_files.is_empty() {
        return result;
    }

    if readable_files.len() == 1 {
        let (name, mime, bytes) = readable_files.remove(0);
        let size = bytes.len();
        let safe_filename = sanitize_mime_filename(&name);
        result.attached_names.push(name);
        result.total_raw_bytes = size;
        result.attachments.push(PreparedAttachment {
            filename: safe_filename,
            mime_type: mime,
            bytes,
        });
        return result;
    }

    // Multiple files: bundle into a single ZIP archive up to MAX_RAW_ATTACHMENT_BYTES
    let mut zip_entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut running_bytes: usize = 0;
    let mut included_names: Vec<String> = Vec::new();
    // Reserve modest overhead per ZIP local + central directory header
    const ZIP_HEADER_OVERHEAD_PER_FILE: usize = 256;

    for (name, _mime, bytes) in readable_files {
        let projected = running_bytes + bytes.len() + ZIP_HEADER_OVERHEAD_PER_FILE;
        if projected > MAX_RAW_ATTACHMENT_BYTES {
            result.skipped_notes.push(format!(
                "{} ({} — omitted to stay within {} total email attachment limit)",
                name,
                format_human_size(bytes.len() as u64),
                format_human_size(MAX_RAW_ATTACHMENT_BYTES as u64)
            ));
            continue;
        }
        running_bytes = projected;
        included_names.push(name.clone());
        zip_entries.push((name, bytes));
    }

    if zip_entries.is_empty() {
        return result;
    }

    if zip_entries.len() == 1 {
        let (name, bytes) = zip_entries.remove(0);
        let mime = guess_mime_type(&name, "");
        result.total_raw_bytes = bytes.len();
        result.attached_names.push(name.clone());
        result.attachments.push(PreparedAttachment {
            filename: sanitize_mime_filename(&name),
            mime_type: mime,
            bytes,
        });
        return result;
    }

    match build_zip_archive(&zip_entries) {
        Ok(zip_bytes) if zip_bytes.len() <= MAX_RAW_ATTACHMENT_BYTES => {
            let short_id = task_id_hint
                .map(|t| {
                    t.chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                        .take(12)
                        .collect::<String>()
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "bundle".to_string());
            let zip_name = format!("nefertiti-deliverables-{}.zip", short_id);
            result.total_raw_bytes = zip_bytes.len();
            result.attached_names = included_names;
            result.attachments.push(PreparedAttachment {
                filename: zip_name,
                mime_type: "application/zip".to_string(),
                bytes: zip_bytes,
            });
        }
        Ok(_) => {
            result.skipped_notes.push(format!(
                "ZIP archive exceeded {} attachment limit",
                format_human_size(MAX_RAW_ATTACHMENT_BYTES as u64)
            ));
        }
        Err(e) => {
            result
                .skipped_notes
                .push(format!("Failed to bundle deliverables ZIP: {}", e));
        }
    }

    result
}

/// Safely removes the temporary per-task directory `<workspace_path>/t3-<task_id[:12]>`
/// after email dispatch to uphold zero-retention privacy.
/// Refuses to delete `allowed_root` itself or any directory whose name does not start with `t3-`.
pub fn cleanup_task_workspace(task_workspace: &Path, allowed_root: &Path) -> Result<bool, String> {
    if !task_workspace.exists() {
        return Ok(false);
    }
    let canon_root = fs::canonicalize(allowed_root)
        .map_err(|e| format!("Failed to canonicalize workspace root: {}", e))?;
    let canon_task = fs::canonicalize(task_workspace)
        .map_err(|e| format!("Failed to canonicalize task workspace: {}", e))?;

    if canon_task == canon_root || !canon_task.starts_with(&canon_root) {
        return Err("Refusing cleanup: target is not strictly inside user workspace root".to_string());
    }

    let dir_name = canon_task
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if !dir_name.starts_with("t3-") {
        return Err(format!(
            "Refusing cleanup: directory '{}' is not a per-task 't3-*' workspace",
            dir_name
        ));
    }

    fs::remove_dir_all(&canon_task)
        .map_err(|e| format!("Failed to remove temporary task workspace: {}", e))?;
    Ok(true)
}

/// Renders both HTML and plain-text email bodies with complete deliverable details,
/// attachment summary, actions taken, errors, and non-promptable safety notice.
pub fn render_deliverables_email_bodies(
    recipient_name: &str,
    task_title: &str,
    deliverables: &[DeliverableItem],
    packaged: &PackagedDeliverables,
    actions_taken: &[String],
    blocking_errors: &[String],
    detailed_summary: &str,
    full_output: Option<&str>,
) -> (String, String) {
    let clean_title = strip_internal_tier_labels(task_title);
    let clean_title = if clean_title.is_empty() {
        "Completed Task".to_string()
    } else {
        clean_title
    };
    let clean_summary = strip_internal_tier_labels(detailed_summary);
    let dashboard_url = std::env::var("PUBLIC_BASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "https://www.nefertitiai.com/dashboard".to_string());

    let attached_set: HashSet<&str> = packaged.attached_names.iter().map(String::as_str).collect();
    let bundled_zip_name = packaged
        .attachments
        .first()
        .filter(|a| a.mime_type == "application/zip" && packaged.attached_names.len() > 1)
        .map(|a| a.filename.as_str());

    // ── Deliverables HTML & Plain Text ───────────────────────────────────────
    let mut deliverables_html = String::new();
    let mut deliverables_text_lines: Vec<String> = Vec::new();

    for d in deliverables {
        let size_label = d
            .size_bytes
            .map(|sz| format!(", {}", format_human_size(sz)))
            .unwrap_or_default();

        let status_badge_html = if attached_set.contains(d.name.as_str()) {
            if let Some(zip_name) = bundled_zip_name {
                format!(
                    " <span style=\"display:inline-block;padding:2px 8px;border-radius:999px;background:#064e3b;color:#6ee7b7;font-size:11px;margin-left:6px;\">Attached in {}</span>",
                    html_escape(zip_name)
                )
            } else {
                " <span style=\"display:inline-block;padding:2px 8px;border-radius:999px;background:#064e3b;color:#6ee7b7;font-size:11px;margin-left:6px;\">Attached</span>".to_string()
            }
        } else {
            String::new()
        };

        let status_text = if attached_set.contains(d.name.as_str()) {
            if let Some(zip_name) = bundled_zip_name {
                format!(" [Attached in {}]", zip_name)
            } else {
                " [Attached]".to_string()
            }
        } else {
            String::new()
        };

        let url_html = match &d.download_url {
            Some(url) => format!(
                " &mdash; <a href=\"{}\" style=\"color: #d4af37; text-decoration: underline; font-weight: 500;\">Download File</a>",
                html_escape(url)
            ),
            None => String::new(),
        };
        let url_text = match &d.download_url {
            Some(url) => format!(" ({})", url),
            None => String::new(),
        };

        let desc_snippet = d.description.as_deref().unwrap_or("");
        deliverables_html.push_str(&format!(
            "<li style=\"margin-bottom: 10px; color: #38bdf8; font-size: 14px;\"><strong>{}</strong> <span style=\"color: #94a3b8; font-size: 12px;\">({}{})</span>{}{}{}</li>",
            html_escape(&d.name),
            html_escape(&d.file_type),
            html_escape(&size_label),
            status_badge_html,
            url_html,
            if !desc_snippet.is_empty() {
                format!(
                    "<br><span style=\"color: #cbd5e1; font-size: 13px;\">{}</span>",
                    html_escape(desc_snippet)
                )
            } else {
                String::new()
            }
        ));

        deliverables_text_lines.push(format!(
            "- {} ({}{}){}{}",
            d.name, d.file_type, size_label, status_text, url_text
        ));
    }

    if deliverables_html.is_empty() {
        deliverables_html = "<li style=\"color: #64748b; font-style: italic;\">No file deliverables were generated for this task.</li>".to_string();
        deliverables_text_lines.push("- No file deliverables were generated for this task.".to_string());
    }

    let skipped_html = if !packaged.skipped_notes.is_empty() {
        let items: String = packaged
            .skipped_notes
            .iter()
            .map(|n| {
                format!(
                    "<li style=\"margin-bottom: 4px; color: #fbbf24; font-size: 13px;\">{}</li>",
                    html_escape(n)
                )
            })
            .collect();
        format!(
            "<div style=\"margin-top: 12px; padding: 12px; background-color: #1c1917; border-left: 3px solid #f59e0b; border-radius: 6px;\"><p style=\"margin: 0 0 6px 0; color: #fde68a; font-size: 13px; font-weight: 600;\">Attachment Notes</p><ul style=\"margin: 0; padding-left: 18px;\">{}</ul></div>",
            items
        )
    } else {
        String::new()
    };

    let skipped_text = if !packaged.skipped_notes.is_empty() {
        format!(
            "\nAttachment Notes:\n- {}\n",
            packaged.skipped_notes.join("\n- ")
        )
    } else {
        String::new()
    };

    // ── Actions & Errors ─────────────────────────────────────────────────────
    let mut actions_html = String::new();
    let mut clean_actions: Vec<String> = Vec::new();
    for act in actions_taken {
        let cleaned = strip_internal_tier_labels(act);
        if cleaned.is_empty() {
            continue;
        }
        actions_html.push_str(&format!(
            "<li style=\"margin-bottom: 6px; color: #cbd5e1;\">{}</li>",
            html_escape(&cleaned)
        ));
        clean_actions.push(cleaned);
    }
    if actions_html.is_empty() {
        actions_html = "<li style=\"color: #64748b; font-style: italic;\">Automated workflow completed</li>".to_string();
        clean_actions.push("Automated workflow completed".to_string());
    }

    let mut errors_html = String::new();
    let mut clean_errors: Vec<String> = Vec::new();
    for err_item in blocking_errors {
        let cleaned = strip_internal_tier_labels(err_item);
        if cleaned.is_empty() {
            continue;
        }
        errors_html.push_str(&format!(
            "<li style=\"margin-bottom: 6px; color: #f87171;\">{}</li>",
            html_escape(&cleaned)
        ));
        clean_errors.push(cleaned);
    }
    if errors_html.is_empty() {
        errors_html = "<li style=\"color: #4ade80; font-style: italic;\">Zero blocking errors encountered</li>".to_string();
        clean_errors.push("None".to_string());
    }

    let full_output_section_html = match full_output.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) if raw != detailed_summary.trim() => {
            let cleaned_full = strip_internal_tier_labels(raw);
            let excerpt: String = cleaned_full.chars().take(12_000).collect();
            format!(
                r#"
    <h3 style="color: #cbd5e1; font-size: 16px; margin: 28px 0 12px 0;">📄 Detailed Report Output</h3>
    <div style="background-color: #090d16; padding: 16px; border-radius: 8px; border: 1px solid #1e293b; overflow-x: auto;">
      <pre style="color: #a7f3d0; font-family: monospace; font-size: 13px; white-space: pre-wrap; margin: 0;">{}</pre>
    </div>"#,
                html_escape(&excerpt)
            )
        }
        _ => String::new(),
    };

    let attachment_banner_html = if !packaged.attachments.is_empty() {
        let names: Vec<&str> = packaged
            .attachments
            .iter()
            .map(|a| a.filename.as_str())
            .collect();
        format!(
            "<p style=\"margin: 8px 0 0 0; color: #6ee7b7; font-size: 13px;\">📎 Directly attached: <strong>{}</strong> ({}) — temporary workspace files are deleted after delivery for privacy.</p>",
            html_escape(&names.join(", ")),
            format_human_size(packaged.total_raw_bytes as u64)
        )
    } else {
        String::new()
    };

    let body_html = format!(
        r#"<!DOCTYPE html>
<html>
<head><meta charset="utf-8"></head>
<body style="font-family: Inter, system-ui, -apple-system, sans-serif; background-color: #0f172a; color: #f8fafc; padding: 40px 20px; margin: 0;">
  <div style="max-width: 680px; margin: 0 auto; background-color: #1e293b; padding: 36px; border-radius: 16px; border: 1px solid #334155; box-shadow: 0 20px 25px -5px rgba(0, 0, 0, 0.5);">
    <div style="border-bottom: 1px solid #334155; padding-bottom: 20px; margin-bottom: 24px;">
      <h2 style="color: #d4af37; margin: 0 0 8px 0; font-size: 24px;">🐝 Nefertiti Hive — Deliverables &amp; Task Report</h2>
      <p style="color: #94a3b8; margin: 0; font-size: 14px;">Task: <strong style="color: #f8fafc;">{}</strong> | Prepared for: <strong style="color: #f8fafc;">{}</strong></p>
      {}
    </div>

    <div style="background-color: #0f172a; padding: 18px; border-radius: 10px; border-left: 4px solid #d4af37; margin-bottom: 28px;">
      <h4 style="color: #d4af37; margin: 0 0 6px 0; font-size: 14px; text-transform: uppercase; letter-spacing: 0.05em;">Executive Summary</h4>
      <p style="margin: 0; color: #f8fafc; font-size: 15px; line-height: 1.6; white-space: pre-wrap;">{}</p>
    </div>

    <h3 style="color: #cbd5e1; font-size: 16px; margin: 24px 0 12px 0;">📦 Deliverables &amp; Generated Assets</h3>
    <ul style="margin: 0; padding-left: 20px;">{}</ul>
    {}

    <h3 style="color: #cbd5e1; font-size: 16px; margin: 24px 0 12px 0;">⚡ Actions Taken</h3>
    <ul style="margin: 0; padding-left: 20px;">{}</ul>

    <h3 style="color: #cbd5e1; font-size: 16px; margin: 24px 0 12px 0;">🚨 Status &amp; Issues</h3>
    <ul style="margin: 0; padding-left: 20px;">{}</ul>
    {}

    <div style="margin-top: 36px; padding-top: 20px; border-top: 1px solid #334155; text-align: center;">
      <p style="color: #64748b; font-size: 12px; line-height: 1.5; margin: 0 0 8px 0;">
        <strong>Notice:</strong> This email was dispatched automatically by Nefertiti Hive. Replies to this email address are unmonitored and cannot prompt or trigger backend systems.
      </p>
      <p style="color: #64748b; font-size: 12px; margin: 0;">
        To continue your workflow, please visit your <a href="{}" style="color: #d4af37; text-decoration: underline;">Nefertiti Hive Dashboard</a>.
      </p>
    </div>
  </div>
</body>
</html>"#,
        html_escape(&clean_title),
        html_escape(recipient_name),
        attachment_banner_html,
        html_escape(&clean_summary),
        deliverables_html,
        skipped_html,
        actions_html,
        errors_html,
        full_output_section_html,
        html_escape(&dashboard_url)
    );

    let body_text = format!(
        "Nefertiti Hive — Deliverables & Task Report\n\
         Task: {}\n\
         Prepared for: {}\n\n\
         Executive Summary:\n{}\n\n\
         Deliverables & Generated Assets:\n{}\n{}\n\
         Actions Taken:\n- {}\n\n\
         Status & Issues:\n- {}\n\n\
         Notice: This email was dispatched automatically by Nefertiti Hive. Replies to this email address are unmonitored and cannot prompt or trigger backend systems.\n\
         Dashboard: {}",
        clean_title,
        recipient_name,
        clean_summary,
        deliverables_text_lines.join("\n"),
        skipped_text,
        clean_actions.join("\n- "),
        clean_errors.join("\n- "),
        dashboard_url
    );

    (body_html, body_text)
}

/// Builds a standards-compliant RFC 5322 + RFC 2046 MIME message suitable for AWS SES `Content.Raw`.
pub fn build_raw_mime_email(
    from_email: &str,
    to_email: &str,
    reply_to: &str,
    subject: &str,
    body_text: &str,
    body_html: &str,
    attachments: &[PreparedAttachment],
) -> Vec<u8> {
    let from = sanitize_header_value(from_email);
    let to = sanitize_header_value(to_email);
    let reply = sanitize_header_value(reply_to);
    let clean_subject = sanitize_header_value(subject);
    let encoded_subject = format!("=?UTF-8?B?{}?=", base64_encode(clean_subject.as_bytes()));

    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let mixed_boundary = format!("----=_NefertitiMixed_{}", nonce);
    let alt_boundary = format!("----=_NefertitiAlt_{}", nonce);

    let mut mime = String::with_capacity(body_html.len() * 2 + 4096);
    mime.push_str(&format!("From: {}\r\n", from));
    mime.push_str(&format!("To: {}\r\n", to));
    mime.push_str(&format!("Reply-To: {}\r\n", reply));
    mime.push_str(&format!("Subject: {}\r\n", encoded_subject));
    mime.push_str("MIME-Version: 1.0\r\n");
    mime.push_str("Auto-Submitted: auto-generated\r\n");
    mime.push_str("X-Auto-Response-Suppress: All\r\n");
    mime.push_str(&format!(
        "Content-Type: multipart/mixed; boundary=\"{}\"\r\n\r\n",
        mixed_boundary
    ));

    // Part 1: multipart/alternative (plain text + HTML)
    mime.push_str(&format!("--{}\r\n", mixed_boundary));
    mime.push_str(&format!(
        "Content-Type: multipart/alternative; boundary=\"{}\"\r\n\r\n",
        alt_boundary
    ));

    mime.push_str(&format!("--{}\r\n", alt_boundary));
    mime.push_str("Content-Type: text/plain; charset=\"UTF-8\"\r\n");
    mime.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
    mime.push_str(&base64_encode_mime(body_text.as_bytes()));
    mime.push_str("\r\n");

    mime.push_str(&format!("--{}\r\n", alt_boundary));
    mime.push_str("Content-Type: text/html; charset=\"UTF-8\"\r\n");
    mime.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
    mime.push_str(&base64_encode_mime(body_html.as_bytes()));
    mime.push_str("\r\n");

    mime.push_str(&format!("--{}--\r\n", alt_boundary));

    // Part 2+: Binary/file attachments
    for att in attachments {
        let safe_name = sanitize_mime_filename(&att.filename);
        let safe_mime = sanitize_header_value(&att.mime_type);
        mime.push_str(&format!("--{}\r\n", mixed_boundary));
        mime.push_str(&format!(
            "Content-Type: {}; name=\"{}\"\r\n",
            safe_mime, safe_name
        ));
        mime.push_str(&format!(
            "Content-Disposition: attachment; filename=\"{}\"\r\n",
            safe_name
        ));
        mime.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
        mime.push_str(&base64_encode_mime(&att.bytes));
        mime.push_str("\r\n");
    }

    mime.push_str(&format!("--{}--\r\n", mixed_boundary));
    mime.into_bytes()
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    type HmacSha256 = Hmac<Sha256>;
    let mut mac: HmacSha256 = Mac::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn get_signature_key(secret: &str, date_stamp: &str, region_name: &str, service_name: &str) -> Vec<u8> {
    let k_secret = format!("AWS4{}", secret);
    let k_date = hmac_sha256(k_secret.as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region_name.as_bytes());
    let k_service = hmac_sha256(&k_region, service_name.as_bytes());
    hmac_sha256(&k_service, b"aws4_request")
}

/// Sends a signed AWS SES v2 `POST /v2/email/outbound-emails` request.
async fn dispatch_ses_v2_payload(
    payload: &serde_json::Value,
    aws_region: &str,
    access_key: &str,
    secret_key: &str,
    http_client: &reqwest::Client,
) -> Result<Option<String>, String> {
    let host = format!("email.{}.amazonaws.com", aws_region);
    let canonical_uri = "/v2/email/outbound-emails";

    let payload_bytes = serde_json::to_vec(payload)
        .map_err(|e| format!("Failed to serialize SES payload: {}", e))?;
    let payload_hash = hex::encode(Sha256::digest(&payload_bytes));

    let now = Utc::now();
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

    let canonical_request_hash = hex::encode(Sha256::digest(canonical_request.as_bytes()));
    let credential_scope = format!("{}/{}/ses/aws4_request", date_stamp, aws_region);
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{}\n{}",
        amz_date, credential_scope, canonical_request_hash
    );

    let signing_key = get_signature_key(secret_key, &date_stamp, aws_region, "ses");
    let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));

    let authorization_header = format!(
        "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
        access_key, credential_scope, signed_headers, signature
    );

    let endpoint = format!("https://{}{}", host, canonical_uri);

    let resp = http_client
        .post(&endpoint)
        .header("Content-Type", "application/json")
        .header("Host", &host)
        .header("X-Amz-Date", &amz_date)
        .header("Authorization", &authorization_header)
        .body(payload_bytes)
        .send()
        .await
        .map_err(|e| format!("Failed to contact Amazon SES endpoint ({}): {}", endpoint, e))?;

    let status = resp.status();
    let body_text = resp.text().await.unwrap_or_default();

    if status.is_success() {
        let msg_id = serde_json::from_str::<serde_json::Value>(&body_text)
            .ok()
            .and_then(|v| v.get("MessageId").and_then(|m| m.as_str()).map(|s| s.to_string()));
        Ok(msg_id)
    } else {
        Err(format!(
            "Amazon SES returned HTTP {} (region={}): {}",
            status, aws_region, body_text
        ))
    }
}

/// Dispatches detailed deliverable reports and direct MIME attachments via AWS SES v2.
///
/// Enforces:
/// 1. Zero internal tier disclosure in subject, HTML, and plain text.
/// 2. Non-promptable `Reply-To` and automated disclaimer headers.
/// 3. Direct MIME attachment via `Content.Raw` when local deliverable files exist (auto-zipping
///    multiple files within the 7 MB raw / 10 MB SES limit); `Content.Simple` otherwise.
#[allow(clippy::too_many_arguments)]
pub async fn send_task_deliverables_email(
    recipient_email: &str,
    recipient_name: &str,
    task_title: &str,
    deliverables: &[DeliverableItem],
    actions_taken: &[String],
    blocking_errors: &[String],
    detailed_summary: &str,
    full_output: Option<&str>,
    allowed_workspace_root: Option<&Path>,
    task_id_hint: Option<&str>,
    aws_region: &str,
    from_email: &str,
    http_client: &reqwest::Client,
) -> Result<EmailDispatchOutcome, String> {
    let recipient = sanitize_header_value(recipient_email);
    if recipient.is_empty() || !recipient.contains('@') {
        return Err("Invalid or missing recipient email address".to_string());
    }

    let packaged = package_deliverables_for_email(deliverables, allowed_workspace_root, task_id_hint);
    let clean_title = derive_task_title(task_title);
    let subject = format!("Your Hive Deliverables & Report: {}", clean_title);
    let reply_to = resolve_reply_to_email(from_email);

    let (body_html, body_text) = render_deliverables_email_bodies(
        recipient_name,
        &clean_title,
        deliverables,
        &packaged,
        actions_taken,
        blocking_errors,
        detailed_summary,
        full_output,
    );

    let access_key = match std::env::var("AWS_ACCESS_KEY_ID") {
        Ok(k) if !k.trim().is_empty() => k,
        _ => {
            tracing::warn!("AWS_ACCESS_KEY_ID not set. Skipping deliverables email dispatch.");
            return Ok(EmailDispatchOutcome {
                sent: false,
                used_raw_mime: !packaged.attachments.is_empty(),
                attached_files: packaged.attached_names,
                skipped_files: packaged.skipped_notes,
                message_id: None,
            });
        }
    };
    let secret_key = match std::env::var("AWS_SECRET_ACCESS_KEY") {
        Ok(s) if !s.trim().is_empty() => s,
        _ => {
            tracing::warn!("AWS_SECRET_ACCESS_KEY not set. Skipping deliverables email dispatch.");
            return Ok(EmailDispatchOutcome {
                sent: false,
                used_raw_mime: !packaged.attachments.is_empty(),
                attached_files: packaged.attached_names,
                skipped_files: packaged.skipped_notes,
                message_id: None,
            });
        }
    };

    let used_raw_mime = !packaged.attachments.is_empty();
    let payload = if used_raw_mime {
        let raw_mime = build_raw_mime_email(
            from_email,
            &recipient,
            &reply_to,
            &subject,
            &body_text,
            &body_html,
            &packaged.attachments,
        );
        // AWS SES v2 Raw message max size is 10 MB (10_485_760 bytes)
        if raw_mime.len() > 10 * 1024 * 1024 {
            return Err(format!(
                "Encoded MIME email ({}) exceeds AWS SES 10 MB limit",
                format_human_size(raw_mime.len() as u64)
            ));
        }
        let encoded_raw = base64_encode(&raw_mime);
        serde_json::json!({
            "FromEmailAddress": from_email,
            "Destination": {
                "ToAddresses": [recipient]
            },
            "Content": {
                "Raw": {
                    "Data": encoded_raw
                }
            }
        })
    } else {
        serde_json::json!({
            "FromEmailAddress": from_email,
            "ReplyToAddresses": [reply_to],
            "Destination": {
                "ToAddresses": [recipient]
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
        })
    };

    tracing::info!(
        "📧 Dispatching deliverables email (region={}, raw_mime={}, attachments={}, skipped={})",
        aws_region,
        used_raw_mime,
        packaged.attachments.len(),
        packaged.skipped_notes.len()
    );

    let msg_id = dispatch_ses_v2_payload(&payload, aws_region, &access_key, &secret_key, http_client).await?;

    tracing::info!(
        "✅ Deliverables email dispatched via AWS SES (message_id={:?}, raw_mime={}, attached_count={})",
        msg_id,
        used_raw_mime,
        packaged.attached_names.len()
    );

    Ok(EmailDispatchOutcome {
        sent: true,
        used_raw_mime,
        attached_files: packaged.attached_names,
        skipped_files: packaged.skipped_notes,
        message_id: msg_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_base64_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        let long = vec![b'A'; 120];
        let wrapped = base64_encode_mime(&long);
        for line in wrapped.split("\r\n") {
            assert!(line.len() <= 76);
        }
    }

    #[test]
    fn test_crc32_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn test_build_zip_archive_structure() {
        let entries = vec![
            ("report.md".to_string(), b"# Summary\nAll good.\n".to_vec()),
            ("nested/data.csv".to_string(), b"a,b\n1,2\n".to_vec()),
        ];
        let zip = build_zip_archive(&entries).expect("zip should build");
        // Starts with PK\x03\x04 local file header
        assert_eq!(&zip[0..4], &[0x50, 0x4B, 0x03, 0x04]);
        // Contains EOCD signature near end
        let eocd_pos = zip.len() - 22;
        assert_eq!(&zip[eocd_pos..eocd_pos + 4], &[0x50, 0x4B, 0x05, 0x06]);
        // Total entry count = 2
        assert_eq!(u16::from_le_bytes([zip[eocd_pos + 10], zip[eocd_pos + 11]]), 2);
    }

    #[test]
    fn test_derive_task_title_strips_tier_labels() {
        let title = derive_task_title("Tier 3: Generate Q4 financial report PDF\nSecond line ignored");
        assert!(!title.to_lowercase().contains("tier"));
        assert_eq!(title, "Generate Q4 financial report PDF");
    }

    #[test]
    fn test_collect_package_and_cleanup_workspace_single_and_multi() {
        let root = std::env::temp_dir().join(format!("nefertiti_deliv_test_{}", uuid::Uuid::new_v4()));
        let task_ws = root.join("t3-abc123456789");
        fs::create_dir_all(task_ws.join("charts")).unwrap();

        // Write deliverables + ignored hidden file
        fs::write(task_ws.join("report.pdf"), b"%PDF-1.4 fake pdf bytes").unwrap();
        fs::write(task_ws.join(".hidden"), b"ignore me").unwrap();

        let scanned = collect_workspace_deliverables(&task_ws, &root);
        assert_eq!(scanned.len(), 1);
        assert_eq!(scanned[0].name, "report.pdf");
        assert_eq!(scanned[0].file_type, "application/pdf");

        // Single file attaches directly (not zipped)
        let pkg_single = package_deliverables_for_email(&scanned, Some(&root), Some("abc123456789"));
        assert_eq!(pkg_single.attachments.len(), 1);
        assert_eq!(pkg_single.attachments[0].filename, "report.pdf");
        assert_eq!(pkg_single.attachments[0].mime_type, "application/pdf");

        // Add second file -> multiple files bundled into ZIP
        fs::write(task_ws.join("charts").join("metrics.csv"), b"k,v\nx,1\n").unwrap();
        let scanned_multi = collect_workspace_deliverables(&task_ws, &root);
        assert_eq!(scanned_multi.len(), 2);

        let pkg_multi = package_deliverables_for_email(&scanned_multi, Some(&root), Some("abc123456789"));
        assert_eq!(pkg_multi.attachments.len(), 1);
        assert_eq!(pkg_multi.attachments[0].filename, "nefertiti-deliverables-abc123456789.zip");
        assert_eq!(pkg_multi.attachments[0].mime_type, "application/zip");
        assert_eq!(pkg_multi.attached_names.len(), 2);

        // Path traversal attempt rejected
        let escaped = DeliverableItem {
            name: "passwd".to_string(),
            file_type: "text/plain".to_string(),
            download_url: None,
            description: None,
            local_path: Some("/etc/hosts".to_string()),
            size_bytes: None,
        };
        let pkg_escaped = package_deliverables_for_email(&[escaped], Some(&root), None);
        assert!(pkg_escaped.attachments.is_empty());
        assert_eq!(pkg_escaped.skipped_notes.len(), 1);

        // Cleanup refuses to delete root itself
        assert!(cleanup_task_workspace(&root, &root).is_err());

        // Cleanup removes only t3-* task dir and leaves root intact
        assert_eq!(cleanup_task_workspace(&task_ws, &root).unwrap(), true);
        assert!(!task_ws.exists());
        assert!(root.exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_build_raw_mime_email_headers_and_parts() {
        let att = PreparedAttachment {
            filename: "bad\r\nname.pdf".to_string(),
            mime_type: "application/pdf".to_string(),
            bytes: b"%PDF-1.4 test".to_vec(),
        };
        let raw = build_raw_mime_email(
            "no-reply@nefertitiai.com",
            "user@example.com",
            "no-reply@nefertitiai.com",
            "Your Hive Deliverables: Q4 Report",
            "Plain text summary",
            "<p>HTML summary</p>",
            &[att],
        );
        let text = String::from_utf8(raw).expect("MIME must be valid ASCII/UTF-8");
        assert!(text.contains("MIME-Version: 1.0\r\n"));
        assert!(text.contains("Content-Type: multipart/mixed;"));
        assert!(text.contains("Content-Type: multipart/alternative;"));
        assert!(text.contains("Content-Disposition: attachment; filename=\"bad__name.pdf\""));
        assert!(!text.contains("filename=\"bad\r\n"));
        assert!(text.contains("Reply-To: no-reply@nefertitiai.com\r\n"));
    }

    #[test]
    fn test_render_deliverables_bodies_include_text_deliverables_and_no_tier_leak() {
        let items = vec![DeliverableItem {
            name: "summary.pdf".to_string(),
            file_type: "application/pdf".to_string(),
            download_url: None,
            description: Some("Quarterly PDF".to_string()),
            local_path: None,
            size_bytes: Some(2048),
        }];
        let pkg = PackagedDeliverables {
            attachments: vec![PreparedAttachment {
                filename: "summary.pdf".to_string(),
                mime_type: "application/pdf".to_string(),
                bytes: vec![0; 2048],
            }],
            attached_names: vec!["summary.pdf".to_string()],
            skipped_notes: vec![],
            total_raw_bytes: 2048,
        };
        let (html, text) = render_deliverables_email_bodies(
            "Alice",
            "Tier 3 Quarterly Report",
            &items,
            &pkg,
            &["Completed Tier 3 PDF synthesis".to_string()],
            &[],
            "Tier 3 task generated summary.pdf.",
            None,
        );
        assert!(text.contains("summary.pdf"));
        assert!(text.contains("[Attached]"));
        assert!(html.contains("summary.pdf"));
        assert!(html.contains("Attached"));
        assert!(!html.to_lowercase().contains("tier 3"));
        assert!(!text.to_lowercase().contains("tier 3"));
    }

    #[test]
    fn test_mime_and_zip_interop_with_python_stdlib() {
        let zip_bytes = build_zip_archive(&[
            ("report.md".to_string(), b"# Hello Nefertiti\n".to_vec()),
            ("data/numbers.csv".to_string(), b"a,b\n10,20\n".to_vec()),
        ])
        .expect("zip build");

        let att = PreparedAttachment {
            filename: "nefertiti-deliverables-demo.zip".to_string(),
            mime_type: "application/zip".to_string(),
            bytes: zip_bytes,
        };

        let raw_mime = build_raw_mime_email(
            "no-reply@nefertitiai.com",
            "recipient@example.com",
            "no-reply@nefertitiai.com",
            "Your Hive Deliverables & Report: Demo",
            "Plain summary",
            "<p>HTML summary</p>",
            &[att],
        );

        let tmp = std::env::temp_dir().join(format!("nefertiti_mime_interop_{}.eml", uuid::Uuid::new_v4()));
        fs::write(&tmp, &raw_mime).unwrap();

        let py_script = r#"
import email, io, sys, zipfile
with open(sys.argv[1], 'rb') as f:
    msg = email.message_from_bytes(f.read())
assert msg['From'] == 'no-reply@nefertitiai.com'
assert msg['To'] == 'recipient@example.com'
assert msg['Reply-To'] == 'no-reply@nefertitiai.com'
parts = {p.get_content_type(): p for p in msg.walk() if not p.is_multipart()}
assert 'text/plain' in parts and b'Plain summary' in parts['text/plain'].get_payload(decode=True)
assert 'text/html' in parts and b'<p>HTML summary</p>' in parts['text/html'].get_payload(decode=True)
assert 'application/zip' in parts
zdata = parts['application/zip'].get_payload(decode=True)
with zipfile.ZipFile(io.BytesIO(zdata), 'r') as zf:
    assert zf.testzip() is None
    assert sorted(zf.namelist()) == ['data/numbers.csv', 'report.md']
    assert zf.read('report.md') == b'# Hello Nefertiti\n'
    assert zf.read('data/numbers.csv') == b'a,b\n10,20\n'
print('MIME_ZIP_INTEROP_OK')
"#;

        let output = std::process::Command::new("python3")
            .arg("-c")
            .arg(py_script)
            .arg(&tmp)
            .output()
            .expect("python3 should run");
        let _ = fs::remove_file(&tmp);

        assert!(
            output.status.success(),
            "Python MIME/ZIP interop check failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("MIME_ZIP_INTEROP_OK"));
    }

    #[tokio::test]
    #[ignore = "Sends a live AWS SES email when TEST_DELIVERABLES_EMAIL_TO is set"]
    async fn test_live_ses_deliverables_email_e2e() {
        let _ = dotenvy::from_path("../.env");
        let recipient = std::env::var("TEST_DELIVERABLES_EMAIL_TO")
            .expect("Set TEST_DELIVERABLES_EMAIL_TO to run live SES E2E test");
        let region = resolve_aws_region();
        let from_email = std::env::var("AWS_SES_FROM_EMAIL")
            .unwrap_or_else(|_| "no-reply@nefertitiai.com".to_string());

        let root = std::env::temp_dir().join(format!("nefertiti_ses_e2e_{}", uuid::Uuid::new_v4()));
        let task_id = "e2e9876543210000";
        let task_ws = root.join("t3-e2e987654321");
        fs::create_dir_all(task_ws.join("reports")).unwrap();

        fs::write(
            task_ws.join("executive_summary.md"),
            b"# Nefertiti Hive Deliverable Verification\n\nThis markdown report was attached directly via AWS SES Content.Raw MIME and purged from temporary server storage immediately after dispatch.\n",
        )
        .unwrap();
        fs::write(
            task_ws.join("reports").join("metrics.csv"),
            b"metric,status,value\nmime_attachments,pass,100%\nzero_retention_cleanup,pass,enabled\n",
        )
        .unwrap();

        let deliverables = collect_workspace_deliverables(&task_ws, &root);
        assert_eq!(deliverables.len(), 2);

        let http_client = reqwest::Client::new();
        let outcome = send_task_deliverables_email(
            &recipient,
            "Mark",
            "End-to-End Deliverables MIME Email Verification",
            &deliverables,
            &[
                "Collected generated workspace deliverables from isolated task directory".to_string(),
                "Bundled deliverables into a ZIP archive and built RFC 2046 MIME email".to_string(),
                "Dispatched directly via AWS SES v2 Content.Raw without cloud file retention".to_string(),
            ],
            &[],
            "Your end-to-end deliverables email verification completed successfully. Both generated files are attached inside the ZIP archive, and the temporary workspace was immediately removed.",
            Some("Full verification log:\n- Workspace scanned: 2 files\n- MIME mode: Content.Raw\n- Cleanup: Pending post-dispatch"),
            Some(&root),
            Some(task_id),
            &region,
            &from_email,
            &http_client,
        )
        .await
        .expect("Live SES send_task_deliverables_email should succeed");

        assert!(outcome.sent, "Expected email to be dispatched");
        assert!(outcome.used_raw_mime, "Expected AWS SES Content.Raw MIME path");
        assert_eq!(outcome.attached_files.len(), 2);

        let cleaned = cleanup_task_workspace(&task_ws, &root).expect("cleanup should succeed");
        assert!(cleaned);
        assert!(!task_ws.exists(), "Temporary task workspace must be removed after dispatch");
        let _ = fs::remove_dir_all(&root);

        println!(
            "LIVE_SES_E2E_OK region={} from={} to={} raw_mime={} attached={:?} message_id={:?}",
            region, from_email, recipient, outcome.used_raw_mime, outcome.attached_files, outcome.message_id
        );
    }
}
