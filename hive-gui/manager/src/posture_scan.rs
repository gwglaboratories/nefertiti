//! Native Rust Local System Vulnerability Posture Scanner (`SecMonitor` -> `SecCheck`).
//!
//! Runs 100% locally and read-only on the user's machine:
//! 1. Private key & secret file permission checks (`~/.ssh/*`, `.env`, `*.key`, `*.pem`).
//! 2. Exposed wildcard listening sockets (`0.0.0.0` / `::`).
//! 3. TLS certificate expiration checks (`*.crt`).
//! 4. OS firewall posture inspection (`ufw` / `firewall-cmd` / `nft` on Linux).

use crate::models::{FirewallStatus, LocalFinding, NetworkSnapshot, PostureReport};
use crate::net_monitor::get_hostname;
use chrono::{DateTime, NaiveDateTime, Utc};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Executes a full local posture scan and calculates a 0–100 posture score.
pub fn run_local_posture_scan(
    extra_scan_paths: &[String],
    network: &NetworkSnapshot,
) -> PostureReport {
    let mut findings: Vec<LocalFinding> = Vec::new();
    let mut checked_paths = 0usize;
    let mut checked_certs = 0usize;

    let candidate_dirs = default_scan_directories(extra_scan_paths);
    let mut seen_files: HashSet<PathBuf> = HashSet::new();

    for dir in &candidate_dirs {
        if !dir.exists() {
            continue;
        }
        scan_directory_for_secrets_and_certs(
            dir,
            &mut seen_files,
            &mut checked_paths,
            &mut checked_certs,
            &mut findings,
        );
    }

    // Check exposed wildcard listening sockets (0.0.0.0 / ::)
    let mut seen_ports: HashSet<(String, u16)> = HashSet::new();
    for conn in &network.connections {
        if conn.state != "LISTEN" {
            continue;
        }
        if conn.local_addr != "0.0.0.0" && conn.local_addr != "::" {
            continue;
        }
        if !seen_ports.insert((conn.protocol.clone(), conn.local_port)) {
            continue;
        }
        let is_high_risk_port = matches!(
            conn.local_port,
            22 | 23 | 2375 | 3306 | 5432 | 6379 | 8085 | 9200 | 11434 | 27017
        );
        let severity = if is_high_risk_port { "HIGH" } else { "MEDIUM" };
        findings.push(LocalFinding {
            id: format!("local-wildcard-{}-{}", conn.protocol, conn.local_port),
            severity: severity.to_string(),
            category: "network-exposure".to_string(),
            title: format!(
                "Wildcard Listening Port ({}:{})",
                conn.protocol.to_uppercase(),
                conn.local_port
            ),
            description: format!(
                "Process '{}' is listening on all network interfaces ({}:{}), exposing the service beyond localhost.",
                conn.process_name, conn.local_addr, conn.local_port
            ),
            target: format!("{}:{} ({})", conn.local_addr, conn.local_port, conn.process_name),
            recommendation: "Bind internal services to 127.0.0.1 or restrict external ingress with your local firewall.".to_string(),
            source: "local".to_string(),
            status: "open".to_string(),
            detected_at: Utc::now().to_rfc3339(),
            remediation_report: None,
        });
    }

    // Check OS Firewall status
    let firewall = check_os_firewall();
    if firewall.enabled == Some(false) {
        findings.push(LocalFinding {
            id: "local-firewall-disabled".to_string(),
            severity: "HIGH".to_string(),
            category: "firewall".to_string(),
            title: format!("OS Firewall Inactive ({})", firewall.engine),
            description: format!(
                "Local host firewall ({}) reports inactive/disabled: {}",
                firewall.engine, firewall.detail
            ),
            target: firewall.engine.clone(),
            recommendation: "Enable your OS firewall (e.g. `sudo ufw enable`) with default-deny incoming rules.".to_string(),
            source: "local".to_string(),
            status: "open".to_string(),
            detected_at: Utc::now().to_rfc3339(),
            remediation_report: None,
        });
    }

    // Sort findings by severity (CRITICAL > HIGH > MEDIUM > LOW)
    findings.sort_by(|a, b| {
        severity_rank(&a.severity)
            .cmp(&severity_rank(&b.severity))
            .then_with(|| a.id.cmp(&b.id))
    });

    let score = compute_posture_score(&findings);
    let healthy = !findings
        .iter()
        .any(|f| f.status != "remediated" && matches!(f.severity.as_str(), "CRITICAL" | "HIGH"));

    PostureReport {
        scanned_at: Utc::now().to_rfc3339(),
        hostname: get_hostname(),
        os: std::env::consts::OS.to_string(),
        posture_score: score,
        healthy,
        firewall,
        findings,
        checked_paths,
        checked_certs,
    }
}

