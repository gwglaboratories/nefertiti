//! Auditable Packet-Level Network Monitor (Native Rust).
//!
//! Captures all network traffic packets into a bounded, volatile in-memory ring buffer
//! (zero automatic disk logging) so users can pause, scroll, `Ctrl+F` search, and export
//! auditable network records.
//!
//! - On Linux with `CAP_NET_RAW` (or root): opens an `AF_PACKET` `SOCK_RAW` (`ETH_P_ALL`)
//!   socket with zero external C-library dependencies (`libpcap` not required) and decodes
//!   Ethernet II / 802.1Q VLAN / IPv4 / IPv6 / ARP / TCP / UDP / ICMP / DNS QNAME / TLS SNI.
//! - Without `CAP_NET_RAW` (or on non-Linux hosts): falls back cleanly to `SocketFallback`
//!   mode, feeding chronological OS socket connection events into the same auditable ring
//!   buffer and displaying a clear non-root `setcap` privilege hint.

use crate::models::{
    CaptureMode, LocalFinding, NetworkSnapshot, PacketBatchResponse, PacketCaptureStatus,
    PacketDirection, PacketRecord, PrivacyClass,
};
use crate::net_monitor::is_loopback_or_unspecified;
use chrono::{SecondsFormat, Utc};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

pub const DEFAULT_PACKET_BUFFER_CAPACITY: usize = 50_000;

#[derive(Debug, Clone)]
pub struct ProcessHint {
    pub pid: Option<u32>,
    pub process_name: String,
    pub is_nefertiti_process: bool,
}

#[derive(Default)]
pub struct EndpointProcessIndex {
    /// Exact tuple: (local_port, remote_ip, remote_port) -> ProcessHint
    exact: HashMap<(u16, String, u16), ProcessHint>,
    /// Local port fallback: local_port -> ProcessHint
    by_local_port: HashMap<u16, ProcessHint>,
}

impl EndpointProcessIndex {
    pub fn update_from_snapshot(&mut self, snap: &NetworkSnapshot) {
        self.exact.clear();
        self.by_local_port.clear();
        for c in &snap.connections {
            let hint = ProcessHint {
                pid: c.pid,
                process_name: c.process_name.clone(),
                is_nefertiti_process: c.is_nefertiti_process,
            };
            if c.remote_port > 0 && !c.remote_addr.is_empty() {
                self.exact
                    .insert((c.local_port, c.remote_addr.clone(), c.remote_port), hint.clone());
            }
            if c.local_port > 0 {
                self.by_local_port.entry(c.local_port).or_insert(hint);
            }
        }
    }

    pub fn lookup(
        &self,
        src_ip: &str,
        src_port: Option<u16>,
        dst_ip: &str,
        dst_port: Option<u16>,
    ) -> Option<ProcessHint> {
        if let (Some(sp), Some(dp)) = (src_port, dst_port) {
            if let Some(h) = self.exact.get(&(sp, dst_ip.to_string(), dp)) {
                return Some(h.clone());
            }
            if let Some(h) = self.exact.get(&(dp, src_ip.to_string(), sp)) {
                return Some(h.clone());
            }
        }
        if let Some(sp) = src_port {
            if let Some(h) = self.by_local_port.get(&sp) {
                return Some(h.clone());
            }
        }
        if let Some(dp) = dst_port {
            if let Some(h) = self.by_local_port.get(&dp) {
                return Some(h.clone());
            }
        }
        None
    }
}

struct RingInner {
    mode: CaptureMode,
    running: bool,
    capacity: usize,
    next_seq: u64,
    total_captured: u64,
    dropped_count: u64,
    localhost_packets: u64,
    trusted_hive_packets: u64,
    external_packets: u64,
    privilege_notice: Option<String>,
    records: VecDeque<PacketRecord>,
    fallback_seen: HashSet<String>,
}

pub struct PacketCaptureEngine {
    inner: RwLock<RingInner>,
    paused: AtomicBool,
    trusted_hosts: RwLock<Vec<String>>,
    proc_index: RwLock<EndpointProcessIndex>,
}

impl PacketCaptureEngine {
    pub fn new(capacity: usize, initial_trusted_hosts: Vec<String>) -> Arc<Self> {
        let cap = capacity.max(100);
        Arc::new(Self {
            inner: RwLock::new(RingInner {
                mode: CaptureMode::SocketFallback,
                running: false,
                capacity: cap,
                next_seq: 1,
                total_captured: 0,
                dropped_count: 0,
                localhost_packets: 0,
                trusted_hive_packets: 0,
                external_packets: 0,
                privilege_notice: None,
                records: VecDeque::with_capacity(cap.min(4096)),
                fallback_seen: HashSet::new(),
            }),
            paused: AtomicBool::new(false),
            trusted_hosts: RwLock::new(initial_trusted_hosts),
            proc_index: RwLock::new(EndpointProcessIndex::default()),
        })
    }

    pub fn update_trusted_hosts(&self, hosts: Vec<String>) {
        if let Ok(mut guard) = self.trusted_hosts.write() {
            *guard = hosts;
        }
    }

    pub fn update_process_index(&self, snap: &NetworkSnapshot) {
        if let Ok(mut guard) = self.proc_index.write() {
            guard.update_from_snapshot(snap);
        }
        self.record_socket_fallback_snapshot(snap);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) -> PacketCaptureStatus {
        self.paused.store(paused, Ordering::Relaxed);
        self.status()
    }

    pub fn clear(&self) -> PacketCaptureStatus {
        if let Ok(mut guard) = self.inner.write() {
            guard.records.clear();
            guard.total_captured = 0;
            guard.dropped_count = 0;
            guard.localhost_packets = 0;
            guard.trusted_hive_packets = 0;
            guard.external_packets = 0;
            guard.fallback_seen.clear();
        }
        self.status()
    }

    pub fn status(&self) -> PacketCaptureStatus {
        let paused = self.is_paused();
        let guard = self.inner.read().expect("packet ring lock poisoned");
        Self::build_status(&guard, paused)
    }

    fn build_status(guard: &RingInner, paused: bool) -> PacketCaptureStatus {
        PacketCaptureStatus {
            mode: guard.mode.clone(),
            running: guard.running,
            paused,
            buffered_count: guard.records.len(),
            capacity: guard.capacity,
            total_captured: guard.total_captured,
            dropped_count: guard.dropped_count,
            localhost_packets: guard.localhost_packets,
            trusted_hive_packets: guard.trusted_hive_packets,
            external_packets: guard.external_packets,
            privilege_notice: guard.privilege_notice.clone(),
        }
    }

    pub fn push_record(&self, mut record: PacketRecord) {
        if self.paused.load(Ordering::Relaxed) {
            return;
        }
        let Ok(mut guard) = self.inner.write() else {
            return;
        };
        record.seq = guard.next_seq;
        guard.next_seq += 1;
        guard.total_captured += 1;
        match record.privacy_class {
            PrivacyClass::Localhost => guard.localhost_packets += 1,
            PrivacyClass::TrustedHive => guard.trusted_hive_packets += 1,
            PrivacyClass::External => guard.external_packets += 1,
        }
        if guard.records.len() >= guard.capacity {
            guard.records.pop_front();
            guard.dropped_count += 1;
        }
        guard.records.push_back(record);
    }

