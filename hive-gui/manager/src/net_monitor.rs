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
    sort_connections(&mut out);

    out
}

#[cfg(target_os = "windows")]
fn collect_os_connections(trusted_hosts: &[String]) -> Vec<NetworkConnection> {
    let pid_map = build_windows_pid_map();
    let mut out = Vec::new();
    out.extend(collect_windows_tcp4(&pid_map, trusted_hosts));
    out.extend(collect_windows_tcp6(&pid_map, trusted_hosts));
    out.extend(collect_windows_udp4(&pid_map, trusted_hosts));
    out.extend(collect_windows_udp6(&pid_map, trusted_hosts));
    sort_connections(&mut out);
    out
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn collect_os_connections(_trusted_hosts: &[String]) -> Vec<NetworkConnection> {
    Vec::new()
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn sort_connections(out: &mut [NetworkConnection]) {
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
}

#[cfg(target_os = "windows")]
fn build_windows_pid_map() -> HashMap<u32, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut map = HashMap::new();
    map.insert(0, "System Idle".to_string());
    map.insert(4, "System".to_string());

    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return map;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if !name.is_empty() {
                    map.insert(entry.th32ProcessID, name);
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    map
}

#[cfg(target_os = "windows")]
fn win_tcp_state(state: u32) -> &'static str {
    match state {
        1 => "CLOSE",
        2 => "LISTEN",
        3 => "SYN_SENT",
        4 => "SYN_RECV",
        5 => "ESTABLISHED",
        6 => "FIN_WAIT1",
        7 => "FIN_WAIT2",
        8 => "CLOSE_WAIT",
        9 => "CLOSING",
        10 => "LAST_ACK",
        11 => "TIME_WAIT",
        12 => "DELETE_TCB",
        _ => "UNKNOWN",
    }
}

#[cfg(target_os = "windows")]
fn win_port(raw: u32) -> u16 {
    u16::from_be((raw & 0xFFFF) as u16)
}

#[cfg(target_os = "windows")]
fn collect_windows_tcp4(
    pid_map: &HashMap<u32, String>,
    trusted_hosts: &[String],
) -> Vec<NetworkConnection> {
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_ALL,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;

    let mut size: u32 = 0;
    let mut buf: Vec<u8> = Vec::new();
    for _ in 0..4 {
        let ptr = if buf.is_empty() {
            std::ptr::null_mut()
        } else {
            buf.as_mut_ptr() as *mut core::ffi::c_void
        };
        let rc = unsafe {
            GetExtendedTcpTable(ptr, &mut size, 0, AF_INET as u32, TCP_TABLE_OWNER_PID_ALL, 0)
        };
        if rc == NO_ERROR {
            break;
        }
        if rc == ERROR_INSUFFICIENT_BUFFER && size > 0 {
            buf.resize(size as usize + 64, 0);
        } else {
            return Vec::new();
        }
    }
    if buf.len() < std::mem::size_of::<MIB_TCPTABLE_OWNER_PID>() {
        return Vec::new();
    }

    let mut out = Vec::new();
    unsafe {
        let table = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
        let count = table.dwNumEntries as usize;
        let rows_ptr = table.table.as_ptr();
        let max_rows = (buf.len().saturating_sub(4)) / std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
        for i in 0..count.min(max_rows) {
            let row = &*rows_ptr.add(i);
            let local_addr = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string();
            let local_port = win_port(row.dwLocalPort);
            let state = win_tcp_state(row.dwState).to_string();
            let (remote_addr, remote_port) = if state == "LISTEN" {
                ("0.0.0.0".to_string(), 0u16)
            } else {
                (
                    Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes()).to_string(),
                    win_port(row.dwRemotePort),
                )
            };
            let pid = row.dwOwningPid;
            let process_name = pid_map
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| format!("pid:{}", pid));
            let is_nefertiti = is_nefertiti_process_name(&process_name);
            let privacy_class = classify_privacy(&remote_addr, &state, trusted_hosts);
            out.push(NetworkConnection {
                protocol: "tcp".to_string(),
                local_addr,
                local_port,
                remote_addr,
                remote_port,
                state,
                pid: Some(pid),
                process_name,
                is_nefertiti_process: is_nefertiti,
                privacy_class,
            });
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn collect_windows_tcp6(
    pid_map: &HashMap<u32, String>,
    trusted_hosts: &[String],
) -> Vec<NetworkConnection> {
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_ALL,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET6;

    let mut size: u32 = 0;
    let mut buf: Vec<u8> = Vec::new();
    for _ in 0..4 {
        let ptr = if buf.is_empty() {
            std::ptr::null_mut()
        } else {
            buf.as_mut_ptr() as *mut core::ffi::c_void
        };
        let rc = unsafe {
            GetExtendedTcpTable(ptr, &mut size, 0, AF_INET6 as u32, TCP_TABLE_OWNER_PID_ALL, 0)
        };
        if rc == NO_ERROR {
            break;
        }
        if rc == ERROR_INSUFFICIENT_BUFFER && size > 0 {
            buf.resize(size as usize + 64, 0);
        } else {
            return Vec::new();
        }
    }
    if buf.len() < std::mem::size_of::<MIB_TCP6TABLE_OWNER_PID>() {
        return Vec::new();
    }

    let mut out = Vec::new();
    unsafe {
        let table = &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID);
        let count = table.dwNumEntries as usize;
        let rows_ptr = table.table.as_ptr();
        let max_rows = (buf.len().saturating_sub(4)) / std::mem::size_of::<MIB_TCP6ROW_OWNER_PID>();
        for i in 0..count.min(max_rows) {
            let row = &*rows_ptr.add(i);
            let local_addr = Ipv6Addr::from(row.ucLocalAddr).to_string();
            let local_port = win_port(row.dwLocalPort);
            let state = win_tcp_state(row.dwState).to_string();
            let (remote_addr, remote_port) = if state == "LISTEN" {
                ("::".to_string(), 0u16)
            } else {
                (
                    Ipv6Addr::from(row.ucRemoteAddr).to_string(),
                    win_port(row.dwRemotePort),
                )
            };
            let pid = row.dwOwningPid;
            let process_name = pid_map
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| format!("pid:{}", pid));
            let is_nefertiti = is_nefertiti_process_name(&process_name);
            let privacy_class = classify_privacy(&remote_addr, &state, trusted_hosts);
            out.push(NetworkConnection {
                protocol: "tcp6".to_string(),
                local_addr,
                local_port,
                remote_addr,
                remote_port,
                state,
                pid: Some(pid),
                process_name,
                is_nefertiti_process: is_nefertiti,
                privacy_class,
            });
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn collect_windows_udp4(
    pid_map: &HashMap<u32, String>,
    trusted_hosts: &[String],
) -> Vec<NetworkConnection> {
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedUdpTable, MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID, UDP_TABLE_OWNER_PID,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;

    let mut size: u32 = 0;
    let mut buf: Vec<u8> = Vec::new();
    for _ in 0..4 {
        let ptr = if buf.is_empty() {
            std::ptr::null_mut()
        } else {
            buf.as_mut_ptr() as *mut core::ffi::c_void
        };
        let rc = unsafe {
            GetExtendedUdpTable(ptr, &mut size, 0, AF_INET as u32, UDP_TABLE_OWNER_PID, 0)
        };
        if rc == NO_ERROR {
            break;
        }
        if rc == ERROR_INSUFFICIENT_BUFFER && size > 0 {
            buf.resize(size as usize + 64, 0);
        } else {
            return Vec::new();
        }
    }
    if buf.len() < std::mem::size_of::<MIB_UDPTABLE_OWNER_PID>() {
        return Vec::new();
    }

    let mut out = Vec::new();
    unsafe {
        let table = &*(buf.as_ptr() as *const MIB_UDPTABLE_OWNER_PID);
        let count = table.dwNumEntries as usize;
        let rows_ptr = table.table.as_ptr();
        let max_rows = (buf.len().saturating_sub(4)) / std::mem::size_of::<MIB_UDPROW_OWNER_PID>();
        for i in 0..count.min(max_rows) {
            let row = &*rows_ptr.add(i);
            let local_addr = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string();
            let local_port = win_port(row.dwLocalPort);
            let remote_addr = "0.0.0.0".to_string();
            let state = "LISTEN".to_string();
            let pid = row.dwOwningPid;
            let process_name = pid_map
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| format!("pid:{}", pid));
            let is_nefertiti = is_nefertiti_process_name(&process_name);
            let privacy_class = classify_privacy(&remote_addr, &state, trusted_hosts);
            out.push(NetworkConnection {
                protocol: "udp".to_string(),
                local_addr,
                local_port,
                remote_addr,
                remote_port: 0,
                state,
                pid: Some(pid),
                process_name,
                is_nefertiti_process: is_nefertiti,
                privacy_class,
            });
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn collect_windows_udp6(
    pid_map: &HashMap<u32, String>,
    trusted_hosts: &[String],
) -> Vec<NetworkConnection> {
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedUdpTable, MIB_UDP6ROW_OWNER_PID, MIB_UDP6TABLE_OWNER_PID, UDP_TABLE_OWNER_PID,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET6;

    let mut size: u32 = 0;
    let mut buf: Vec<u8> = Vec::new();
    for _ in 0..4 {
        let ptr = if buf.is_empty() {
            std::ptr::null_mut()
        } else {
            buf.as_mut_ptr() as *mut core::ffi::c_void
        };
        let rc = unsafe {
            GetExtendedUdpTable(ptr, &mut size, 0, AF_INET6 as u32, UDP_TABLE_OWNER_PID, 0)
        };
        if rc == NO_ERROR {
            break;
        }
        if rc == ERROR_INSUFFICIENT_BUFFER && size > 0 {
            buf.resize(size as usize + 64, 0);
        } else {
            return Vec::new();
        }
    }
    if buf.len() < std::mem::size_of::<MIB_UDP6TABLE_OWNER_PID>() {
        return Vec::new();
    }

    let mut out = Vec::new();
    unsafe {
        let table = &*(buf.as_ptr() as *const MIB_UDP6TABLE_OWNER_PID);
        let count = table.dwNumEntries as usize;
        let rows_ptr = table.table.as_ptr();
        let max_rows = (buf.len().saturating_sub(4)) / std::mem::size_of::<MIB_UDP6ROW_OWNER_PID>();
        for i in 0..count.min(max_rows) {
            let row = &*rows_ptr.add(i);
            let local_addr = Ipv6Addr::from(row.ucLocalAddr).to_string();
            let local_port = win_port(row.dwLocalPort);
            let remote_addr = "::".to_string();
            let state = "LISTEN".to_string();
            let pid = row.dwOwningPid;
            let process_name = pid_map
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| format!("pid:{}", pid));
            let is_nefertiti = is_nefertiti_process_name(&process_name);
            let privacy_class = classify_privacy(&remote_addr, &state, trusted_hosts);
            out.push(NetworkConnection {
                protocol: "udp6".to_string(),
                local_addr,
                local_port,
                remote_addr,
                remote_port: 0,
                state,
                pid: Some(pid),
                process_name,
                is_nefertiti_process: is_nefertiti,
                privacy_class,
            });
        }
    }
    out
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
