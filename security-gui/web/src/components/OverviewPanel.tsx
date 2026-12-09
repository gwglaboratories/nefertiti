import React from 'react';
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Globe,
  Lock,
  RefreshCw,
  Shield,
  ShieldAlert,
} from 'lucide-react';
import type {
  HiveConnectionStatus,
  HiveOverviewData,
  NetworkSnapshot,
  PacketCaptureStatus,
  PostureReport,
} from '../types/security';

interface Props {
  posture: PostureReport | null;
  network: NetworkSnapshot | null;
  packetStatus: PacketCaptureStatus | null;
  hiveStatus: HiveConnectionStatus;
  hiveOverview: HiveOverviewData | null;
  scanning: boolean;
  onScan: () => void;
  onNavigate: (tab: 'overview' | 'network' | 'findings' | 'hive' | 'settings') => void;
}

export const OverviewPanel: React.FC<Props> = ({
  posture,
  network,
  packetStatus,
  hiveStatus,
  hiveOverview,
  scanning,
  onScan,
  onNavigate,
}) => {
  const score = posture?.posture_score ?? 100;
  const scoreColor = score >= 85 ? '#34d399' : score >= 60 ? '#fbbf24' : '#f87171';
  const openLocal = (posture?.findings ?? []).filter((f) => f.status !== 'remediated').length;
  const openHive = (hiveOverview?.security_agent?.findings ?? []).filter(
    (f) => f.status !== 'remediated'
  ).length;
  const nefertitiExternal = network?.nefertiti_external_count ?? 0;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1.25rem' }}>
      <div
        style={{
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: '1rem',
        }}
      >
        <div>
          <h1 style={{ margin: 0, fontSize: '1.45rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <Shield size={22} color="#c0fd12" />
            <span>Local Security Posture Overview</span>
          </h1>
          <p style={{ margin: '0.25rem 0 0', color: '#94a3b8', fontSize: '0.86rem' }}>
            {posture
              ? `Host: ${posture.hostname} (${posture.os}) · Last scanned ${new Date(posture.scanned_at).toLocaleTimeString()}`
              : 'Running native Rust local vulnerability & outbound connection inspection...'}
          </p>
        </div>

        <button className="btn btn-lime" onClick={onScan} disabled={scanning}>
          <RefreshCw size={15} />
          <span>{scanning ? 'Scanning Local System...' : 'Run Local Posture Scan'}</span>
        </button>
      </div>

      {/* Zero-Retention Privacy Banner */}
      <div
        className="card"
        style={{
          borderColor:
            nefertitiExternal === 0 ? 'rgba(52, 211, 153, 0.4)' : 'rgba(251, 191, 36, 0.5)',
          background:
            nefertitiExternal === 0 ? 'rgba(6, 78, 59, 0.22)' : 'rgba(120, 53, 15, 0.22)',
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: '0.75rem',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: '0.7rem' }}>
          {nefertitiExternal === 0 ? (
            <CheckCircle2 size={20} color="#34d399" />
          ) : (
            <AlertTriangle size={20} color="#fbbf24" />
          )}
          <div>
            <div style={{ fontWeight: 700, fontSize: '0.92rem' }}>
              {hiveStatus.local_only_mode
                ? 'Local-Only Mode Active — Zero Outbound Telemetry from Security GUI'
                : `Connected to Hive Bridge (${hiveStatus.backend_url})`}
            </div>
            <div style={{ fontSize: '0.8rem', color: '#cbd5e1', marginTop: '0.15rem' }}>
              {nefertitiExternal === 0
                ? 'No untrusted external outbound connections detected from local Nefertiti processes.'
                : `${nefertitiExternal} external outbound socket(s) observed from Nefertiti processes — inspect in Network Monitor.`}
            </div>
          </div>
        </div>
        <button className="btn" onClick={() => onNavigate('network')}>
          <Globe size={14} />
          <span>Inspect Live Traffic</span>
        </button>
      </div>

      {/* Top KPI Cards */}
      <div
        style={{
          display: 'grid',
          gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))',
          gap: '1rem',
        }}
      >
        <div className="card">
          <div style={{ fontSize: '0.74rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            Local Posture Score
          </div>
          <div style={{ fontSize: '1.8rem', fontWeight: 800, color: scoreColor, marginTop: '0.35rem' }}>
            {score}/100
          </div>
          <div style={{ fontSize: '0.78rem', color: '#94a3b8', marginTop: '0.2rem' }}>
            {posture?.checked_paths ?? 0} paths · {posture?.checked_certs ?? 0} certs inspected
          </div>
        </div>

        <div className="card">
          <div style={{ fontSize: '0.74rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            OS Firewall
          </div>
          <div
            style={{
              fontSize: '1.25rem',
              fontWeight: 700,
              marginTop: '0.45rem',
              color:
                posture?.firewall.enabled === true
                  ? '#34d399'
                  : posture?.firewall.enabled === false
                  ? '#f87171'
                  : '#fbbf24',
            }}
          >
            {posture?.firewall.enabled === true
              ? 'ENABLED'
              : posture?.firewall.enabled === false
              ? 'DISABLED'
              : 'UNVERIFIED'}
          </div>
          <div style={{ fontSize: '0.78rem', color: '#94a3b8', marginTop: '0.25rem' }}>
            {posture?.firewall.engine || 'Detecting'} — {posture?.firewall.detail || 'Pending scan'}
          </div>
        </div>

        <div className="card" style={{ cursor: 'pointer' }} onClick={() => onNavigate('network')}>
          <div style={{ fontSize: '0.74rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            Auditable Packet Buffer
          </div>
          <div style={{ fontSize: '1.5rem', fontWeight: 800, marginTop: '0.35rem', color: '#38bdf8' }}>
            {(packetStatus?.buffered_count ?? 0).toLocaleString()}
          </div>
          <div style={{ fontSize: '0.78rem', color: '#94a3b8', marginTop: '0.2rem' }}>
            {packetStatus?.mode === 'RAW_PACKET' ? 'Raw AF_PACKET' : 'Socket fallback'} ·{' '}
            {(packetStatus?.external_packets ?? 0).toLocaleString()} external ·{' '}
            {network?.total_connections ?? 0} sockets
          </div>
        </div>

        <div className="card" style={{ cursor: 'pointer' }} onClick={() => onNavigate('findings')}>
          <div style={{ fontSize: '0.74rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            Open Findings
          </div>
          <div
            style={{
              fontSize: '1.5rem',
              fontWeight: 800,
              marginTop: '0.35rem',
              color: openLocal + openHive === 0 ? '#34d399' : '#fbbf24',
            }}
          >
            {openLocal + openHive}
          </div>
          <div style={{ fontSize: '0.78rem', color: '#94a3b8', marginTop: '0.2rem' }}>
            {openLocal} local{hiveStatus.connected ? ` · ${openHive} Hive mesh` : ''}
          </div>
        </div>
      </div>

      {/* Connected Hive Mesh Summary */}
      {hiveStatus.connected && hiveOverview && (
        <div className="card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: '0.75rem' }}>
            <h2 style={{ margin: 0, fontSize: '1rem', display: 'flex', alignItems: 'center', gap: '0.45rem' }}>
              <Activity size={17} color="#a855f7" />
              <span>Connected Hive Oversight</span>
            </h2>
            <button className="btn" onClick={() => onNavigate('hive')}>
              Open Hive Bridge
            </button>
          </div>
          <div
            style={{
              display: 'grid',
              gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))',
              gap: '0.75rem',
              fontSize: '0.84rem',
            }}
          >
            <div style={{ padding: '0.75rem', borderRadius: '0.65rem', background: '#0b101b' }}>
              <div style={{ color: '#94a3b8', fontSize: '0.73rem' }}>QUEEN ESCALATION</div>
              <div
                style={{
                  fontWeight: 700,
                  marginTop: '0.2rem',
                  color: hiveOverview.queen_redundancy?.hive_paused ? '#f87171' : '#34d399',
                }}
              >
                {hiveOverview.queen_redundancy?.hive_paused
                  ? 'HIVE PAUSED'
                  : hiveOverview.queen_redundancy?.escalation_level || 'NORMAL'}
              </div>
            </div>
            <div style={{ padding: '0.75rem', borderRadius: '0.65rem', background: '#0b101b' }}>
              <div style={{ color: '#94a3b8', fontSize: '0.73rem' }}>QUEEN INTEGRITY</div>
              <div
                style={{
                  fontWeight: 700,
                  marginTop: '0.2rem',
                  color: hiveOverview.hive_monitor?.queen_integrity?.healthy ? '#34d399' : '#f87171',
                }}
              >
                {(hiveOverview.hive_monitor?.queen_integrity?.status || 'unknown').toUpperCase()}
              </div>
            </div>
            <div style={{ padding: '0.75rem', borderRadius: '0.65rem', background: '#0b101b' }}>
              <div style={{ color: '#94a3b8', fontSize: '0.73rem' }}>VAULT INTEGRITY</div>
              <div
                style={{
                  fontWeight: 700,
                  marginTop: '0.2rem',
                  color:
                    hiveOverview.security_agent?.last_report?.vault_integrity_ok === false
                      ? '#f87171'
                      : '#34d399',
                }}
              >
                {hiveOverview.security_agent?.last_report?.vault_integrity_ok === false
                  ? 'DEGRADED'
                  : 'VERIFIED'}
              </div>
            </div>
          </div>
        </div>
      )}

      {!hiveStatus.connected && (
        <div
          className="card"
          style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.75rem' }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.65rem' }}>
            <Lock size={18} color="#94a3b8" />
            <div>
              <div style={{ fontWeight: 700, fontSize: '0.9rem' }}>Optional Hive Remediation Bridge Disconnected</div>
              <div style={{ fontSize: '0.8rem', color: '#94a3b8' }}>
                Stay 100% local, or connect your Nefertiti Hive instance to delegate fixes through Vault &amp; Routa.
              </div>
            </div>
          </div>
          <button className="btn" onClick={() => onNavigate('hive')}>
            <ShieldAlert size={14} />
            <span>Configure Hive Bridge</span>
          </button>
        </div>
      )}
    </div>
  );
};