    /// Fetches buffered packets incrementally after `since_seq`, up to `limit`.
    /// When `since_seq` is `None`, returns the most recent `limit` packets in chronological order.
    pub fn fetch_batch(&self, since_seq: Option<u64>, limit: usize) -> PacketBatchResponse {
        let paused = self.is_paused();
        let guard = self.inner.read().expect("packet ring lock poisoned");
        let status = Self::build_status(&guard, paused);
        let max_items = limit.clamp(1, guard.capacity.max(1));

        let packets: Vec<PacketRecord> = match since_seq {
            Some(cursor) => {
                // Binary search by monotonic seq inside VecDeque
                let idx = guard.records.partition_point(|r| r.seq <= cursor);
                guard
                    .records
                    .iter()
                    .skip(idx)
                    .take(max_items)
                    .cloned()
                    .collect()
            }
            None => {
                let len = guard.records.len();
                let skip = len.saturating_sub(max_items);
                guard.records.iter().skip(skip).cloned().collect()
            }
        };

        PacketBatchResponse { status, packets }
    }

    /// Passive RAM-only intrusion & unauthorized-access anomaly analyzer.
    /// Surfaces live alerts into the Security Alerts (`FindingsPanel`) tab without writing logs to disk:
    /// 1. Inbound port-scan bursts (remote host probing >= 8 distinct local ports).
    /// 2. Repeated inbound probes to sensitive service ports (SSH/RDP/DB/Docker/Nefertiti).
    /// 3. Unexpected external network traffic from Nefertiti while running in Offline Mode.
    pub fn detect_passive_anomalies(
        &self,
        latest_net: Option<&NetworkSnapshot>,
        local_only_mode: bool,
    ) -> Vec<LocalFinding> {
        const SENSITIVE_PORTS: &[u16] = &[22, 23, 2375, 3306, 3389, 5432, 6379, 27017, 42617];
        const PORT_SCAN_DISTINCT_THRESHOLD: usize = 8;
        const SENSITIVE_PROBE_COUNT_THRESHOLD: usize = 5;

        let mut findings: Vec<LocalFinding> = Vec::new();
        let now_iso = Utc::now().to_rfc3339();

        let mut inbound_ports_by_ip: HashMap<String, HashSet<u16>> = HashMap::new();
        let mut sensitive_hits: HashMap<(String, u16), usize> = HashMap::new();
        let mut offline_nefertiti_dests: HashMap<String, usize> = HashMap::new();

        if let Ok(guard) = self.inner.read() {
            // Analyze the most recent 5,000 packets in RAM
            let start = guard.records.len().saturating_sub(5_000);
            for rec in guard.records.iter().skip(start) {
                // 1 & 2: Inbound non-loopback traffic anomalies
                if matches!(rec.direction, PacketDirection::Inbound)
                    && !is_loopback_or_unspecified(&rec.src_ip)
                {
                    if let Some(dst_port) = rec.dst_port {
                        inbound_ports_by_ip
                            .entry(rec.src_ip.clone())
                            .or_default()
                            .insert(dst_port);

                        if SENSITIVE_PORTS.contains(&dst_port) {
                            *sensitive_hits
                                .entry((rec.src_ip.clone(), dst_port))
                                .or_insert(0) += 1;
                        }
                    }
                }

                // 3: Unexpected external Nefertiti traffic in Offline Mode
                if local_only_mode
                    && rec.is_nefertiti_process
                    && matches!(rec.privacy_class, PrivacyClass::External)
                {
                    let target = match rec.dst_port {
                        Some(p) => format!("{}:{}", rec.dst_ip, p),
                        None => rec.dst_ip.clone(),
                    };
                    *offline_nefertiti_dests.entry(target).or_insert(0) += 1;
                }
            }
        }

        // Also inspect latest OS socket snapshot for offline-mode external connections
        if local_only_mode {
            if let Some(net) = latest_net {
                for c in &net.connections {
                    if c.is_nefertiti_process && matches!(c.privacy_class, PrivacyClass::External) {
                        let target = format!("{}:{}", c.remote_addr, c.remote_port);
                        *offline_nefertiti_dests.entry(target).or_insert(0) += 1;
                    }
                }
            }
        }

        let mut scan_ips: Vec<(String, usize)> = inbound_ports_by_ip
            .into_iter()
            .filter(|(_, ports)| ports.len() >= PORT_SCAN_DISTINCT_THRESHOLD)
            .map(|(ip, ports)| (ip, ports.len()))
            .collect();
        scan_ips.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        for (src_ip, port_count) in scan_ips.into_iter().take(10) {
            findings.push(LocalFinding {
                id: format!("passive-portscan-{}", src_ip),
                severity: "HIGH".to_string(),
                category: "network-intrusion".to_string(),
                title: format!("Passive Intrusion Alert: Port Scan From {}", src_ip),
                description: format!(
                    "Passive network monitor detected {} distinct destination ports probed by remote host {} in recent traffic.",
                    port_count, src_ip
                ),
                target: src_ip.clone(),
                recommendation: "Verify your host firewall rules and consider blocking this remote IP if unrecognized.".to_string(),
                source: "passive-monitor".to_string(),
                status: "open".to_string(),
                detected_at: now_iso.clone(),
                remediation_report: None,
            });
        }

        let mut sens_list: Vec<((String, u16), usize)> = sensitive_hits
            .into_iter()
            .filter(|(_, count)| *count >= SENSITIVE_PROBE_COUNT_THRESHOLD)
            .collect();
        sens_list.sort_by(|a, b| b.1.cmp(&a.1));

        for ((src_ip, port), count) in sens_list.into_iter().take(10) {
            findings.push(LocalFinding {
                id: format!("passive-sensitive-probe-{}-{}", src_ip, port),
                severity: "HIGH".to_string(),
                category: "unauthorized-access".to_string(),
                title: format!("Repeated Inbound Access Probes on Port {} ({})", port, src_ip),
                description: format!(
                    "Passive monitor observed {} inbound packets from {} targeting sensitive local port {}.",
                    count, src_ip, port
                ),
                target: format!("{}:{}", src_ip, port),
                recommendation: "Ensure strong authentication/key-only access and restrict inbound ingress to trusted IPs.".to_string(),
                source: "passive-monitor".to_string(),
                status: "open".to_string(),
                detected_at: now_iso.clone(),
                remediation_report: None,
            });
        }

        for (target, count) in offline_nefertiti_dests.into_iter().take(10) {
            findings.push(LocalFinding {
                id: format!("passive-offline-leak-{}", target),
                severity: "HIGH".to_string(),
                category: "unauthorized-access".to_string(),
                title: format!("Unexpected External Traffic in Offline Mode ({})", target),
                description: format!(
                    "Nefertiti is in Offline Mode, yet {} external packet(s)/connection(s) were observed targeting {}.",
                    count, target
                ),
                target,
                recommendation: "Inspect the Network Monitor tab to confirm whether Web Research or a Cloud Plan was intentionally enabled.".to_string(),
                source: "passive-monitor".to_string(),
                status: "open".to_string(),
                detected_at: now_iso.clone(),
                remediation_report: None,
            });
        }

        findings
    }