fn severity_rank(sev: &str) -> u8 {
    match sev.to_ascii_uppercase().as_str() {
        "CRITICAL" => 0,
        "HIGH" => 1,
        "MEDIUM" => 2,
        "LOW" => 3,
        _ => 4,
    }
}

pub fn compute_posture_score(findings: &[LocalFinding]) -> u8 {
    let mut score: i32 = 100;
    for f in findings {
        if f.status == "remediated" {
            continue;
        }
        let penalty = match f.severity.to_ascii_uppercase().as_str() {
            "CRITICAL" => 25,
            "HIGH" => 12,
            "MEDIUM" => 5,
            "LOW" => 2,
            _ => 0,
        };
        score -= penalty;
    }
    score.clamp(0, 100) as u8
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

fn default_scan_directories(extra_scan_paths: &[String]) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(&home).join(".ssh"));
        dirs.push(PathBuf::from(&home).join(".nefertiti"));
    }
    dirs.push(PathBuf::from("/opt/nefertiti/certs"));
    for p in extra_scan_paths {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            dirs.push(expand_tilde(trimmed));
        }
    }
    dirs
}

pub fn scan_directory_for_secrets_and_certs(
    dir: &Path,
    seen: &mut HashSet<PathBuf>,
    checked_paths: &mut usize,
    checked_certs: &mut usize,
    findings: &mut Vec<LocalFinding>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen.insert(canon.clone()) {
            continue;
        }
        *checked_paths += 1;

        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let lower = name.to_ascii_lowercase();

        let is_private_secret = lower.ends_with(".key")
            || lower.ends_with(".pem")
            || lower == ".env"
            || lower == "id_rsa"
            || lower == "id_ed25519"
            || lower == "id_ecdsa";

        #[cfg(unix)]
        if is_private_secret {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = fs::metadata(&path) {
                let mode = meta.permissions().mode() & 0o777;
                if (mode & 0o077) != 0 {
                    let is_world = (mode & 0o007) != 0;
                    findings.push(LocalFinding {
                        id: format!(
                            "local-perm-{}",
                            canon
                                .to_string_lossy()
                                .chars()
                                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                                .collect::<String>()
                        ),
                        severity: if is_world { "HIGH" } else { "MEDIUM" }.to_string(),
                        category: "permissions".to_string(),
                        title: if is_world {
                            format!("World-Readable Secret File ({})", name)
                        } else {
                            format!("Group-Accessible Secret File ({})", name)
                        },
                        description: format!(
                            "Sensitive file '{}' has mode {:04o}; expected 0600 (owner read/write only).",
                            path.display(),
                            mode
                        ),
                        target: path.display().to_string(),
                        recommendation: format!("Restrict permissions with: chmod 0600 {}", path.display()),
                        source: "local".to_string(),
                        status: "open".to_string(),
                        detected_at: Utc::now().to_rfc3339(),
                        remediation_report: None,
                    });
                }
            }
        }

        if lower.ends_with(".crt") {
            *checked_certs += 1;
            if let Some(finding) = check_certificate_expiry(&path) {
                findings.push(finding);
            }
        }
    }
}

