import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowDown,
  ArrowUp,
  Check,
  Copy,
  Download,
  Globe,
  Layers,
  Pause,
  Play,
  RefreshCw,
  Search,
  ShieldAlert,
  Trash2,
  X,
} from 'lucide-react';
import { isTauriRuntime, SecurityBridge } from '../services/tauri';
import type {
  NetworkSnapshot,
  PacketCaptureStatus,
  PacketDirection,
  PacketRecord,
  PrivacyClass,
} from '../types/security';

interface Props {
  network: NetworkSnapshot | null;
  onRefresh: () => void;
}

type MonitorView = 'packets' | 'sockets';
type ProtoFilter = 'ALL' | 'TCP' | 'UDP' | 'DNS' | 'TLS' | 'HTTP' | 'ICMP' | 'ARP';

const ROW_HEIGHT = 32;
const OVERSCAN = 14;
const MAX_CLIENT_PACKETS = 50_000;

function formatEndpoint(ip: string, port: number | null): string {
  if (port === null || port === undefined) return ip;
  return ip.includes(':') ? `[${ip}]:${port}` : `${ip}:${port}`;
}

function formatPacketTime(iso: string): string {
  const tIdx = iso.indexOf('T');
  if (tIdx >= 0 && iso.length >= tIdx + 13) {
    return iso.slice(tIdx + 1, tIdx + 13); // HH:MM:SS.mmm
  }
  return iso;
}

function buildPacketSearchBlob(p: PacketRecord): string {
  return `#${p.seq} ${p.timestamp} ${p.interface} ${p.direction} ${p.privacy_class} ${p.protocol} ${formatEndpoint(p.src_ip, p.src_port)} ${formatEndpoint(p.dst_ip, p.dst_port)} ${p.length} ${p.flags} ${p.process_name ?? ''} ${p.pid ?? ''} ${p.info}`;
}

function triggerDownload(content: string, filename: string, mime: string) {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}