    pub fn export_json(&self) -> Result<String, String> {
        let paused = self.is_paused();
        let guard = self.inner.read().map_err(|_| "Ring buffer lock poisoned".to_string())?;
        let payload = serde_json::json!({
            "schema": "nefertiti-packet-audit/v1",
            "exported_at": Utc::now().to_rfc3339(),
            "status": Self::build_status(&guard, paused),
            "packets": guard.records,
        });
        serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("Failed to serialize packet audit JSON: {}", e))
    }

    pub fn export_csv(&self) -> String {
        let guard = self.inner.read().expect("packet ring lock poisoned");
        let mut out = String::with_capacity(guard.records.len().saturating_mul(120) + 160);
        out.push_str(
            "seq,timestamp,interface,direction,privacy_class,protocol,src_ip,src_port,dst_ip,dst_port,length,flags,process_name,pid,is_nefertiti,info\n",
        );
        for r in &guard.records {
            let dir = match r.direction {
                PacketDirection::Inbound => "INBOUND",
                PacketDirection::Outbound => "OUTBOUND",
                PacketDirection::Loopback => "LOOPBACK",
                PacketDirection::Unknown => "UNKNOWN",
            };
            let priv_cls = match r.privacy_class {
                PrivacyClass::Localhost => "LOCALHOST",
                PrivacyClass::TrustedHive => "TRUSTED_HIVE",
                PrivacyClass::External => "EXTERNAL",
            };
            let src_port = r.src_port.map(|p| p.to_string()).unwrap_or_default();
            let dst_port = r.dst_port.map(|p| p.to_string()).unwrap_or_default();
            let proc_name = r.process_name.as_deref().unwrap_or("");
            let pid = r.pid.map(|p| p.to_string()).unwrap_or_default();
            out.push_str(&format!(
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                r.seq,
                csv_escape(&r.timestamp),
                csv_escape(&r.interface),
                dir,
                priv_cls,
                csv_escape(&r.protocol),
                csv_escape(&r.src_ip),
                src_port,
                csv_escape(&r.dst_ip),
                dst_port,
                r.length,
                csv_escape(&r.flags),
                csv_escape(proc_name),
                pid,
                r.is_nefertiti_process,
                csv_escape(&r.info),
            ));
        }
        out
    }

    /// Feeds observed OS socket transitions when running in `SocketFallback` mode.
    fn record_socket_fallback_snapshot(&self, snap: &NetworkSnapshot) {
        if self.paused.load(Ordering::Relaxed) {
            return;
        }
        let is_fallback = {
            let Ok(guard) = self.inner.read() else {
                return;
            };
            guard.mode == CaptureMode::SocketFallback
        };
        if !is_fallback {
            return;
        }

        let mut new_records = Vec::new();
        {
            let Ok(mut guard) = self.inner.write() else {
                return;
            };
            if guard.mode != CaptureMode::SocketFallback {
                return;
            }
            let ts = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
            let mut active_keys = HashSet::with_capacity(snap.connections.len());
            for c in &snap.connections {
                let key = format!(
                    "{}|{}:{}|{}:{}|{}|{:?}",
                    c.protocol,
                    c.local_addr,
                    c.local_port,
                    c.remote_addr,
                    c.remote_port,
                    c.state,
                    c.pid
                );
                active_keys.insert(key.clone());
                if guard.fallback_seen.contains(&key) {
                    continue;
                }
                let direction = if c.privacy_class == PrivacyClass::Localhost {
                    PacketDirection::Loopback
                } else if c.state == "LISTEN" {
                    PacketDirection::Inbound
                } else {
                    PacketDirection::Outbound
                };
                new_records.push(PacketRecord {
                    seq: 0,
                    timestamp: ts.clone(),
                    interface: if cfg!(windows) {
                        "win-iphlpapi".to_string()
                    } else {
                        "proc-net".to_string()
                    },
                    direction,
                    protocol: c.protocol.to_ascii_uppercase(),
                    src_ip: c.local_addr.clone(),
                    src_port: Some(c.local_port),
                    dst_ip: c.remote_addr.clone(),
                    dst_port: Some(c.remote_port),
                    length: 0,
                    flags: c.state.clone(),
                    info: format!(
                        "Socket {} {}:{} -> {}:{} ({})",
                        c.protocol.to_ascii_uppercase(),
                        c.local_addr,
                        c.local_port,
                        c.remote_addr,
                        c.remote_port,
                        c.process_name
                    ),
                    process_name: Some(c.process_name.clone()),
                    pid: c.pid,
                    is_nefertiti_process: c.is_nefertiti_process,
                    privacy_class: c.privacy_class.clone(),
                });
            }
            guard.fallback_seen = active_keys;
        }

        for rec in new_records {
            self.push_record(rec);
        }
    }

    /// Starts the native background packet capture thread (Linux `AF_PACKET` `SOCK_RAW`).
    pub fn start_background_capture(self: &Arc<Self>) {
        let engine = Arc::clone(self);

        #[cfg(target_os = "linux")]
        {
            let _ = std::thread::Builder::new()
                .name("nefertiti-pktcap".to_string())
                .spawn(move || {
                    run_linux_raw_capture(engine);
                });
        }

        #[cfg(target_os = "windows")]
        {
            let _ = std::thread::Builder::new()
                .name("nefertiti-win-pktcap".to_string())
                .spawn(move || {
                    run_windows_raw_capture(engine);
                });
        }

        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            if let Ok(mut guard) = engine.inner.write() {
                guard.mode = CaptureMode::SocketFallback;
                guard.running = true;
                guard.privilege_notice = Some(
                    "Using OS socket event monitor on this platform."
                        .to_string(),
                );
            }
        }
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn classify_packet_privacy(
    src_ip: &str,
    dst_ip: &str,
    trusted_hosts: &[String],
) -> PrivacyClass {
    let src_local = is_loopback_or_unspecified(src_ip);
    let dst_local = is_loopback_or_unspecified(dst_ip);
    if src_local && dst_local {
        return PrivacyClass::Localhost;
    }

    let mut non_local_ips = Vec::with_capacity(2);
    if !src_local {
        non_local_ips.push(src_ip.trim());
    }
    if !dst_local {
        non_local_ips.push(dst_ip.trim());
    }

    if !non_local_ips.is_empty()
        && non_local_ips.iter().all(|ip| is_trusted_host(ip, trusted_hosts))
    {
        return PrivacyClass::TrustedHive;
    }

    PrivacyClass::External
}

fn is_trusted_host(ip: &str, trusted_hosts: &[String]) -> bool {
    for allowed in trusted_hosts {
        let pat = allowed.trim();
        if pat.is_empty() {
            continue;
        }
        if ip == pat || ip.starts_with(pat) {
            return true;
        }
    }
    false
}

/// Parses a raw Ethernet II frame (with optional 802.1Q VLAN tags) into an auditable `PacketRecord`.
pub fn parse_ethernet_frame(
    frame: &[u8],
    interface: &str,
    direction: PacketDirection,
    trusted_hosts: &[String],
    proc_index: Option<&EndpointProcessIndex>,
) -> Option<PacketRecord> {
    if frame.len() < 14 {
        return None;
    }

    let mut offset = 12usize;
    let mut ethertype = u16::from_be_bytes([frame[offset], frame[offset + 1]]);
    offset += 2;

    // Unwrap up to 2 VLAN tags (802.1Q / 802.1ad)
    for _ in 0..2 {
        if ethertype == 0x8100 || ethertype == 0x88A8 {
            if frame.len() < offset + 4 {
                return None;
            }
            ethertype = u16::from_be_bytes([frame[offset + 2], frame[offset + 3]]);
            offset += 4;
        } else {
            break;
        }
    }

    let payload = &frame[offset..];
    let ts = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);

    match ethertype {
        0x0800 => parse_ipv4_packet(
            payload,
            frame.len(),
            interface,
            direction,
            trusted_hosts,
            proc_index,
            ts,
        ),
        0x86DD => parse_ipv6_packet(
            payload,
            frame.len(),
            interface,
            direction,
            trusted_hosts,
            proc_index,
            ts,
        ),
        0x0806 => parse_arp_packet(payload, frame.len(), interface, direction, trusted_hosts, ts),
        _ => None,
    }
}