fn check_certificate_expiry(cert_path: &Path) -> Option<LocalFinding> {
    let mut cmd = Command::new("openssl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd
        .args(["x509", "-in"])
        .arg(cert_path)
        .args(["-noout", "-enddate"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let raw_date = stdout.trim().strip_prefix("notAfter=")?.trim();
    let parsed = parse_openssl_enddate(raw_date)?;
    let days_left = (parsed - Utc::now()).num_days();

    let name = cert_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("certificate.crt");

    if days_left < 0 {
        Some(LocalFinding {
            id: format!("local-cert-expired-{}", name),
            severity: "CRITICAL".to_string(),
            category: "tls".to_string(),
            title: format!("Expired TLS Certificate ({})", name),
            description: format!(
                "Certificate '{}' expired {} day(s) ago (notAfter={}).",
                cert_path.display(),
                -days_left,
                raw_date
            ),
            target: cert_path.display().to_string(),
            recommendation: "Rotate and re-issue this TLS certificate immediately.".to_string(),
            source: "local".to_string(),
            status: "open".to_string(),
            detected_at: Utc::now().to_rfc3339(),
            remediation_report: None,
        })
    } else if days_left <= 30 {
        Some(LocalFinding {
            id: format!("local-cert-expiring-{}", name),
            severity: "MEDIUM".to_string(),
            category: "tls".to_string(),
            title: format!("TLS Certificate Expiring Soon ({})", name),
            description: format!(
                "Certificate '{}' expires in {} day(s) (notAfter={}).",
                cert_path.display(),
                days_left,
                raw_date
            ),
            target: cert_path.display().to_string(),
            recommendation: "Schedule certificate renewal before expiration.".to_string(),
            source: "local".to_string(),
            status: "open".to_string(),
            detected_at: Utc::now().to_rfc3339(),
            remediation_report: None,
        })
    } else {
        None
    }
}

pub fn parse_openssl_enddate(raw: &str) -> Option<DateTime<Utc>> {
    // OpenSSL format: "Oct  9 10:43:00 2027 GMT"
    let normalized: String = raw
        .trim()
        .trim_end_matches("GMT")
        .trim()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let naive = NaiveDateTime::parse_from_str(&normalized, "%b %d %H:%M:%S %Y").ok()?;
    Some(DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc))
}

#[cfg(target_os = "linux")]
fn check_os_firewall() -> FirewallStatus {
    if let Ok(out) = Command::new("ufw").arg("status").output() {
        let text = format!(
            "{} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let lower = text.to_ascii_lowercase();
        if lower.contains("status: active") {
            return FirewallStatus {
                enabled: Some(true),
                engine: "ufw".to_string(),
                detail: "UFW active".to_string(),
            };
        }
        if lower.contains("status: inactive") {
            return FirewallStatus {
                enabled: Some(false),
                engine: "ufw".to_string(),
                detail: "UFW inactive".to_string(),
            };
        }
        // Unprivileged read often cannot run `ufw status` directly; fall back to /etc/ufw/ufw.conf
        if let Ok(conf) = fs::read_to_string("/etc/ufw/ufw.conf") {
            for line in conf.lines() {
                let l = line.trim();
                if l.eq_ignore_ascii_case("ENABLED=yes") {
                    return FirewallStatus {
                        enabled: Some(true),
                        engine: "ufw".to_string(),
                        detail: "Configured ENABLED=yes in /etc/ufw/ufw.conf".to_string(),
                    };
                }
                if l.eq_ignore_ascii_case("ENABLED=no") {
                    return FirewallStatus {
                        enabled: Some(false),
                        engine: "ufw".to_string(),
                        detail: "Configured ENABLED=no in /etc/ufw/ufw.conf".to_string(),
                    };
                }
            }
        }
    }

    if let Ok(out) = Command::new("firewall-cmd").arg("--state").output() {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
            return FirewallStatus {
                enabled: Some(txt.eq_ignore_ascii_case("running")),
                engine: "firewalld".to_string(),
                detail: txt,
            };
        }
    }

    FirewallStatus {
        enabled: None,
        engine: "linux-netfilter".to_string(),
        detail: "Requires elevated privileges or UFW/firewalld to verify".to_string(),
    }
}

#[cfg(not(target_os = "linux"))]
fn check_os_firewall() -> FirewallStatus {
    FirewallStatus {
        enabled: None,
        engine: std::env::consts::OS.to_string(),
        detail: "Firewall inspection pending platform probe".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_openssl_enddate() {
        let dt = parse_openssl_enddate("Oct  9 10:43:00 2027 GMT").expect("should parse");
        assert_eq!(dt.format("%Y-%m-%d").to_string(), "2027-10-09");
    }

    #[cfg(unix)]
    #[test]
    fn test_scan_directory_flags_0644_and_allows_0600_keys() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("nefertiti_sec_gui_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let bad_key = dir.join("exposed.key");
        let good_key = dir.join("locked.key");
        fs::write(&bad_key, b"fake key").unwrap();
        fs::write(&good_key, b"fake key").unwrap();
        fs::set_permissions(&bad_key, fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(&good_key, fs::Permissions::from_mode(0o600)).unwrap();

        let mut seen = HashSet::new();
        let mut checked_paths = 0;
        let mut checked_certs = 0;
        let mut findings = Vec::new();

        scan_directory_for_secrets_and_certs(
            &dir,
            &mut seen,
            &mut checked_paths,
            &mut checked_certs,
            &mut findings,
        );

        assert_eq!(checked_paths, 2);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].severity, "HIGH");
        assert!(findings[0].target.ends_with("exposed.key"));

        let score = compute_posture_score(&findings);
        assert_eq!(score, 88);

        let _ = fs::remove_dir_all(&dir);
    }
}
