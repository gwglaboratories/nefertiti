//! Cross-platform OS Network Transparency Monitor (Native Rust).
//!
//! On Linux, reads `/proc/net/{tcp,tcp6,udp}` and resolves socket inodes to owning PIDs and
//! process names via `/proc/<pid>/fd` + `/proc/<pid>/comm` (zero external subprocesses, read-only,
//! zero disk logging). On non-Linux hosts, falls back cleanly so CI cross-builds succeed.

use crate::models::{NetworkConnection, NetworkSnapshot, PrivacyClass};
use chrono::Utc;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const NEFERTITI_PROC_MARKERS: &[&str] = &[
    "nefertiti",
    "routa",
    "hermes",
    "coordinator",
    "hivemonitor",
    "coder",
    "laya",
    "guardrails",
    "vaultwarden",
    "livekit",
    "ollama",
];

pub fn get_hostname() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(name) = std::fs::read_to_string("/etc/hostname") {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "local-host".to_string())
}

pub fn is_nefertiti_process_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    NEFERTITI_PROC_MARKERS.iter().any(|m| lower.contains(m))
}

pub fn is_loopback_or_unspecified(addr: &str) -> bool {
    let trimmed = addr.trim();
    if trimmed.is_empty()
        || trimmed == "0.0.0.0"
        || trimmed == "::"
        || trimmed == "::1"
        || trimmed == "*"
    {
        return true;
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return ip.is_loopback() || ip.is_unspecified();
    }
    false
}

pub fn classify_privacy(remote_addr: &str, state: &str, trusted_hosts: &[String]) -> PrivacyClass {
    if state == "LISTEN" || is_loopback_or_unspecified(remote_addr) {
        return PrivacyClass::Localhost;
    }
    let clean_remote = remote_addr.trim();
    for allowed in trusted_hosts {
        let pat = allowed.trim();
        if pat.is_empty() {
            continue;
        }
        if clean_remote == pat || clean_remote.starts_with(pat) {
            return PrivacyClass::TrustedHive;
        }
    }
    PrivacyClass::External
}

/// Captures a real-time in-memory snapshot of active OS sockets and owning processes.
pub fn capture_network_snapshot(trusted_hosts: &[String]) -> NetworkSnapshot {
    let connections = collect_os_connections(trusted_hosts);

    let mut localhost_count = 0usize;
    let mut trusted_hive_count = 0usize;
    let mut external_count = 0usize;
    let mut nefertiti_external_count = 0usize;
    let mut listening_wildcard_count = 0usize;

    for c in &connections {
        match c.privacy_class {
            PrivacyClass::Localhost => localhost_count += 1,
            PrivacyClass::TrustedHive => trusted_hive_count += 1,
            PrivacyClass::External => {
                external_count += 1;
                if c.is_nefertiti_process {
                    nefertiti_external_count += 1;
                }
            }
        }
        if c.state == "LISTEN" && (c.local_addr == "0.0.0.0" || c.local_addr == "::") {
            listening_wildcard_count += 1;
        }
    }

    NetworkSnapshot {
        captured_at: Utc::now().to_rfc3339(),
        hostname: get_hostname(),
        os: std::env::consts::OS.to_string(),
        total_connections: connections.len(),
        localhost_count,
        trusted_hive_count,
        external_count,
        nefertiti_external_count,
        listening_wildcard_count,
        connections,
    }
}

#[cfg(target_os = "linux")]
fn collect_os_connections(trusted_hosts: &[String]) -> Vec<NetworkConnection> {
    let inode_map = build_linux_socket_inode_map();
    let mut out = Vec::new();

    for (path, proto, is_v6) in [
        ("/proc/net/tcp", "tcp", false),
        ("/proc/net/tcp6", "tcp6", true),
        ("/proc/net/udp", "udp", false),
        ("/proc/net/udp6", "udp6", true),
    ] {
        if let Ok(content) = std::fs::read_to_string(path) {
            out.extend(parse_proc_net_table(
                &content,
                proto,
                is_v6,
                &inode_map,
                trusted_hosts,
            ));
        }
    }

    // Sort: External Nefertiti first, then External, TrustedHive, Localhost, then port
    out.sort_by(|a, b| {
        let rank = |c: &NetworkConnection| -> u8 {
            match (&c.privacy_class, c.is_nefertiti_process) {
                (PrivacyClass::External, true) => 0,
                (PrivacyClass::External, false) => 1,
                (PrivacyClass::TrustedHive, _) => 2,
                (PrivacyClass::Localhost, _) => 3,
            }
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.process_name.cmp(&b.process_name))
            .then_with(|| a.local_port.cmp(&b.local_port))
    });

    out
}

#[cfg(not(target_os = "linux"))]
fn collect_os_connections(_trusted_hosts: &[String]) -> Vec<NetworkConnection> {
    Vec::new()
}