fn parse_arp_packet(
    payload: &[u8],
    frame_len: usize,
    interface: &str,
    direction: PacketDirection,
    trusted_hosts: &[String],
    timestamp: String,
) -> Option<PacketRecord> {
    if payload.len() < 28 {
        return None;
    }
    let op = u16::from_be_bytes([payload[6], payload[7]]);
    let src_ip = Ipv4Addr::new(payload[14], payload[15], payload[16], payload[17]).to_string();
    let dst_ip = Ipv4Addr::new(payload[24], payload[25], payload[26], payload[27]).to_string();
    let (flags, info) = match op {
        1 => (
            "REQ".to_string(),
            format!("ARP Who has {}? Tell {}", dst_ip, src_ip),
        ),
        2 => (
            "REPLY".to_string(),
            format!("ARP {} is-at sender ({})", src_ip, dst_ip),
        ),
        other => (format!("OP={}", other), format!("ARP op={} {} -> {}", other, src_ip, dst_ip)),
    };
    let privacy_class = classify_packet_privacy(&src_ip, &dst_ip, trusted_hosts);
    Some(PacketRecord {
        seq: 0,
        timestamp,
        interface: interface.to_string(),
        direction,
        protocol: "ARP".to_string(),
        src_ip,
        src_port: None,
        dst_ip,
        dst_port: None,
        length: frame_len,
        flags,
        info,
        process_name: None,
        pid: None,
        is_nefertiti_process: false,
        privacy_class,
    })
}

fn parse_ipv4_packet(
    pkt: &[u8],
    frame_len: usize,
    interface: &str,
    direction: PacketDirection,
    trusted_hosts: &[String],
    proc_index: Option<&EndpointProcessIndex>,
    timestamp: String,
) -> Option<PacketRecord> {
    if pkt.len() < 20 {
        return None;
    }
    let version = pkt[0] >> 4;
    if version != 4 {
        return None;
    }
    let ihl = ((pkt[0] & 0x0F) as usize) * 4;
    if ihl < 20 || pkt.len() < ihl {
        return None;
    }
    let total_len = u16::from_be_bytes([pkt[2], pkt[3]]) as usize;
    let end = total_len.min(pkt.len()).max(ihl);
    let proto = pkt[9];
    let src_ip = Ipv4Addr::new(pkt[12], pkt[13], pkt[14], pkt[15]).to_string();
    let dst_ip = Ipv4Addr::new(pkt[16], pkt[17], pkt[18], pkt[19]).to_string();
    let l4 = &pkt[ihl..end];

    build_l4_record(
        proto,
        src_ip,
        dst_ip,
        l4,
        frame_len,
        interface,
        direction,
        trusted_hosts,
        proc_index,
        timestamp,
    )
}

