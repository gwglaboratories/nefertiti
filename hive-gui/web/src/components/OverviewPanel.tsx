import React, { useState } from 'react';
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Download,
  Globe,
  Kanban,
  KeyRound,
  Lock,
  MessageSquare,
  RefreshCw,
  Shield,
  ShieldAlert,
  ShieldCheck,
  X,
} from 'lucide-react';
import type {
  AppTab,
  HiveConnectionStatus,
  HiveOverviewData,
  LocalEnginesSnapshot,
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
  enginesStatus: LocalEnginesSnapshot | null;
  vaultStatus: VaultStatus | null;
  hiveStatus: HiveConnectionStatus;
  hiveOverview: HiveOverviewData | null;
  scanning: boolean;
  onScan: () => void;
  onStartLayaDownload: () => void;
  onCancelLayaDownload: () => void;
  onOpenQuickStart: () => void;
  passiveAlertCount: number;
  onNavigate: (tab: AppTab) => void;
}

export const OverviewPanel: React.FC<Props> = ({
  posture,
  network,
  packetStatus,
  routaStatus,
  enginesStatus,
  vaultStatus,
  hiveStatus,
  hiveOverview,
  scanning,
  onScan,
  onStartLayaDownload,
  onCancelLayaDownload,
  onOpenQuickStart,
  passiveAlertCount,
  onNavigate,
}) => {
  const [dismissedModelBanner, setDismissedModelBanner] = useState(false);
  const layaModel = enginesStatus?.laya_model ?? null;
  const guardrailsIntegrity = enginesStatus?.guardrails_integrity ?? null;
  const formatMb = (bytes: number) => `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  const score = posture?.posture_score ?? 100;
  const scoreColor = score >= 85 ? '#34d399' : score >= 60 ? '#fbbf24' : '#f87171';
  const openLocal = (posture?.findings ?? []).filter((f) => f.status !== 'remediated').length;
  const openHive = (hiveOverview?.security_agent?.findings ?? []).filter(
    (f) => f.status !== 'remediated'
  ).length;
  const totalOpenAlerts = openLocal + openHive + passiveAlertCount;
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
          <button className="btn" onClick={onOpenQuickStart}>
            <ShieldCheck size={14} color="#c0fd12" />
            <span>Quick Start</span>
          </button>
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

      {/* Guardrails Tamper / Paid Plan Incompatibility Alert */}
      {guardrailsIntegrity && !guardrailsIntegrity.verified && (
        <div
          className="card"
          style={{
            borderColor: 'rgba(248, 113, 113, 0.55)',
            background: 'rgba(127, 29, 29, 0.28)',
            display: 'flex',
            alignItems: 'flex-start',
            gap: '0.7rem',
          }}
        >
          <ShieldAlert size={20} color="#f87171" style={{ flexShrink: 0, marginTop: '2px' }} />
          <div>
            <div style={{ fontWeight: 800, fontSize: '0.9rem', color: '#fecaca' }}>
              NeMo Guardrails Integrity Failed — Paid Plan Incompatible
            </div>
            <div style={{ fontSize: '0.79rem', color: '#fca5a5', marginTop: '0.15rem', lineHeight: 1.45 }}>
              {guardrailsIntegrity.reason ?? 'Bundled NeMo Guardrails files were removed or modified.'}{' '}
              Removing or modifying Guardrails violates Nefertiti&apos;s Terms of Service and disables Paid Plan access. Reinstall the official package to restore compatibility.
            </div>
          </div>
        </div>
      )}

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
              color: totalOpenAlerts === 0 ? '#34d399' : '#fbbf24',
            }}
          >
            {totalOpenAlerts}
          </div>
          <div style={{ fontSize: '0.77rem', color: '#94a3b8', marginTop: '0.2rem' }}>
            {openLocal} scan{passiveAlertCount > 0 ? ` · ${passiveAlertCount} live passive` : ' · passive scan active'}{hiveStatus.connected ? ` · ${openHive} cloud` : ''}
          </div>
        </div>

        <div className="card" style={{ cursor: 'pointer' }} onClick={() => onNavigate('settings')}>
          <div style={{ fontSize: '0.73rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            NeMo Guardrails
          </div>
          <div
            style={{
              fontSize: '1.15rem',
              fontWeight: 800,
              marginTop: '0.45rem',
              color:
                guardrailsIntegrity && !guardrailsIntegrity.verified
                  ? '#f87171'
                  : enginesStatus?.guardrails.running
                  ? '#34d399'
                  : '#94a3b8',
            }}
          >
            {guardrailsIntegrity && !guardrailsIntegrity.verified
              ? 'TAMPERED'
              : enginesStatus?.guardrails.running
              ? 'READY · VERIFIED'
              : 'VERIFIED'}
          </div>
          <div style={{ fontSize: '0.75rem', color: '#94a3b8', marginTop: '0.25rem', display: 'flex', alignItems: 'center', gap: '0.3rem' }}>
            <ShieldCheck size={12} color={guardrailsIntegrity && !guardrailsIntegrity.verified ? '#f87171' : '#34d399'} />
            <span>
              {guardrailsIntegrity && !guardrailsIntegrity.verified
                ? 'Paid Plan disabled (ToS)'
                : enginesStatus?.guardrails.detail ?? 'Bundled safety filter (required for Paid Plan)'}
            </span>
          </div>
        </div>

        <div className="card" style={{ cursor: 'pointer' }} onClick={() => onNavigate('settings')}>
          <div style={{ fontSize: '0.73rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            Laya Decision Engine
          </div>
          <div
            style={{
              fontSize: '1.2rem',
              fontWeight: 800,
              marginTop: '0.45rem',
              color: enginesStatus?.laya.engine_ready
                ? '#c0fd12'
                : enginesStatus?.laya.running
                ? '#38bdf8'
                : '#94a3b8',
            }}
          >
            {enginesStatus?.laya.engine_ready
              ? 'NEURAL READY'
              : enginesStatus?.laya.running
              ? 'CACHE MODE'
              : 'STANDBY'}
          </div>
          <div style={{ fontSize: '0.75rem', color: '#94a3b8', marginTop: '0.25rem', display: 'flex', alignItems: 'center', gap: '0.3rem' }}>
            <Cpu size={12} />
            <span>
              {layaModel?.installed
                ? 'Local model installed'
                : 'Offline heuristics (opt-in model available)'}
            </span>
          </div>
        </div>

        <div className="card" style={{ cursor: 'pointer' }} onClick={() => onNavigate('settings')}>
          <div style={{ fontSize: '0.73rem', color: '#94a3b8', textTransform: 'uppercase' }}>
            Research API (T2/T2.5)
          </div>
          <div
            style={{
              fontSize: '1.2rem',
              fontWeight: 800,
              marginTop: '0.45rem',
              color: enginesStatus?.research?.running ? '#38bdf8' : '#94a3b8',
            }}
          >
            {enginesStatus?.research?.running ? 'READY' : 'STANDBY'}
          </div>
          <div style={{ fontSize: '0.75rem', color: '#94a3b8', marginTop: '0.25rem', display: 'flex', alignItems: 'center', gap: '0.3rem' }}>
            <Globe size={12} />
            <span>{enginesStatus?.research?.detail ?? 'Opt-in web retrieval for T2 / T2.5'}</span>
          </div>
        </div>
      </div>

      {/* Opt-In Background Laya Neural Model Download Banner (Strictly Offline Until Clicked) */}
      {layaModel && !layaModel.installed && !dismissedModelBanner && (
        <div
          className="card"
          style={{
            borderColor: 'rgba(56, 189, 248, 0.38)',
            background: 'rgba(15, 23, 42, 0.72)',
            display: 'flex',
            flexDirection: 'column',
            gap: '0.65rem',
          }}
        >
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.75rem' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: '0.65rem' }}>
              <Download size={18} color="#38bdf8" />
              <div>
                <div style={{ fontWeight: 700, fontSize: '0.9rem', color: '#f8fafc' }}>
                  {layaModel.downloading
                    ? `Downloading Laya Neural Model (${layaModel.state})...`
                    : 'Optional: Download Laya Local Neural Model (~804 MB)'}
                </div>
                <div style={{ fontSize: '0.79rem', color: '#94a3b8', marginTop: '0.12rem' }}>
                  {layaModel.downloading
                    ? `${formatMb(layaModel.downloaded_bytes)}${layaModel.total_bytes ? ` / ${formatMb(layaModel.total_bytes)}` : ''} · ${layaModel.percent.toFixed(1)}%${layaModel.speed_mbps > 0 ? ` · ${layaModel.speed_mbps.toFixed(1)} MB/s` : ''}`
                    : 'Downloads in the background from Hugging Face (convaiinnovations/laya) or your custom release URL into local app data (resumable, stays offline until you click).'}
                </div>
              </div>
            </div>

            <div style={{ display: 'flex', gap: '0.45rem', flexWrap: 'wrap' }}>
              {layaModel.downloading ? (
                <button className="btn btn-danger" onClick={onCancelLayaDownload}>
                  <X size={14} />
                  <span>Pause / Cancel</span>
                </button>
              ) : (
                <>
                  <button className="btn btn-lime" onClick={onStartLayaDownload}>
                    <Download size={14} />
                    <span>
                      {layaModel.downloaded_bytes > 0 ? 'Resume Background Download' : 'Download in Background'}
                    </span>
                  </button>
                  <button className="btn" onClick={() => setDismissedModelBanner(true)}>
                    <span>Stay Offline</span>
                  </button>
                </>
              )}
            </div>
          </div>

          {layaModel.downloading && (
            <div style={{ height: '7px', width: '100%', borderRadius: '999px', background: '#1e293b', overflow: 'hidden' }}>
              <div
                style={{
                  height: '100%',
                  width: `${Math.max(2, Math.min(100, layaModel.percent))}%`,
                  background: 'linear-gradient(90deg, #38bdf8, #c0fd12)',
                  transition: 'width 200ms ease',
                }}
              />
            </div>
          )}
        </div>
      )}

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