#[cfg(target_os = "linux")]
fn build_linux_socket_inode_map() -> HashMap<u64, (u32, String)> {
    let mut map = HashMap::new();
    let Ok(proc_entries) = std::fs::read_dir("/proc") else {
        return map;
    };

    for entry in proc_entries.flatten() {
        let fname = entry.file_name();
        let Some(pid) = fname.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let fd_dir = entry.path().join("fd");
        let Ok(fds) = std::fs::read_dir(&fd_dir) else {
            continue;
        };
        let proc_name = std::fs::read_to_string(entry.path().join("comm"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| format!("pid-{}", pid));

        for fd in fds.flatten() {
            if let Ok(link) = std::fs::read_link(fd.path()) {
                let target = link.to_string_lossy();
                if let Some(rest) = target.strip_prefix("socket:[").and_then(|s| s.strip_suffix(']')) {
                    if let Ok(inode) = rest.parse::<u64>() {
                        map.entry(inode).or_insert_with(|| (pid, proc_name.clone()));
                    }
                }
            }
        }
    }

    map
}

pub fn decode_tcp_state(hex_state: &str) -> &'static str {
    match hex_state {
        "01" => "ESTABLISHED",
        "02" => "SYN_SENT",
        "03" => "SYN_RECV",
        "04" => "FIN_WAIT1",
        "05" => "FIN_WAIT2",
        "06" => "TIME_WAIT",
        "07" => "CLOSE",
        "08" => "CLOSE_WAIT",
        "09" => "LAST_ACK",
        "0A" => "LISTEN",
        "0B" => "CLOSING",
        _ => "UNKNOWN",
    }
}

pub fn decode_proc_ip_port(hex_pair: &str, is_v6: bool) -> Option<(String, u16)> {
    let (ip_hex, port_hex) = hex_pair.split_once(':')?;
    let port = u16::from_str_radix(port_hex, 16).ok()?;

    if !is_v6 && ip_hex.len() == 8 {
        let raw = u32::from_str_radix(ip_hex, 16).ok()?;
        let ip = Ipv4Addr::from(raw.to_le_bytes());
        return Some((ip.to_string(), port));
    }

    if is_v6 && ip_hex.len() == 32 {
        let mut bytes = [0u8; 16];
        for i in 0..4 {
            let chunk = &ip_hex[i * 8..(i + 1) * 8];
            let word = u32::from_str_radix(chunk, 16).ok()?;
            let le = word.to_le_bytes();
            bytes[i * 4..i * 4 + 4].copy_from_slice(&le);
        }
        let ip = Ipv6Addr::from(bytes);
        // Normalize IPv4-mapped IPv6 addresses (::ffff:127.0.0.1 -> 127.0.0.1)
        if let Some(v4) = ip.to_ipv4_mapped() {
            return Some((v4.to_string(), port));
        }
        return Some((ip.to_string(), port));
    }

    None
}

pub fn parse_proc_net_table(
    content: &str,
    protocol: &str,
    is_v6: bool,
    inode_map: &HashMap<u64, (u32, String)>,
    trusted_hosts: &[String],
) -> Vec<NetworkConnection> {
    let mut rows = Vec::new();
    for line in content.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        let Some((local_addr, local_port)) = decode_proc_ip_port(cols[1], is_v6) else {
            continue;
        };
        let Some((remote_addr, remote_port)) = decode_proc_ip_port(cols[2], is_v6) else {
            continue;
        };
        let state = if protocol.starts_with("udp") {
            if remote_port == 0 {
                "LISTEN"
            } else {
                "ESTABLISHED"
            }
        } else {
            decode_tcp_state(cols[3])
        };

        let inode = cols[9].parse::<u64>().unwrap_or(0);
        let (pid, process_name) = match inode_map.get(&inode) {
            Some((p, name)) => (Some(*p), name.clone()),
            None => (None, "system / root".to_string()),
        };

        let is_nefertiti_process = is_nefertiti_process_name(&process_name);
        let privacy_class = classify_privacy(&remote_addr, state, trusted_hosts);

        rows.push(NetworkConnection {
            protocol: protocol.to_string(),
            local_addr,
            local_port,
            remote_addr,
            remote_port,
            state: state.to_string(),
            pid,
            process_name,
            is_nefertiti_process,
            privacy_class,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_ipv4_and_ipv6_proc_entries() {
        // 0100007F:A679 -> 127.0.0.1:42617
        assert_eq!(
            decode_proc_ip_port("0100007F:A679", false),
            Some(("127.0.0.1".to_string(), 42617))
        );
        // 00000000:0050 -> 0.0.0.0:80
        assert_eq!(
            decode_proc_ip_port("00000000:0050", false),
            Some(("0.0.0.0".to_string(), 80))
        );
        // IPv6 loopback ::1
        assert_eq!(
            decode_proc_ip_port("00000000000000000000000001000000:01BB", true),
            Some(("::1".to_string(), 443))
        );
    }

    #[test]
    fn test_privacy_classification_and_proc_parsing() {
        let sample = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:A679 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 1001
   1: 0100007F:C350 0A6433C6:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 1002
   2: 0100007F:C351 08080808:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 1003
";
        let mut inodes = HashMap::new();
        inodes.insert(1001u64, (42u32, "nefertiti-server".to_string()));
        inodes.insert(1002u64, (43u32, "routa-gateway".to_string()));
        inodes.insert(1003u64, (44u32, "curl".to_string()));

        let trusted = vec!["198.51.100.10".to_string()];
        let parsed = parse_proc_net_table(sample, "tcp", false, &inodes, &trusted);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].privacy_class, PrivacyClass::Localhost);
        assert!(parsed[0].is_nefertiti_process);
        assert_eq!(parsed[1].remote_addr, "198.51.100.10");
        assert_eq!(parsed[1].privacy_class, PrivacyClass::TrustedHive);
        assert_eq!(parsed[2].remote_addr, "8.8.8.8");
        assert_eq!(parsed[2].privacy_class, PrivacyClass::External);
    }
}