fn parse_ipv6_packet(
    pkt: &[u8],
    frame_len: usize,
    interface: &str,
    direction: PacketDirection,
    trusted_hosts: &[String],
    proc_index: Option<&EndpointProcessIndex>,
    timestamp: String,
) -> Option<PacketRecord> {
    if pkt.len() < 40 {
        return None;
    }
    let version = pkt[0] >> 4;
    if version != 6 {
        return None;
    }
    let payload_len = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let next_hdr = pkt[6];
    let src_bytes: [u8; 16] = pkt[8..24].try_into().ok()?;
    let dst_bytes: [u8; 16] = pkt[24..40].try_into().ok()?;
    let src_ip = Ipv6Addr::from(src_bytes).to_string();
    let dst_ip = Ipv6Addr::from(dst_bytes).to_string();
    let end = (40 + payload_len).min(pkt.len());
    let l4 = &pkt[40..end];

    build_l4_record(
        next_hdr,
        src_ip,
        dst_ip,
        l4,
        frame_len,
        interface,
        direction,
        trusted_hosts,
        proc_index,
        timestamp,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_l4_record(
    proto_num: u8,
    src_ip: String,
    dst_ip: String,
    l4: &[u8],
    frame_len: usize,
    interface: &str,
    direction: PacketDirection,
    trusted_hosts: &[String],
    proc_index: Option<&EndpointProcessIndex>,
    timestamp: String,
) -> Option<PacketRecord> {
    let mut protocol: String;
    let mut src_port: Option<u16> = None;
    let mut dst_port: Option<u16> = None;
    let flags: String;
    let info: String;

    match proto_num {
        6 => {
            // TCP
            if l4.len() < 20 {
                return None;
            }
            let sp = u16::from_be_bytes([l4[0], l4[1]]);
            let dp = u16::from_be_bytes([l4[2], l4[3]]);
            let data_offset = ((l4[12] >> 4) as usize) * 4;
            let f = l4[13];
            src_port = Some(sp);
            dst_port = Some(dp);
            flags = format_tcp_flags(f);
            protocol = "TCP".to_string();

            let tcp_payload = if data_offset >= 20 && data_offset <= l4.len() {
                &l4[data_offset..]
            } else {
                &[]
            };

            if let Some(sni) = extract_tls_sni(tcp_payload) {
                protocol = "TLS".to_string();
                info = format!("TLS ClientHello SNI={} ({} -> {})", sni, sp, dp);
            } else if let Some(http_line) = extract_http_request_line(tcp_payload) {
                protocol = "HTTP".to_string();
                info = format!("HTTP {} ({} -> {})", http_line, sp, dp);
            } else {
                info = format!(
                    "TCP {} -> {} [{}] payload={}B",
                    sp,
                    dp,
                    if flags.is_empty() { "-" } else { &flags },
                    tcp_payload.len()
                );
            }
        }
        17 => {
            // UDP
            if l4.len() < 8 {
                return None;
            }
            let sp = u16::from_be_bytes([l4[0], l4[1]]);
            let dp = u16::from_be_bytes([l4[2], l4[3]]);
            src_port = Some(sp);
            dst_port = Some(dp);
            let udp_payload = &l4[8..];
            flags = String::new();

            if sp == 53 || dp == 53 || sp == 5353 || dp == 5353 {
                if let Some((is_response, qname)) = parse_dns_question(udp_payload) {
                    protocol = "DNS".to_string();
                    info = format!(
                        "DNS {} {}",
                        if is_response { "Response" } else { "Query" },
                        qname
                    );
                } else {
                    protocol = "DNS".to_string();
                    info = format!("DNS {} -> {} len={}B", sp, dp, udp_payload.len());
                }
            } else {
                protocol = "UDP".to_string();
                info = format!("UDP {} -> {} len={}B", sp, dp, udp_payload.len());
            }
        }
        1 => {
            // ICMPv4
            protocol = "ICMP".to_string();
            let (icmp_type, icmp_code) = if l4.len() >= 2 { (l4[0], l4[1]) } else { (255, 0) };
            flags = format!("T{}/C{}", icmp_type, icmp_code);
            let desc = match icmp_type {
                0 => "Echo Reply",
                3 => "Destination Unreachable",
                8 => "Echo Request",
                11 => "Time Exceeded",
                _ => "ICMP Message",
            };
            info = format!("ICMP {} (type={}, code={})", desc, icmp_type, icmp_code);
        }
        58 => {
            // ICMPv6
            protocol = "ICMPv6".to_string();
            let (icmp_type, icmp_code) = if l4.len() >= 2 { (l4[0], l4[1]) } else { (255, 0) };
            flags = format!("T{}/C{}", icmp_type, icmp_code);
            let desc = match icmp_type {
                128 => "Echo Request",
                129 => "Echo Reply",
                133 => "Router Solicitation",
                134 => "Router Advertisement",
                135 => "Neighbor Solicitation",
                136 => "Neighbor Advertisement",
                _ => "ICMPv6 Message",
            };
            info = format!("ICMPv6 {} (type={}, code={})", desc, icmp_type, icmp_code);
        }
        other => {
            protocol = format!("IP/{}", other);
            flags = String::new();
            info = format!("IP protocol {} len={}B", other, l4.len());
        }
    }

    let privacy_class = classify_packet_privacy(&src_ip, &dst_ip, trusted_hosts);
    let effective_direction = if privacy_class == PrivacyClass::Localhost {
        PacketDirection::Loopback
    } else {
        direction
    };

    let (pid, process_name, is_nefertiti_process) = match proc_index
        .and_then(|idx| idx.lookup(&src_ip, src_port, &dst_ip, dst_port))
    {
        Some(h) => (h.pid, Some(h.process_name), h.is_nefertiti_process),
        None => (None, None, false),
    };

    Some(PacketRecord {
        seq: 0,
        timestamp,
        interface: interface.to_string(),
        direction: effective_direction,
        protocol,
        src_ip,
        src_port,
        dst_ip,
        dst_port,
        length: frame_len,
        flags,
        info,
        process_name,
        pid,
        is_nefertiti_process,
        privacy_class,
    })
}

fn format_tcp_flags(bits: u8) -> String {
    let mut parts = Vec::with_capacity(4);
    if bits & 0x02 != 0 {
        parts.push("SYN");
    }
    if bits & 0x10 != 0 {
        parts.push("ACK");
    }
    if bits & 0x08 != 0 {
        parts.push("PSH");
    }
    if bits & 0x01 != 0 {
        parts.push("FIN");
    }
    if bits & 0x04 != 0 {
        parts.push("RST");
    }
    if bits & 0x20 != 0 {
        parts.push("URG");
    }
    parts.join(",")
}

/// Safely extracts the Server Name Indication (SNI) hostname from a TLS ClientHello payload.
pub fn extract_tls_sni(payload: &[u8]) -> Option<String> {
    // TLS record header (5) + Handshake header (4) + ClientHello fixed fields (34)
    if payload.len() < 43 {
        return None;
    }
    if payload[0] != 0x16 || payload[1] != 0x03 || payload[5] != 0x01 {
        return None;
    }
    let mut pos = 5 + 4 + 2 + 32; // Skip record hdr, handshake hdr, version, random
    if pos >= payload.len() {
        return None;
    }
    // Session ID
    let session_len = payload[pos] as usize;
    pos += 1 + session_len;
    if pos + 2 > payload.len() {
        return None;
    }
    // Cipher Suites
    let cipher_len = u16::from_be_bytes([payload[pos], payload[pos + 1]]) as usize;
    pos += 2 + cipher_len;
    if pos + 1 > payload.len() {
        return None;
    }
    // Compression Methods
    let comp_len = payload[pos] as usize;
    pos += 1 + comp_len;
    if pos + 2 > payload.len() {
        return None;
    }
    // Extensions length
    let ext_total_len = u16::from_be_bytes([payload[pos], payload[pos + 1]]) as usize;
    pos += 2;
    let ext_end = (pos + ext_total_len).min(payload.len());

    while pos + 4 <= ext_end {
        let ext_type = u16::from_be_bytes([payload[pos], payload[pos + 1]]);
        let ext_len = u16::from_be_bytes([payload[pos + 2], payload[pos + 3]]) as usize;
        pos += 4;
        if pos + ext_len > ext_end {
            break;
        }
        if ext_type == 0x0000 && ext_len >= 5 {
            // SNI extension: list_len (2) + name_type (1, 0x00=host_name) + name_len (2) + name
            let name_type = payload[pos + 2];
            let name_len = u16::from_be_bytes([payload[pos + 3], payload[pos + 4]]) as usize;
            if name_type == 0x00 && 5 + name_len <= ext_len {
                let raw = &payload[pos + 5..pos + 5 + name_len];
                if let Ok(host) = std::str::from_utf8(raw) {
                    if !host.is_empty() && host.len() <= 253 {
                        return Some(host.to_string());
                    }
                }
            }
        }
        pos += ext_len;
    }
    None
}

/// Extracts only the HTTP/1.x request line (method + target), excluding headers and body.
fn extract_http_request_line(payload: &[u8]) -> Option<String> {
    const METHODS: &[&[u8]] = &[b"GET ", b"POST ", b"PUT ", b"DELETE ", b"PATCH ", b"HEAD ", b"CONNECT "];
    if !METHODS.iter().any(|m| payload.starts_with(m)) {
        return None;
    }
    let line_end = payload
        .iter()
        .position(|&b| b == b'\r' || b == b'\n')
        .unwrap_or(payload.len())
        .min(96);
    let line = std::str::from_utf8(&payload[..line_end]).ok()?.trim();
    if line.is_empty() {
        return None;
    }
    Some(line.to_string())
}

/// Safely decodes the first question domain name (QNAME) from a DNS UDP message.
pub fn parse_dns_question(payload: &[u8]) -> Option<(bool, String)> {
    if payload.len() < 13 {
        return None;
    }
    let flags = u16::from_be_bytes([payload[2], payload[3]]);
    let is_response = (flags & 0x8000) != 0;
    let qdcount = u16::from_be_bytes([payload[4], payload[5]]);
    if qdcount == 0 {
        return None;
    }

    let mut pos = 12usize;
    let mut labels = Vec::new();
    let mut steps = 0usize;
    while pos < payload.len() && steps < 64 {
        steps += 1;
        let len = payload[pos] as usize;
        if len == 0 {
            break;
        }
        // Compression pointer in QNAME (rare, bail safely)
        if (len & 0xC0) == 0xC0 {
            break;
        }
        pos += 1;
        if pos + len > payload.len() {
            return None;
        }
        let label = std::str::from_utf8(&payload[pos..pos + len]).ok()?;
        labels.push(label);
        pos += len;
    }
    if labels.is_empty() {
        return None;
    }
    Some((is_response, labels.join(".")))
}

#[cfg(target_os = "linux")]
fn run_linux_raw_capture(engine: Arc<PacketCaptureEngine>) {
    use std::ffi::CStr;
    use std::mem::{size_of, zeroed};

    let proto = (libc::ETH_P_ALL as u16).to_be() as libc::c_int;
    let fd = unsafe { libc::socket(libc::AF_PACKET, libc::SOCK_RAW, proto) };
    if fd < 0 {
        let err = std::io::Error::last_os_error();
        let exe_hint = std::env::current_exe()
            .ok()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "/usr/bin/nefertiti-hive-manager".to_string());
        if let Ok(mut guard) = engine.inner.write() {
            guard.mode = CaptureMode::SocketFallback;
            guard.running = true;
            guard.privilege_notice = Some(format!(
                "Socket-event fallback active ({}). For full raw packet capture without root, run: sudo setcap cap_net_raw,cap_net_admin=eip \"{}\"",
                err, exe_hint
            ));
        }
        return;
    }

    // Configure receive timeout (250ms) and a 4 MiB kernel receive buffer for burst resilience.
    unsafe {
        let tv = libc::timeval {
            tv_sec: 0,
            tv_usec: 250_000,
        };
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            &tv as *const _ as *const libc::c_void,
            size_of::<libc::timeval>() as libc::socklen_t,
        );
        let rcvbuf: libc::c_int = 4 * 1024 * 1024;
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            &rcvbuf as *const _ as *const libc::c_void,
            size_of::<libc::c_int>() as libc::socklen_t,
        );
    }

    if let Ok(mut guard) = engine.inner.write() {
        guard.mode = CaptureMode::RawPacket;
        guard.running = true;
        guard.privilege_notice = None;
    }

    let mut buf = vec![0u8; 65536];
    let mut iface_cache: HashMap<i32, String> = HashMap::new();

    loop {
        let mut addr: libc::sockaddr_ll = unsafe { zeroed() };
        let mut addr_len = size_of::<libc::sockaddr_ll>() as libc::socklen_t;

        let n = unsafe {
            libc::recvfrom(
                fd,
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
                0,
                &mut addr as *mut libc::sockaddr_ll as *mut libc::sockaddr,
                &mut addr_len,
            )
        };

        if n < 0 {
            let err = std::io::Error::last_os_error();
            let kind = err.kind();
            if kind == std::io::ErrorKind::WouldBlock
                || kind == std::io::ErrorKind::TimedOut
                || kind == std::io::ErrorKind::Interrupted
            {
                continue;
            }
            // Unexpected socket error; retry briefly
            std::thread::sleep(std::time::Duration::from_millis(50));
            continue;
        }

        if n == 0 || engine.is_paused() {
            continue;
        }

        let ifindex = addr.sll_ifindex;
        let iface = iface_cache
            .entry(ifindex)
            .or_insert_with(|| resolve_ifname(ifindex))
            .clone();

        // Linux delivers loopback frames twice on AF_PACKET (OUTGOING + HOST); keep once.
        if iface == "lo" && addr.sll_pkttype == libc::PACKET_OUTGOING {
            continue;
        }

        let direction = if iface == "lo" {
            PacketDirection::Loopback
        } else {
            match addr.sll_pkttype {
                libc::PACKET_OUTGOING => PacketDirection::Outbound,
                libc::PACKET_HOST | libc::PACKET_BROADCAST | libc::PACKET_MULTICAST => {
                    PacketDirection::Inbound
                }
                _ => PacketDirection::Unknown,
            }
        };

        let trusted = engine
            .trusted_hosts
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();

        let record = {
            let proc_guard = engine.proc_index.try_read().ok();
            parse_ethernet_frame(
                &buf[..n as usize],
                &iface,
                direction,
                &trusted,
                proc_guard.as_deref(),
            )
        };

        if let Some(rec) = record {
            engine.push_record(rec);
        }
    }

    fn resolve_ifname(ifindex: i32) -> String {
        if ifindex <= 0 {
            return "any".to_string();
        }
        let mut name_buf = [0i8; libc::IF_NAMESIZE];
        let ptr = unsafe { libc::if_indextoname(ifindex as libc::c_uint, name_buf.as_mut_ptr()) };
        if ptr.is_null() {
            return format!("if{}", ifindex);
        }
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(target_os = "windows")]
fn run_windows_raw_capture(engine: Arc<PacketCaptureEngine>) {
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetIpAddrTable, MIB_IPADDRROW_XP, MIB_IPADDRTABLE,
    };
    use windows_sys::Win32::Networking::WinSock::{
        bind, closesocket, recv, setsockopt, socket, WSAGetLastError, WSAIoctl, WSAStartup,
        AF_INET, INVALID_SOCKET, IPPROTO_IP, RCVALL_ON, SIO_RCVALL, SOCKADDR, SOCKADDR_IN,
        SOCKET_ERROR, SOCK_RAW, SOL_SOCKET, SO_RCVTIMEO, WSADATA,
    };

    let mut wsa: WSADATA = unsafe { std::mem::zeroed() };
    let wsa_rc = unsafe { WSAStartup(0x0202, &mut wsa) };
    if wsa_rc != 0 {
        if let Ok(mut guard) = engine.inner.write() {
            guard.mode = CaptureMode::SocketFallback;
            guard.running = true;
            guard.privilege_notice = Some(
                "Showing live Windows OS socket connections (Winsock initialization unavailable)."
                    .to_string(),
            );
        }
        return;
    }

    // Enumerate active non-loopback IPv4 adapter addresses via GetIpAddrTable
    let mut local_ips: Vec<Ipv4Addr> = Vec::new();
    let mut size: u32 = 0;
    let mut buf: Vec<u8> = Vec::new();
    for _ in 0..4 {
        let ptr = if buf.is_empty() {
            std::ptr::null_mut()
        } else {
            buf.as_mut_ptr() as *mut MIB_IPADDRTABLE
        };
        let rc = unsafe { GetIpAddrTable(ptr, &mut size, 0) };
        if rc == NO_ERROR {
            break;
        }
        if rc == ERROR_INSUFFICIENT_BUFFER && size > 0 {
            buf.resize(size as usize + 64, 0);
        } else {
            break;
        }
    }
    if buf.len() >= std::mem::size_of::<MIB_IPADDRTABLE>() {
        unsafe {
            let table = &*(buf.as_ptr() as *const MIB_IPADDRTABLE);
            let count = table.dwNumEntries as usize;
            let rows_ptr = table.table.as_ptr();
            let max_rows = (buf.len().saturating_sub(4)) / std::mem::size_of::<MIB_IPADDRROW_XP>();
            for i in 0..count.min(max_rows) {
                let row = &*rows_ptr.add(i);
                let ip = Ipv4Addr::from(row.dwAddr.to_ne_bytes());
                if !ip.is_unspecified() && !ip.is_loopback() && !local_ips.contains(&ip) {
                    local_ips.push(ip);
                }
            }
        }
    }

    let mut opened_sockets: Vec<(usize, Ipv4Addr)> = Vec::new();
    let mut last_err: i32 = 0;

    for ip in local_ips {
        unsafe {
            let sock = socket(AF_INET as i32, SOCK_RAW, IPPROTO_IP);
            if sock == INVALID_SOCKET {
                last_err = WSAGetLastError();
                continue;
            }

            let mut addr: SOCKADDR_IN = std::mem::zeroed();
            addr.sin_family = AF_INET;
            addr.sin_port = 0;
            addr.sin_addr.S_un.S_addr = u32::from_ne_bytes(ip.octets());

            if bind(
                sock,
                &addr as *const SOCKADDR_IN as *const SOCKADDR,
                std::mem::size_of::<SOCKADDR_IN>() as i32,
            ) == SOCKET_ERROR
            {
                last_err = WSAGetLastError();
                closesocket(sock);
                continue;
            }

            let mut flag: u32 = RCVALL_ON as u32;
            let mut bytes_ret: u32 = 0;
            if WSAIoctl(
                sock,
                SIO_RCVALL,
                &mut flag as *mut u32 as *mut core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
                std::ptr::null_mut(),
                0,
                &mut bytes_ret,
                std::ptr::null_mut(),
                None,
            ) == SOCKET_ERROR
            {
                last_err = WSAGetLastError();
                closesocket(sock);
                continue;
            }

            let timeout_ms: u32 = 500;
            let _ = setsockopt(
                sock,
                SOL_SOCKET,
                SO_RCVTIMEO,
                &timeout_ms as *const u32 as *const u8,
                std::mem::size_of::<u32>() as i32,
            );

            opened_sockets.push((sock, ip));
        }
    }

    if opened_sockets.is_empty() {
        if let Ok(mut guard) = engine.inner.write() {
            guard.mode = CaptureMode::SocketFallback;
            guard.running = true;
            guard.privilege_notice = Some(if last_err == 10013 {
                "Showing live Windows OS socket connections. Right-click and Run as Administrator for full packet-level capture."
                    .to_string()
            } else {
                "Showing live Windows OS socket connections (run as Administrator to enable raw IP packet capture)."
                    .to_string()
            });
        }
        return;
    }

    if let Ok(mut guard) = engine.inner.write() {
        guard.mode = CaptureMode::RawPacket;
        guard.running = true;
        guard.privilege_notice = None;
    }

    for (sock, local_ip) in opened_sockets {
        let eng = Arc::clone(&engine);
        let iface_label = format!("win-{}", local_ip);
        let local_ip_str = local_ip.to_string();
        let _ = std::thread::Builder::new()
            .name(format!("nefertiti-win-pkt-{}", local_ip))
            .spawn(move || {
                let mut pkt_buf = vec![0u8; 65_536];
                loop {
                    let n = unsafe {
                        recv(
                            sock,
                            pkt_buf.as_mut_ptr(),
                            pkt_buf.len() as i32,
                            0,
                        )
                    };
                    if n <= 0 {
                        continue;
                    }
                    if eng.is_paused() {
                        continue;
                    }
                    let slice = &pkt_buf[..n as usize];
                    if slice.len() < 20 || (slice[0] >> 4) != 4 {
                        continue;
                    }
                    let src_ip = Ipv4Addr::new(slice[12], slice[13], slice[14], slice[15]).to_string();
                    let direction = if src_ip == local_ip_str {
                        PacketDirection::Outbound
                    } else {
                        PacketDirection::Inbound
                    };
                    let trusted = eng
                        .trusted_hosts
                        .read()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    let ts = Utc::now().to_rfc3339();
                    let record = {
                        let proc_guard = eng.proc_index.try_read().ok();
                        parse_ipv4_packet(
                            slice,
                            slice.len(),
                            &iface_label,
                            direction,
                            &trusted,
                            proc_guard.as_deref(),
                            ts,
                        )
                    };
                    if let Some(rec) = record {
                        eng.push_record(rec);
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_eth_ipv4(proto: u8, src: [u8; 4], dst: [u8; 4], l4: &[u8]) -> Vec<u8> {
        let mut frame = Vec::new();
        // Ethernet header (dst MAC, src MAC, EtherType 0x0800)
        frame.extend_from_slice(&[0u8; 12]);
        frame.extend_from_slice(&0x0800u16.to_be_bytes());
        // IPv4 header (20 bytes)
        let total_len = (20 + l4.len()) as u16;
        frame.push(0x45); // v4, IHL=5
        frame.push(0x00);
        frame.extend_from_slice(&total_len.to_be_bytes());
        frame.extend_from_slice(&[0x12, 0x34, 0x40, 0x00]); // id, flags/frag
        frame.push(64); // TTL
        frame.push(proto);
        frame.extend_from_slice(&[0x00, 0x00]); // checksum
        frame.extend_from_slice(&src);
        frame.extend_from_slice(&dst);
        frame.extend_from_slice(l4);
        frame
    }

    #[test]
    fn test_parse_ipv4_tcp_syn_and_privacy_classification() {
        let mut tcp = vec![0u8; 20];
        tcp[0..2].copy_from_slice(&51422u16.to_be_bytes()); // src port
        tcp[2..4].copy_from_slice(&443u16.to_be_bytes()); // dst port
        tcp[12] = 0x50; // data offset = 20 bytes
        tcp[13] = 0x02; // SYN

        let frame = make_eth_ipv4(6, [192, 168, 1, 10], [8, 8, 8, 8], &tcp);
        let rec = parse_ethernet_frame(
            &frame,
            "eth0",
            PacketDirection::Outbound,
            &["198.51.100.10".to_string()],
            None,
        )
        .expect("should parse TCP SYN");

        assert_eq!(rec.protocol, "TCP");
        assert_eq!(rec.src_ip, "192.168.1.10");
        assert_eq!(rec.src_port, Some(51422));
        assert_eq!(rec.dst_ip, "8.8.8.8");
        assert_eq!(rec.dst_port, Some(443));
        assert_eq!(rec.flags, "SYN");
        assert_eq!(rec.privacy_class, PrivacyClass::External);
        assert_eq!(rec.direction, PacketDirection::Outbound);
    }

    #[test]
    fn test_parse_vlan_udp_dns_query() {
        // DNS query for api.openrouter.ai
        let mut dns = vec![
            0xab, 0xcd, // Transaction ID
            0x01, 0x00, // Standard query
            0x00, 0x01, // QDCOUNT = 1
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        dns.push(3);
        dns.extend_from_slice(b"api");
        dns.push(10);
        dns.extend_from_slice(b"openrouter");
        dns.push(2);
        dns.extend_from_slice(b"ai");
        dns.push(0);
        dns.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]); // QTYPE=A, QCLASS=IN

        let mut udp = Vec::new();
        udp.extend_from_slice(&53000u16.to_be_bytes());
        udp.extend_from_slice(&53u16.to_be_bytes());
        udp.extend_from_slice(&((8 + dns.len()) as u16).to_be_bytes());
        udp.extend_from_slice(&[0x00, 0x00]);
        udp.extend_from_slice(&dns);

        let base = make_eth_ipv4(17, [127, 0, 0, 1], [127, 0, 0, 53], &udp);
        // Inject 802.1Q VLAN tag (4 bytes) after MACs
        let mut vlan_frame = Vec::new();
        vlan_frame.extend_from_slice(&base[..12]);
        vlan_frame.extend_from_slice(&[0x81, 0x00, 0x00, 0x64]); // VLAN 100
        vlan_frame.extend_from_slice(&base[12..]);

        let rec = parse_ethernet_frame(
            &vlan_frame,
            "lo",
            PacketDirection::Loopback,
            &[],
            None,
        )
        .expect("should parse VLAN DNS packet");

        assert_eq!(rec.protocol, "DNS");
        assert_eq!(rec.privacy_class, PrivacyClass::Localhost);
        assert!(rec.info.contains("DNS Query api.openrouter.ai"));
    }

    #[test]
    fn test_parse_tls_client_hello_sni() {
        let host = b"nefertitiai.com";
        let sni_ext_len = (2 + 1 + 2 + host.len()) as u16;
        let mut ext = Vec::new();
        ext.extend_from_slice(&0x0000u16.to_be_bytes()); // SNI ext type
        ext.extend_from_slice(&sni_ext_len.to_be_bytes());
        ext.extend_from_slice(&((1 + 2 + host.len()) as u16).to_be_bytes()); // list len
        ext.push(0x00); // host_name
        ext.extend_from_slice(&(host.len() as u16).to_be_bytes());
        ext.extend_from_slice(host);

        let mut ch = Vec::new();
        ch.extend_from_slice(&[0x03, 0x03]); // TLS 1.2
        ch.extend_from_slice(&[0xAA; 32]); // random
        ch.push(0x00); // session_id len
        ch.extend_from_slice(&2u16.to_be_bytes()); // cipher suites len
        ch.extend_from_slice(&[0x13, 0x01]);
        ch.push(1); // compression methods len
        ch.push(0x00);
        ch.extend_from_slice(&(ext.len() as u16).to_be_bytes());
        ch.extend_from_slice(&ext);

        let mut tls = Vec::new();
        tls.extend_from_slice(&[0x16, 0x03, 0x01]);
        tls.extend_from_slice(&((4 + ch.len()) as u16).to_be_bytes());
        tls.push(0x01); // ClientHello
        let ch_len = ch.len();
        tls.extend_from_slice(&[(ch_len >> 16) as u8, (ch_len >> 8) as u8, ch_len as u8]);
        tls.extend_from_slice(&ch);

        let mut tcp = vec![0u8; 20];
        tcp[0..2].copy_from_slice(&55123u16.to_be_bytes());
        tcp[2..4].copy_from_slice(&443u16.to_be_bytes());
        tcp[12] = 0x50;
        tcp[13] = 0x18; // PSH,ACK
        tcp.extend_from_slice(&tls);

        let frame = make_eth_ipv4(6, [10, 0, 0, 5], [198, 51, 100, 10], &tcp);
        let rec = parse_ethernet_frame(
            &frame,
            "tailscale0",
            PacketDirection::Outbound,
            &["10.0.0.5".to_string(), "198.51.100.10".to_string()],
            None,
        )
        .expect("should parse TLS SNI");

        assert_eq!(rec.protocol, "TLS");
        assert!(rec.info.contains("SNI=nefertitiai.com"));
        assert_eq!(rec.privacy_class, PrivacyClass::TrustedHive);
    }

    #[test]
    fn test_ring_buffer_eviction_pause_cursor_and_csv() {
        let engine = PacketCaptureEngine::new(100, vec!["127.0.0.1".to_string()]);
        for i in 0..125u16 {
            engine.push_record(PacketRecord {
                seq: 0,
                timestamp: "2026-12-09T10:00:00.000Z".to_string(),
                interface: "eth0".to_string(),
                direction: PacketDirection::Outbound,
                protocol: "TCP".to_string(),
                src_ip: "127.0.0.1".to_string(),
                src_port: Some(40000 + i),
                dst_ip: "8.8.8.8".to_string(),
                dst_port: Some(443),
                length: 64,
                flags: "SYN,ACK".to_string(),
                info: format!("packet, \"{}\"", i),
                process_name: Some("curl".to_string()),
                pid: Some(1234),
                is_nefertiti_process: false,
                privacy_class: PrivacyClass::External,
            });
        }

        let st = engine.status();
        assert_eq!(st.buffered_count, 100);
        assert_eq!(st.total_captured, 125);
        assert_eq!(st.dropped_count, 25);
        assert_eq!(st.external_packets, 125);

        // Cursor fetch
        let batch = engine.fetch_batch(Some(120), 50);
        assert_eq!(batch.packets.len(), 5);
        assert_eq!(batch.packets[0].seq, 121);
        assert_eq!(batch.packets[4].seq, 125);

        // Pause freezes buffer mutations
        engine.set_paused(true);
        engine.push_record(batch.packets[0].clone());
        assert_eq!(engine.status().total_captured, 125);
        assert!(engine.status().paused);

        // CSV properly quotes comma and quotes
        let csv = engine.export_csv();
        assert!(csv.starts_with("seq,timestamp,interface,"));
        assert!(csv.contains("\"SYN,ACK\""));
        assert!(csv.contains("\"packet, \"\"124\"\"\""));
    }

    #[test]
    fn test_passive_intrusion_detector_flags_port_scan_sensitive_probe_and_offline_leak() {
        let engine = PacketCaptureEngine::new(500, vec![]);

        // 1. Port scan from 203.0.113.55 across 10 distinct local ports
        for port in 8000..8010u16 {
            engine.push_record(PacketRecord {
                seq: 0,
                timestamp: "2026-12-17T00:00:00Z".to_string(),
                interface: "eth0".to_string(),
                direction: PacketDirection::Inbound,
                protocol: "TCP".to_string(),
                src_ip: "203.0.113.55".to_string(),
                src_port: Some(50000 + port),
                dst_ip: "10.0.0.5".to_string(),
                dst_port: Some(port),
                length: 60,
                flags: "SYN".to_string(),
                info: "SYN".to_string(),
                process_name: None,
                pid: None,
                is_nefertiti_process: false,
                privacy_class: PrivacyClass::External,
            });
        }

        // 2. Repeated SSH probes (port 22) from 198.51.100.9
        for i in 0..6u16 {
            engine.push_record(PacketRecord {
                seq: 0,
                timestamp: "2026-12-17T00:00:01Z".to_string(),
                interface: "eth0".to_string(),
                direction: PacketDirection::Inbound,
                protocol: "TCP".to_string(),
                src_ip: "198.51.100.9".to_string(),
                src_port: Some(41000 + i),
                dst_ip: "10.0.0.5".to_string(),
                dst_port: Some(22),
                length: 60,
                flags: "SYN".to_string(),
                info: "SSH probe".to_string(),
                process_name: Some("sshd".to_string()),
                pid: Some(42),
                is_nefertiti_process: false,
                privacy_class: PrivacyClass::External,
            });
        }

        // 3. Unexpected external Nefertiti outbound packet while in Offline Mode
        engine.push_record(PacketRecord {
            seq: 0,
            timestamp: "2026-12-17T00:00:02Z".to_string(),
            interface: "eth0".to_string(),
            direction: PacketDirection::Outbound,
            protocol: "TCP".to_string(),
            src_ip: "10.0.0.5".to_string(),
            src_port: Some(54321),
            dst_ip: "198.51.100.77".to_string(),
            dst_port: Some(443),
            length: 120,
            flags: "PSH,ACK".to_string(),
            info: "unexpected".to_string(),
            process_name: Some("nefertiti-hive-manager".to_string()),
            pid: Some(99),
            is_nefertiti_process: true,
            privacy_class: PrivacyClass::External,
        });

        let findings = engine.detect_passive_anomalies(None, true);
        assert!(findings.iter().any(|f| f.id == "passive-portscan-203.0.113.55"));
        assert!(findings.iter().any(|f| f.id == "passive-sensitive-probe-198.51.100.9-22"));
        assert!(findings.iter().any(|f| f.id == "passive-offline-leak-198.51.100.77:443"));

        // When NOT in offline mode, the offline-leak finding should not be emitted
        let online_findings = engine.detect_passive_anomalies(None, false);
        assert!(!online_findings.iter().any(|f| f.id.starts_with("passive-offline-leak-")));
    }
}
