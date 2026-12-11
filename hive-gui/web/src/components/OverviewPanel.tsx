import React from 'react';
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Globe,
  Kanban,
  KeyRound,
  Lock,
  MessageSquare,
  RefreshCw,
  Shield,
  ShieldAlert,
} from 'lucide-react';
import type {
  AppTab,
  HiveConnectionStatus,
  HiveOverviewData,
  NetworkSnapshot,
  PacketCaptureStatus,
  PostureReport,
  RoutaStatus,
  VaultStatus,
} from '../types/security';

interface Props {
  posture: PostureReport | null;
  network: NetworkSnapshot | null;
  packetStatus: PacketCaptureStatus | null;
  routaStatus: RoutaStatus | null;
  vaultStatus: VaultStatus | null;
  hiveStatus: HiveConnectionStatus;
  hiveOverview: HiveOverviewData | null;
  scanning: boolean;
  onScan: () => void;
  onNavigate: (tab: AppTab) => void;
}

export const OverviewPanel: React.FC<Props> = ({
  posture,
  network,
  packetStatus,
  routaStatus,
  vaultStatus,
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
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1.15rem' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '1rem' }}>
        <div>
          <h1 style={{ margin: 0, fontSize: '1.45rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <Shield size={22} color="#c0fd12" />
            <span>Overview</span>
          </h1>
          <p style={{ margin: '0.25rem 0 0', color: '#94a3b8', fontSize: '0.85rem' }}>
            {posture
              ? `Computer: ${posture.hostname} (${posture.os}) · Last checked ${new Date(posture.scanned_at).toLocaleTimeString()}`
              : 'Checking your computer security, network activity, and task board...'}
          </p>
        </div>

        <div style={{ display: 'flex', gap: '0.5rem', flexWrap: 'wrap' }}>
          <button className="btn" onClick={() => onNavigate('chat')}>
            <MessageSquare size={14} />
            <span>Open Chat</span>
          </button>
          <button className="btn" onClick={() => onNavigate('kanban')}>
            <Kanban size={14} />
            <span>Open Task Board</span>
          </button>
          <button className="btn btn-lime" onClick={onScan} disabled={scanning}>
            <RefreshCw size={15} />
            <span>{scanning ? 'Checking Security...' : 'Run Security Check'}</span>
          </button>
        </div>
      </div>

      {/* Offline-by-Default / Cloud Plan Status Banner */}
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
                ? 'Offline Mode — Everything Stays on Your Computer'
                : 'Cloud Plan Active — Quantum-Safe Encrypted Connection'}
            </div>
            <div style={{ fontSize: '0.8rem', color: '#cbd5e1', marginTop: '0.15rem' }}>
              {nefertitiExternal === 0
                ? 'No unexpected outside internet connections detected from Nefertiti.'
                : `${nefertitiExternal} outside connection(s) detected — review in Network Monitor.`}
            </div>
          </div>
        </div>
        <button className="btn" onClick={() => onNavigate('network')}>
          <Globe size={14} />
          <span>View Network Monitor</span>
        </button>
      </div>

      {/* Unified KPI Grid */}
      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(210px, 1fr))', gap: '0.9rem' }}>
        <div className="card">
          <div style={{ fontSize: '0.73rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            Security Score
          </div>
          <div style={{ fontSize: '1.75rem', fontWeight: 800, color: scoreColor, marginTop: '0.3rem' }}>
            {score}/100
          </div>
          <div style={{ fontSize: '0.77rem', color: '#94a3b8', marginTop: '0.2rem' }}>
            Firewall: {posture?.firewall.enabled === true ? 'ON' : posture?.firewall.enabled === false ? 'OFF' : 'Not checked'}
          </div>
        </div>

        <div className="card" style={{ cursor: 'pointer' }} onClick={() => onNavigate('network')}>
          <div style={{ fontSize: '0.73rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            Captured Network Activity
          </div>
          <div style={{ fontSize: '1.5rem', fontWeight: 800, marginTop: '0.35rem', color: '#38bdf8' }}>
            {(packetStatus?.buffered_count ?? 0).toLocaleString()}
          </div>
          <div style={{ fontSize: '0.77rem', color: '#94a3b8', marginTop: '0.2rem' }}>
            {packetStatus?.mode === 'RAW_PACKET' ? 'Full Traffic Capture' : 'Basic Connection View'} · {(packetStatus?.external_packets ?? 0).toLocaleString()} outside
          </div>
        </div>

        <div className="card" style={{ cursor: 'pointer' }} onClick={() => onNavigate('kanban')}>
          <div style={{ fontSize: '0.73rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            Task Board
          </div>
          <div style={{ fontSize: '1.25rem', fontWeight: 800, marginTop: '0.45rem', color: '#c0fd12' }}>
            {routaStatus?.mode === 'routa_sidecar' || routaStatus?.mode === 'routa_existing'
              ? 'READY'
              : 'OFFLINE READY'}
          </div>
          <div style={{ fontSize: '0.77rem', color: '#94a3b8', marginTop: '0.25rem' }}>
            Running privately on this PC
          </div>
        </div>

        <div className="card" style={{ cursor: 'pointer' }} onClick={() => onNavigate('vault')}>
          <div style={{ fontSize: '0.73rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            Password Vault
          </div>
          <div
            style={{
              fontSize: '1.25rem',
              fontWeight: 800,
              marginTop: '0.45rem',
              color: vaultStatus?.unlocked ? '#34d399' : '#fbbf24',
            }}
          >
            {vaultStatus?.unlocked
              ? `UNLOCKED (${vaultStatus.entry_count})`
              : vaultStatus?.initialized
              ? 'LOCKED'
              : 'NOT SET UP'}
          </div>
          <div style={{ fontSize: '0.77rem', color: '#94a3b8', marginTop: '0.25rem', display: 'flex', alignItems: 'center', gap: '0.3rem' }}>
            <KeyRound size={12} />
            <span>Saved only on this computer</span>
          </div>
        </div>

        <div className="card" style={{ cursor: 'pointer' }} onClick={() => onNavigate('findings')}>
          <div style={{ fontSize: '0.73rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            Security Alerts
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
          <div style={{ fontSize: '0.77rem', color: '#94a3b8', marginTop: '0.2rem' }}>
            {openLocal} on this PC{hiveStatus.connected ? ` · ${openHive} in cloud` : ''}
          </div>
        </div>
      </div>

      {/* Connected Cloud Summary */}
      {hiveStatus.connected && hiveOverview && (
        <div className="card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: '0.75rem' }}>
            <h2 style={{ margin: 0, fontSize: '1rem', display: 'flex', alignItems: 'center', gap: '0.45rem' }}>
              <Activity size={17} color="#a855f7" />
              <span>Cloud Plan Status</span>
            </h2>
            <button className="btn" onClick={() => onNavigate('hive')}>
              Manage Cloud Plan
            </button>
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '0.75rem', fontSize: '0.84rem' }}>
            <div style={{ padding: '0.75rem', borderRadius: '0.65rem', background: '#0b101b' }}>
              <div style={{ color: '#94a3b8', fontSize: '0.73rem' }}>CLOUD FEATURES</div>
              <div style={{ fontWeight: 700, marginTop: '0.2rem', color: hiveStatus.mcp_connected ? '#34d399' : '#fbbf24' }}>
                {hiveStatus.mcp_connected ? `READY (${hiveStatus.mcp_tool_count} tools)` : 'CONNECTING'}
              </div>
            </div>
            <div style={{ padding: '0.75rem', borderRadius: '0.65rem', background: '#0b101b' }}>
              <div style={{ color: '#94a3b8', fontSize: '0.73rem' }}>CLOUD HEALTH</div>
              <div style={{ fontWeight: 700, marginTop: '0.2rem', color: hiveOverview.queen_redundancy?.hive_paused ? '#f87171' : '#34d399' }}>
                {hiveOverview.queen_redundancy?.hive_paused ? 'PAUSED' : 'HEALTHY'}
              </div>
            </div>
            <div style={{ padding: '0.75rem', borderRadius: '0.65rem', background: '#0b101b' }}>
              <div style={{ color: '#94a3b8', fontSize: '0.73rem' }}>SECURITY STATUS</div>
              <div style={{ fontWeight: 700, marginTop: '0.2rem', color: hiveOverview.security_agent?.last_report?.vault_integrity_ok === false ? '#f87171' : '#34d399' }}>
                {hiveOverview.security_agent?.last_report?.vault_integrity_ok === false ? 'NEEDS ATTENTION' : 'PROTECTED'}
              </div>
            </div>
          </div>
        </div>
      )}

      {!hiveStatus.connected && (
        <div className="card" style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.75rem' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.65rem' }}>
            <Lock size={18} color="#94a3b8" />
            <div>
              <div style={{ fontWeight: 700, fontSize: '0.9rem' }}>Offline Mode — Cloud Plan Not Connected</div>
              <div style={{ fontSize: '0.8rem', color: '#94a3b8' }}>
                Keep using Nefertiti completely offline for free, or connect a Cloud Plan for faster private AI chat and cloud task processing.
              </div>
            </div>
          </div>
          <button className="btn" onClick={() => onNavigate('hive')}>
            <ShieldAlert size={14} />
            <span>Open Cloud Plan</span>
          </button>
        </div>
      )}
    </div>
  );
};