export const NetworkMonitor: React.FC<Props> = ({ network, onRefresh }) => {
  const [view, setView] = useState<MonitorView>('packets');

  // Shared filters
  const [nefertitiOnly, setNefertitiOnly] = useState(false);
  const [privacyFilter, setPrivacyFilter] = useState<'ALL' | PrivacyClass>('ALL');
  const [protoFilter, setProtoFilter] = useState<ProtoFilter>('ALL');
  const [socketQuery, setSocketQuery] = useState('');

  // Packet audit state
  const [packets, setPackets] = useState<PacketRecord[]>([]);
  const [status, setStatus] = useState<PacketCaptureStatus | null>(null);
  const [autoScroll, setAutoScroll] = useState(false);
  const [selectedPacket, setSelectedPacket] = useState<PacketRecord | null>(null);
  const [copiedNotice, setCopiedNotice] = useState(false);
  const [copiedRow, setCopiedRow] = useState(false);
  const [actionMsg, setActionMsg] = useState<string | null>(null);

  // Ctrl+F Find Bar state
  const [findOpen, setFindOpen] = useState(false);
  const [findQuery, setFindQuery] = useState('');
  const [findRegex, setFindRegex] = useState(false);
  const [filterMatchesOnly, setFilterMatchesOnly] = useState(false);
  const [activeMatchPos, setActiveMatchPos] = useState(0);

  // Virtualized scroll container state
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const findInputRef = useRef<HTMLInputElement | null>(null);
  const lastSeqRef = useRef<number | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(440);

  // Fetch packet buffer incrementally from Rust ring buffer
  const syncPackets = useCallback(async (fullReset = false) => {
    if (!isTauriRuntime()) return;
    try {
      const since = fullReset ? null : lastSeqRef.current;
      const limit = since === null ? MAX_CLIENT_PACKETS : 2500;
      const batch = await SecurityBridge.getPackets(since, limit);
      setStatus(batch.status);

      if (fullReset) {
        setPackets(batch.packets);
        lastSeqRef.current =
          batch.packets.length > 0 ? batch.packets[batch.packets.length - 1].seq : null;
      } else if (batch.packets.length > 0) {
        lastSeqRef.current = batch.packets[batch.packets.length - 1].seq;
        setPackets((prev) => {
          const cap = batch.status.capacity || MAX_CLIENT_PACKETS;
          const combined = prev.length === 0 ? batch.packets : [...prev, ...batch.packets];
          return combined.length > cap ? combined.slice(combined.length - cap) : combined;
        });
      }
    } catch {
      // Ignore transient IPC error while window initializes
    }
  }, []);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    syncPackets(true);
    const id = window.setInterval(() => {
      if (!status?.paused) {
        syncPackets(false);
      }
    }, 1000);
    return () => window.clearInterval(id);
  }, [syncPackets, status?.paused]);

  // Measure virtual scroll viewport height
  useEffect(() => {
    const el = scrollRef.current;
    if (!el || view !== 'packets') return;
    const updateHeight = () => setViewportHeight(el.clientHeight || 440);
    updateHeight();
    const ro = new ResizeObserver(updateHeight);
    ro.observe(el);
    return () => ro.disconnect();
  }, [view]);

  // Auto-scroll when enabled and new packets arrive
  useEffect(() => {
    if (autoScroll && !status?.paused && scrollRef.current) {
      scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
    }
  }, [packets.length, autoScroll, status?.paused]);

  // Build matcher for Ctrl+F
  const { matcher, regexError } = useMemo(() => {
    const q = findQuery.trim();
    if (!q) return { matcher: null as ((s: string) => boolean) | null, regexError: null as string | null };
    if (findRegex) {
      try {
        const re = new RegExp(q, 'i');
        return { matcher: (s: string) => re.test(s), regexError: null };
      } catch (err: unknown) {
        return {
          matcher: null,
          regexError: err instanceof Error ? err.message : 'Invalid regex',
        };
      }
    }
    const lower = q.toLowerCase();
    return { matcher: (s: string) => s.toLowerCase().includes(lower), regexError: null };
  }, [findQuery, findRegex]);

  // Apply structured filters (privacy, protocol, Nefertiti-only)
  const baseFilteredPackets = useMemo(() => {
    return packets.filter((p) => {
      if (nefertitiOnly && !p.is_nefertiti_process) return false;
      if (privacyFilter !== 'ALL' && p.privacy_class !== privacyFilter) return false;
      if (protoFilter !== 'ALL') {
        if (protoFilter === 'ICMP') {
          if (p.protocol !== 'ICMP' && p.protocol !== 'ICMPv6') return false;
        } else if (p.protocol !== protoFilter) {
          return false;
        }
      }
      return true;
    });
  }, [packets, nefertitiOnly, privacyFilter, protoFilter]);

  // Compute match indices + displayed rows (context vs matches-only)
  const { displayedPackets, matchRowIndices, matchSeqSet } = useMemo(() => {
    if (!matcher) {
      return {
        displayedPackets: baseFilteredPackets,
        matchRowIndices: [] as number[],
        matchSeqSet: new Set<number>(),
      };
    }

    const matchedSeqs = new Set<number>();
    if (filterMatchesOnly) {
      const onlyMatches: PacketRecord[] = [];
      const indices: number[] = [];
      for (const p of baseFilteredPackets) {
        if (matcher(buildPacketSearchBlob(p))) {
          indices.push(onlyMatches.length);
          onlyMatches.push(p);
          matchedSeqs.add(p.seq);
        }
      }
      return { displayedPackets: onlyMatches, matchRowIndices: indices, matchSeqSet: matchedSeqs };
    }

    const indices: number[] = [];
    for (let i = 0; i < baseFilteredPackets.length; i++) {
      const p = baseFilteredPackets[i];
      if (matcher(buildPacketSearchBlob(p))) {
        indices.push(i);
        matchedSeqs.add(p.seq);
      }
    }
    return {
      displayedPackets: baseFilteredPackets,
      matchRowIndices: indices,
      matchSeqSet: matchedSeqs,
    };
  }, [baseFilteredPackets, matcher, filterMatchesOnly]);

  // Keep activeMatchPos within bounds
  useEffect(() => {
    if (matchRowIndices.length === 0) {
      setActiveMatchPos(0);
    } else if (activeMatchPos >= matchRowIndices.length) {
      setActiveMatchPos(0);
    }
  }, [matchRowIndices.length, activeMatchPos]);

  const scrollToRowIndex = useCallback((rowIdx: number) => {
    const el = scrollRef.current;
    if (!el) return;
    const targetTop = Math.max(0, rowIdx * ROW_HEIGHT - Math.floor(el.clientHeight / 2) + ROW_HEIGHT);
    el.scrollTo({ top: targetTop, behavior: 'smooth' });
  }, []);

  const jumpMatch = useCallback(
    (delta: number) => {
      if (matchRowIndices.length === 0) return;
      const nextPos = (activeMatchPos + delta + matchRowIndices.length) % matchRowIndices.length;
      setActiveMatchPos(nextPos);
      setAutoScroll(false);
      scrollToRowIndex(matchRowIndices[nextPos]);
    },
    [activeMatchPos, matchRowIndices, scrollToRowIndex]
  );

  // Scroll to first match when search query changes
  useEffect(() => {
    if (findQuery.trim() && matchRowIndices.length > 0) {
      setActiveMatchPos(0);
      setAutoScroll(false);
      scrollToRowIndex(matchRowIndices[0]);
    }
  }, [findQuery, findRegex, filterMatchesOnly]); // eslint-disable-line react-hooks/exhaustive-deps

  // Global Ctrl+F / Cmd+F & Esc keyboard listener
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
        e.preventDefault();
        setView('packets');
        setFindOpen(true);
        window.setTimeout(() => {
          findInputRef.current?.focus();
          findInputRef.current?.select();
        }, 0);
      } else if (e.key === 'Escape' && findOpen) {
        setFindOpen(false);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [findOpen]);

  const handleTogglePause = async () => {
    const nextPaused = !(status?.paused ?? false);
    if (isTauriRuntime()) {
      const updated = await SecurityBridge.setPacketCapturePaused(nextPaused);
      setStatus(updated);
      if (!nextPaused) {
        syncPackets(false);
      }
    }
    setActionMsg(nextPaused ? 'Packet capture frozen for auditing.' : 'Packet capture resumed.');
  };

  const handleClearPackets = async () => {
    if (isTauriRuntime()) {
      const updated = await SecurityBridge.clearPacketBuffer();
      setStatus(updated);
    }
    lastSeqRef.current = null;
    setPackets([]);
    setSelectedPacket(null);
    setActionMsg('In-memory packet audit buffer cleared.');
  };

  const handleExportPackets = async (format: 'csv' | 'json') => {
    if (!isTauriRuntime()) return;
    const stamp = new Date().toISOString().slice(0, 19).replace(/[:T]/g, '-');
    if (format === 'csv') {
      const csv = await SecurityBridge.exportPacketsCsv();
      triggerDownload(csv, `nefertiti-packets-${stamp}.csv`, 'text/csv;charset=utf-8');
      setActionMsg(`Exported ${status?.buffered_count ?? packets.length} packets as CSV.`);
    } else {
      const json = await SecurityBridge.exportPacketsJson();
      triggerDownload(json, `nefertiti-packets-${stamp}.json`, 'application/json');
      setActionMsg(`Exported ${status?.buffered_count ?? packets.length} packets as JSON.`);
    }
  };

  const handleCopySetcap = () => {
    const cmd = 'sudo setcap cap_net_raw,cap_net_admin=eip /usr/bin/nefertiti-security-manager';
    navigator.clipboard?.writeText(cmd);
    setCopiedNotice(true);
    window.setTimeout(() => setCopiedNotice(false), 2000);
  };

  const handleCopySelectedJson = () => {
    if (!selectedPacket) return;
    navigator.clipboard?.writeText(JSON.stringify(selectedPacket, null, 2));
    setCopiedRow(true);
    window.setTimeout(() => setCopiedRow(false), 1800);
  };

  // Virtual window calculations
  const totalHeight = displayedPackets.length * ROW_HEIGHT;
  const startIndex = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN);
  const visibleCount = Math.ceil(viewportHeight / ROW_HEIGHT) + OVERSCAN * 2;
  const endIndex = Math.min(displayedPackets.length, startIndex + visibleCount);
  const visibleRows = displayedPackets.slice(startIndex, endIndex);
  const activeMatchRowIdx = matchRowIndices.length > 0 ? matchRowIndices[activeMatchPos] : -1;

  // Filtered sockets (secondary tab)
  const filteredSockets = useMemo(() => {
    const list = network?.connections ?? [];
    const q = socketQuery.trim().toLowerCase();
    return list.filter((c) => {
      if (nefertitiOnly && !c.is_nefertiti_process) return false;
      if (privacyFilter !== 'ALL' && c.privacy_class !== privacyFilter) return false;
      if (q) {
        const hay = `${c.process_name} ${c.local_addr}:${c.local_port} ${c.remote_addr}:${c.remote_port} ${c.state} ${c.protocol}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [network, nefertitiOnly, privacyFilter, socketQuery]);

  const privacyPillStyle = (pc: PrivacyClass) => {
    switch (pc) {
      case 'LOCALHOST':
        return { bg: 'rgba(52,211,153,0.16)', border: 'rgba(52,211,153,0.45)', color: '#6ee7b7' };
      case 'TRUSTED_HIVE':
        return { bg: 'rgba(56,189,248,0.16)', border: 'rgba(56,189,248,0.45)', color: '#38bdf8' };
      default:
        return { bg: 'rgba(251,191,36,0.16)', border: 'rgba(251,191,36,0.45)', color: '#fbbf24' };
    }
  };

  const dirColor = (dir: PacketDirection) => {
    switch (dir) {
      case 'OUTBOUND':
        return '#fbbf24';
      case 'INBOUND':
        return '#38bdf8';
      case 'LOOPBACK':
        return '#6ee7b7';
      default:
        return '#94a3b8';
    }
  };

  const isRaw = status?.mode === 'RAW_PACKET';

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '0.85rem' }}>
      {/* Header */}
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.75rem' }}>
        <div>
          <h1 style={{ margin: 0, fontSize: '1.35rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <Globe size={21} color="#c0fd12" />
            <span>Auditable Network Monitor</span>
            <span
              className="pill"
              style={{
                background: isRaw ? 'rgba(52,211,153,0.15)' : 'rgba(251,191,36,0.15)',
                border: `1px solid ${isRaw ? 'rgba(52,211,153,0.45)' : 'rgba(251,191,36,0.45)'}`,
                color: isRaw ? '#6ee7b7' : '#fbbf24',
              }}
            >
              {isRaw ? '● RAW PACKETS' : '● SOCKET FALLBACK'}
            </span>
          </h1>
          <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.82rem' }}>
            All network traffic buffered in volatile RAM (zero automatic disk logging) · Press{' '}
            <span className="kbd-chip">Ctrl+F</span> to audit packets
          </p>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', flexWrap: 'wrap' }}>
          <button
            className={`btn ${view === 'packets' ? 'btn-lime' : ''}`}
            onClick={() => setView('packets')}
          >
            <Layers size={14} />
            <span>Packet Audit Log ({packets.length.toLocaleString()})</span>
          </button>
          <button
            className={`btn ${view === 'sockets' ? 'btn-lime' : ''}`}
            onClick={() => setView('sockets')}
          >
            <Globe size={14} />
            <span>Active Sockets ({network?.total_connections ?? 0})</span>
          </button>
        </div>
      </div>

      {/* Privilege Notice Banner when running in SocketFallback */}
      {status?.privilege_notice && view === 'packets' && (
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: '0.75rem',
            flexWrap: 'wrap',
            padding: '0.65rem 0.9rem',
            borderRadius: '0.7rem',
            background: 'rgba(251,191,36,0.1)',
            border: '1px solid rgba(251,191,36,0.38)',
            color: '#fde68a',
            fontSize: '0.79rem',
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', flex: '1 1 320px' }}>
            <ShieldAlert size={16} color="#fbbf24" style={{ flexShrink: 0 }} />
            <span>{status.privilege_notice}</span>
          </div>
          <button className="btn" style={{ padding: '0.35rem 0.65rem', fontSize: '0.75rem' }} onClick={handleCopySetcap}>
            {copiedNotice ? <Check size={13} color="#6ee7b7" /> : <Copy size={13} />}
            <span>{copiedNotice ? 'Copied setcap command' : 'Copy setcap Command'}</span>
          </button>
        </div>
      )}

      {actionMsg && (
        <div
          style={{
            display: 'flex',
            justifyContent: 'space-between',
            alignItems: 'center',
            padding: '0.45rem 0.8rem',
            borderRadius: '0.6rem',
            background: 'rgba(56,189,248,0.1)',
            border: '1px solid rgba(56,189,248,0.3)',
            color: '#7dd3fc',
            fontSize: '0.78rem',
          }}
        >
          <span>{actionMsg}</span>
          <button
            onClick={() => setActionMsg(null)}
            style={{ background: 'transparent', border: 'none', color: '#94a3b8', cursor: 'pointer' }}
            aria-label="Dismiss notice"
          >
            <X size={14} />
          </button>
        </div>
      )}

      {view === 'packets' ? (
        <>
          {/* Audit Action & Filter Toolbar */}
          <div className="card" style={{ padding: '0.8rem 0.95rem', display: 'flex', flexDirection: 'column', gap: '0.65rem' }}>
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '0.5rem' }}>
              <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', flexWrap: 'wrap' }}>
                <button
                  className={`btn ${status?.paused ? 'btn-lime' : ''}`}
                  onClick={handleTogglePause}
                  title="Freeze capture so packets stay still while auditing"
                >
                  {status?.paused ? <Play size={14} /> : <Pause size={14} />}
                  <span>{status?.paused ? 'Resume Capture' : 'Pause / Freeze'}</span>
                </button>

                <button
                  className={`btn ${findOpen ? 'btn-lime' : ''}`}
                  onClick={() => {
                    setFindOpen((v) => {
                      const next = !v;
                      if (next) {
                        window.setTimeout(() => findInputRef.current?.focus(), 0);
                      }
                      return next;
                    });
                  }}
                >
                  <Search size={14} />
                  <span>Find</span>
                  <span className="kbd-chip">Ctrl+F</span>
                </button>

                <button
                  className={`btn ${autoScroll ? 'btn-lime' : ''}`}
                  onClick={() => setAutoScroll((v) => !v)}
                  title="Keep OFF for calm auditing; turn ON to tail newest packets"
                >
                  <span>Auto-Scroll: {autoScroll ? 'ON' : 'OFF'}</span>
                </button>

                <button
                  className="btn"
                  onClick={() => {
                    if (scrollRef.current) {
                      scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
                    }
                  }}
                >
                  <span>Jump to Latest</span>
                </button>
              </div>

              <div style={{ display: 'flex', alignItems: 'center', gap: '0.4rem', flexWrap: 'wrap' }}>
                <button className="btn" onClick={() => handleExportPackets('csv')}>
                  <Download size={14} />
                  <span>Export CSV</span>
                </button>
                <button className="btn" onClick={() => handleExportPackets('json')}>
                  <Download size={14} />
                  <span>Export JSON</span>
                </button>
                <button className="btn btn-danger" onClick={handleClearPackets}>
                  <Trash2 size={14} />
                  <span>Clear</span>
                </button>
              </div>
            </div>

            {/* Structured Filters */}
            <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', flexWrap: 'wrap' }}>
              <button
                className={`btn ${nefertitiOnly ? 'btn-lime' : ''}`}
                style={{ padding: '0.35rem 0.7rem', fontSize: '0.76rem' }}
                onClick={() => setNefertitiOnly((v) => !v)}
              >
                {nefertitiOnly ? '✓ Nefertiti Processes Only' : 'All Processes'}
              </button>

              <span style={{ color: '#475569' }}>|</span>

              {(['ALL', 'LOCALHOST', 'TRUSTED_HIVE', 'EXTERNAL'] as const).map((tag) => (
                <button
                  key={tag}
                  className={`btn ${privacyFilter === tag ? 'btn-lime' : ''}`}
                  style={{ padding: '0.35rem 0.65rem', fontSize: '0.75rem' }}
                  onClick={() => setPrivacyFilter(tag)}
                >
                  {tag.replace('_', ' ')}
                </button>
              ))}

              <span style={{ color: '#475569' }}>|</span>

              {(['ALL', 'TCP', 'UDP', 'DNS', 'TLS', 'HTTP', 'ICMP', 'ARP'] as const).map((proto) => (
                <button
                  key={proto}
                  className={`btn ${protoFilter === proto ? 'btn-lime' : ''}`}
                  style={{ padding: '0.35rem 0.6rem', fontSize: '0.74rem' }}
                  onClick={() => setProtoFilter(proto)}
                >
                  {proto}
                </button>
              ))}
            </div>
          </div>

          {/* Ctrl+F Auditable Find Bar */}
          {findOpen && (
            <div className="find-bar">
              <Search size={15} color="#c0fd12" />
              <input
                ref={findInputRef}
                type="text"
                value={findQuery}
                onChange={(e) => setFindQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault();
                    jumpMatch(e.shiftKey ? -1 : 1);
                  } else if (e.key === 'Escape') {
                    setFindOpen(false);
                  }
                }}
                placeholder="Ctrl+F Audit Search: IP, port, DNS domain, TLS SNI, process, flags, #seq..."
                style={{ flex: '1 1 280px', padding: '0.45rem 0.7rem', fontSize: '0.82rem' }}
              />

              <span style={{ fontSize: '0.78rem', color: regexError ? '#fbbf24' : '#cbd5e1', minWidth: '88px', textAlign: 'center' }}>
                {regexError
                  ? 'Invalid regex'
                  : findQuery.trim()
                  ? matchRowIndices.length > 0
                    ? `${activeMatchPos + 1} / ${matchRowIndices.length.toLocaleString()}`
                    : '0 matches'
                  : 'Type to find'}
              </span>

              <button
                className="btn"
                style={{ padding: '0.35rem 0.5rem' }}
                disabled={matchRowIndices.length === 0}
                onClick={() => jumpMatch(-1)}
                title="Previous match (Shift+Enter)"
              >
                <ArrowUp size={14} />
              </button>
              <button
                className="btn"
                style={{ padding: '0.35rem 0.5rem' }}
                disabled={matchRowIndices.length === 0}
                onClick={() => jumpMatch(1)}
                title="Next match (Enter)"
              >
                <ArrowDown size={14} />
              </button>

              <button
                className={`btn ${findRegex ? 'btn-lime' : ''}`}
                style={{ padding: '0.35rem 0.55rem', fontFamily: 'ui-monospace, monospace', fontSize: '0.76rem' }}
                onClick={() => setFindRegex((v) => !v)}
                title="Toggle regular expression search"
              >
                .*
              </button>

              <button
                className={`btn ${filterMatchesOnly ? 'btn-lime' : ''}`}
                style={{ padding: '0.35rem 0.65rem', fontSize: '0.75rem' }}
                onClick={() => setFilterMatchesOnly((v) => !v)}
                title="Show only matching packets vs jumping in full timeline"
              >
                {filterMatchesOnly ? 'Matches Only' : 'Jump in Context'}
              </button>

              <button
                className="btn"
                style={{ padding: '0.35rem 0.45rem' }}
                onClick={() => {
                  setFindQuery('');
                  setFindOpen(false);
                }}
                title="Close find bar (Esc)"
              >
                <X size={14} />
              </button>
            </div>
          )}

          {/* Live Counters */}
          <div style={{ display: 'flex', justifyContent: 'space-between', flexWrap: 'wrap', gap: '0.5rem', fontSize: '0.78rem', color: '#94a3b8' }}>
            <div>
              Showing <strong>{displayedPackets.length.toLocaleString()}</strong> packets
              {' · '}Buffered: <strong>{(status?.buffered_count ?? packets.length).toLocaleString()}</strong> /{' '}
              {(status?.capacity ?? MAX_CLIENT_PACKETS).toLocaleString()}
              {' · '}Total Captured: <strong>{(status?.total_captured ?? packets.length).toLocaleString()}</strong>
              {status && status.dropped_count > 0 ? (
                <span style={{ color: '#fbbf24' }}> · Evicted: {status.dropped_count.toLocaleString()}</span>
              ) : null}
            </div>
            <div style={{ display: 'flex', gap: '0.8rem' }}>
              <span style={{ color: '#6ee7b7' }}>Localhost: {(status?.localhost_packets ?? 0).toLocaleString()}</span>
              <span style={{ color: '#38bdf8' }}>Trusted Hive: {(status?.trusted_hive_packets ?? 0).toLocaleString()}</span>
              <span style={{ color: '#fbbf24' }}>External: {(status?.external_packets ?? 0).toLocaleString()}</span>
            </div>
          </div>

          {/* Virtualized Scrollable Packet Audit Table */}
          <div
            style={{
              border: '1px solid var(--border-subtle)',
              borderRadius: '0.75rem',
              background: '#090c14',
              overflow: 'hidden',
            }}
          >
            <div
              ref={scrollRef}
              className="packet-scroll"
              style={{
                height: selectedPacket ? 'calc(100vh - 495px)' : 'calc(100vh - 370px)',
                minHeight: '300px',
              }}
              onScroll={(e) => {
                const target = e.currentTarget;
                setScrollTop(target.scrollTop);
                // If user manually scrolls upward, disable auto-scroll so audit focus isn't lost
                if (autoScroll && target.scrollHeight - target.scrollTop - target.clientHeight > 64) {
                  setAutoScroll(false);
                }
              }}
            >
              <div className="packet-grid-header">
                <div>#</div>
                <div>Time</div>
                <div>Iface</div>
                <div>Dir</div>
                <div>Privacy</div>
                <div>Proto</div>
                <div>Source</div>
                <div>Destination</div>
                <div>Len</div>
                <div>Process</div>
                <div>Audit Info / Flags</div>
              </div>

              {displayedPackets.length === 0 ? (
                <div style={{ padding: '2.5rem 1rem', textAlign: 'center', color: '#94a3b8', fontSize: '0.84rem' }}>
                  No packets match the current audit filters.
                </div>
              ) : (
                <div style={{ position: 'relative', height: `${totalHeight}px`, minWidth: '1280px' }}>
                  {visibleRows.map((p, i) => {
                    const rowIdx = startIndex + i;
                    const st = privacyPillStyle(p.privacy_class);
                    const isMatch = matchSeqSet.has(p.seq);
                    const isActiveMatch = rowIdx === activeMatchRowIdx && findQuery.trim().length > 0;
                    const isSelected = selectedPacket?.seq === p.seq;
                    const rowClass = [
                      'packet-grid-row',
                      isMatch ? 'is-match' : '',
                      isActiveMatch ? 'is-active-match' : '',
                      isSelected ? 'is-selected' : '',
                    ]
                      .filter(Boolean)
                      .join(' ');

                    return (
                      <div
                        key={p.seq}
                        className={rowClass}
                        style={{
                          position: 'absolute',
                          top: `${rowIdx * ROW_HEIGHT}px`,
                          left: 0,
                          right: 0,
                        }}
                        onClick={() => setSelectedPacket(p)}
                      >
                        <div style={{ color: '#64748b', fontFamily: 'ui-monospace, monospace' }}>{p.seq}</div>
                        <div style={{ color: '#94a3b8', fontFamily: 'ui-monospace, monospace' }}>
                          {formatPacketTime(p.timestamp)}
                        </div>
                        <div style={{ color: '#cbd5e1', fontFamily: 'ui-monospace, monospace' }}>{p.interface}</div>
                        <div style={{ color: dirColor(p.direction), fontWeight: 600, fontSize: '0.72rem' }}>
                          {p.direction}
                        </div>
                        <div>
                          <span
                            className="pill"
                            style={{
                              padding: '0.08rem 0.42rem',
                              fontSize: '0.66rem',
                              background: st.bg,
                              border: `1px solid ${st.border}`,
                              color: st.color,
                            }}
                          >
                            {p.privacy_class.replace('_', ' ')}
                          </span>
                        </div>
                        <div style={{ fontWeight: 700, color: '#e2e8f0' }}>{p.protocol}</div>
                        <div style={{ fontFamily: 'ui-monospace, monospace', color: '#e2e8f0' }} title={formatEndpoint(p.src_ip, p.src_port)}>
                          {formatEndpoint(p.src_ip, p.src_port)}
                        </div>
                        <div style={{ fontFamily: 'ui-monospace, monospace', color: '#e2e8f0' }} title={formatEndpoint(p.dst_ip, p.dst_port)}>
                          {formatEndpoint(p.dst_ip, p.dst_port)}
                        </div>
                        <div style={{ fontFamily: 'ui-monospace, monospace', color: '#94a3b8' }}>
                          {p.length > 0 ? `${p.length}B` : '—'}
                        </div>
                        <div
                          style={{ color: p.is_nefertiti_process ? '#c0fd12' : '#cbd5e1', fontWeight: p.is_nefertiti_process ? 700 : 400 }}
                          title={p.process_name ? `${p.process_name}${p.pid ? ` (#${p.pid})` : ''}` : 'unattributed'}
                        >
                          {p.process_name ? `${p.process_name}${p.pid ? ` #${p.pid}` : ''}` : '—'}
                        </div>
                        <div style={{ color: '#cbd5e1', fontFamily: 'ui-monospace, monospace' }} title={p.info}>
                          {p.info}
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </div>

          {/* Selected Packet Audit Inspector */}
          {selectedPacket && (
            <div className="card" style={{ padding: '0.85rem 1rem', borderColor: 'rgba(56,189,248,0.4)' }}>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: '0.5rem' }}>
                <div style={{ fontWeight: 700, fontSize: '0.86rem', color: '#7dd3fc' }}>
                  Packet Audit Detail — #{selectedPacket.seq} ({selectedPacket.protocol})
                </div>
                <div style={{ display: 'flex', gap: '0.4rem' }}>
                  <button className="btn" style={{ padding: '0.3rem 0.6rem', fontSize: '0.75rem' }} onClick={handleCopySelectedJson}>
                    {copiedRow ? <Check size={13} color="#6ee7b7" /> : <Copy size={13} />}
                    <span>{copiedRow ? 'Copied' : 'Copy JSON'}</span>
                  </button>
                  <button
                    className="btn"
                    style={{ padding: '0.3rem 0.5rem' }}
                    onClick={() => setSelectedPacket(null)}
                    aria-label="Close detail"
                  >
                    <X size={14} />
                  </button>
                </div>
              </div>
              <div
                style={{
                  display: 'grid',
                  gridTemplateColumns: 'repeat(auto-fit, minmax(210px, 1fr))',
                  gap: '0.45rem 1rem',
                  fontSize: '0.78rem',
                  fontFamily: 'ui-monospace, monospace',
                  color: '#cbd5e1',
                }}
              >
                <div><span style={{ color: '#64748b' }}>Timestamp:</span> {selectedPacket.timestamp}</div>
                <div><span style={{ color: '#64748b' }}>Interface:</span> {selectedPacket.interface} ({selectedPacket.direction})</div>
                <div><span style={{ color: '#64748b' }}>Privacy:</span> {selectedPacket.privacy_class}</div>
                <div><span style={{ color: '#64748b' }}>Source:</span> {formatEndpoint(selectedPacket.src_ip, selectedPacket.src_port)}</div>
                <div><span style={{ color: '#64748b' }}>Destination:</span> {formatEndpoint(selectedPacket.dst_ip, selectedPacket.dst_port)}</div>
                <div><span style={{ color: '#64748b' }}>Length / Flags:</span> {selectedPacket.length}B / {selectedPacket.flags || '—'}</div>
                <div>
                  <span style={{ color: '#64748b' }}>Process:</span>{' '}
                  {selectedPacket.process_name ? `${selectedPacket.process_name} (PID ${selectedPacket.pid ?? '?'})` : 'Unattributed'}
                </div>
                <div style={{ gridColumn: '1 / -1' }}>
                  <span style={{ color: '#64748b' }}>Info:</span> {selectedPacket.info}
                </div>
              </div>
            </div>
          )}
        </>
      ) : (
        /* Secondary View: Active OS Sockets Snapshot */
        <>
          <div className="card" style={{ display: 'flex', alignItems: 'center', gap: '0.65rem', flexWrap: 'wrap' }}>
            <div style={{ position: 'relative', flex: '1 1 220px' }}>
              <Search size={14} color="#94a3b8" style={{ position: 'absolute', left: '0.65rem', top: '50%', transform: 'translateY(-50%)' }} />
              <input
                type="text"
                value={socketQuery}
                onChange={(e) => setSocketQuery(e.target.value)}
                placeholder="Filter sockets by process, IP, port, or state..."
                style={{ width: '100%', paddingLeft: '2rem' }}
              />
            </div>

            <button className={`btn ${nefertitiOnly ? 'btn-lime' : ''}`} onClick={() => setNefertitiOnly((v) => !v)}>
              {nefertitiOnly ? '✓ Nefertiti Processes Only' : 'All System Processes'}
            </button>

            {(['ALL', 'LOCALHOST', 'TRUSTED_HIVE', 'EXTERNAL'] as const).map((tag) => (
              <button
                key={tag}
                className={`btn ${privacyFilter === tag ? 'btn-lime' : ''}`}
                onClick={() => setPrivacyFilter(tag)}
              >
                {tag.replace('_', ' ')}
              </button>
            ))}

            <button className="btn" onClick={onRefresh}>
              <RefreshCw size={14} />
              <span>Refresh</span>
            </button>
          </div>

          <div style={{ fontSize: '0.8rem', color: '#94a3b8' }}>
            Showing <strong>{filteredSockets.length}</strong> of {network?.total_connections ?? 0} active OS sockets · Captured{' '}
            {network ? new Date(network.captured_at).toLocaleTimeString() : '—'}
          </div>

          <div className="table-wrap packet-scroll" style={{ maxHeight: 'calc(100vh - 340px)' }}>
            <table>
              <thead>
                <tr>
                  <th>Privacy</th>
                  <th>Process</th>
                  <th>Proto</th>
                  <th>Local Endpoint</th>
                  <th>Remote Endpoint</th>
                  <th>State</th>
                </tr>
              </thead>
              <tbody>
                {filteredSockets.length === 0 ? (
                  <tr>
                    <td colSpan={6} style={{ textAlign: 'center', color: '#94a3b8', padding: '1.5rem' }}>
                      No matching sockets in current snapshot.
                    </td>
                  </tr>
                ) : (
                  filteredSockets.map((c, idx) => {
                    const st = privacyPillStyle(c.privacy_class);
                    return (
                      <tr key={`${c.protocol}-${c.local_addr}-${c.local_port}-${c.remote_addr}-${c.remote_port}-${idx}`}>
                        <td>
                          <span
                            className="pill"
                            style={{
                              background: st.bg,
                              border: `1px solid ${st.border}`,
                              color: st.color,
                            }}
                          >
                            {c.privacy_class.replace('_', ' ')}
                          </span>
                        </td>
                        <td>
                          <span style={{ fontWeight: 600 }}>{c.process_name}</span>
                          {c.pid ? <span style={{ color: '#64748b', marginLeft: '0.35rem' }}>#{c.pid}</span> : null}
                          {c.is_nefertiti_process && (
                            <span
                              className="pill"
                              style={{
                                marginLeft: '0.4rem',
                                background: 'rgba(192,253,18,0.12)',
                                border: '1px solid rgba(192,253,18,0.4)',
                                color: '#c0fd12',
                              }}
                            >
                              NEFERTITI
                            </span>
                          )}
                        </td>
                        <td style={{ color: '#94a3b8', textTransform: 'uppercase' }}>{c.protocol}</td>
                        <td style={{ fontFamily: 'ui-monospace, monospace' }}>
                          {c.local_addr}:{c.local_port}
                        </td>
                        <td style={{ fontFamily: 'ui-monospace, monospace' }}>
                          {c.remote_addr}:{c.remote_port}
                        </td>
                        <td style={{ color: c.state === 'ESTABLISHED' ? '#34d399' : '#94a3b8' }}>
                          {c.state}
                        </td>
                      </tr>
                    );
                  })
                )}
              </tbody>
            </table>
          </div>
        </>
      )}
    </div>
  );
};
