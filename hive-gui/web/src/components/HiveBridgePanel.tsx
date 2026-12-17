import React, { useState } from 'react';
import {
  Activity,
  Cpu,
  KeyRound,
  Link2,
  Lock,
  RefreshCw,
  ShieldCheck,
  Unlink,
} from 'lucide-react';
import type {
  AppSettings,
  AppTab,
  GuardrailsIntegrityStatus,
  HiveConnectionStatus,
  HiveOverviewData,
  HostedMcpCapabilities,
  SubscriptionKeyStatus,
} from '../types/security';

interface Props {
  settings: AppSettings;
  hiveStatus: HiveConnectionStatus;
  subKeyStatus: SubscriptionKeyStatus | null;
  guardrailsIntegrity?: GuardrailsIntegrityStatus | null;
  hiveOverview: HiveOverviewData | null;
  mcpCaps: HostedMcpCapabilities | null;
  connecting: boolean;
  onConnect: (params: {
    backendUrl: string;
    authToken?: string;
    hostedLlmApiUrl?: string;
    hostedMcpUrl?: string;
    hostedFifoQueueUrl?: string;
  }) => Promise<void>;
  onActivateTrial: () => Promise<void>;
  onDisconnect: () => Promise<void>;
  onRekeyPq: () => Promise<void>;
  onSyncMcp: () => Promise<void>;
  onRefreshOverview: () => Promise<void>;
  onNavigate: (tab: AppTab) => void;
}

export const HiveBridgePanel: React.FC<Props> = ({
  settings,
  hiveStatus,
  subKeyStatus,
  guardrailsIntegrity,
  hiveOverview,
  mcpCaps,
  connecting,
  onConnect,
  onActivateTrial,
  onDisconnect,
  onRekeyPq,
  onSyncMcp,
  onRefreshOverview,
  onNavigate,
}) => {
  const [backendUrl, setBackendUrl] = useState(
    hiveStatus.backend_url || settings.hive_backend_url || 'https://www.nefertitiai.com'
  );
  const [hostedLlmApiUrl, setHostedLlmApiUrl] = useState(settings.hosted_llm_api_url || '');
  const [hostedMcpUrl, setHostedMcpUrl] = useState(settings.hosted_mcp_url || '');
  const [hostedFifoQueueUrl, setHostedFifoQueueUrl] = useState(settings.hosted_fifo_queue_url || '');
  const [authToken, setAuthToken] = useState('');

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    await onConnect({
      backendUrl,
      authToken: authToken.trim() || undefined,
      hostedLlmApiUrl,
      hostedMcpUrl,
      hostedFifoQueueUrl,
    });
    setAuthToken('');
  };

  const guardrailsBlocked = Boolean(guardrailsIntegrity && !guardrailsIntegrity.verified);

  const canConnect =
    !connecting &&
    !guardrailsBlocked &&
    backendUrl.trim().length > 0 &&
    (authToken.trim().length > 0 || Boolean(subKeyStatus?.configured));

  const pq = hiveStatus.pq_tunnel;
  const queen = hiveOverview?.queen_redundancy;
  const remediations = queen?.remediations ?? [];

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1.1rem' }}>
      <div>
        <h1 style={{ margin: 0, fontSize: '1.35rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
          <Link2 size={21} color="#c0fd12" />
          <span>Cloud Plan</span>
        </h1>
        <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.83rem' }}>
          Offline by default. Connect a Cloud Plan for faster private AI chat and cloud task processing — protected with quantum-safe encryption, and your data is deleted immediately after processing.
        </p>
      </div>

      {/* Guardrails Tamper / Paid Plan Incompatibility Warning */}
      {guardrailsBlocked && (
        <div
          className="card"
          style={{
            borderColor: 'rgba(248, 113, 113, 0.55)',
            background: 'rgba(127, 29, 29, 0.28)',
            color: '#fecaca',
            fontSize: '0.82rem',
            lineHeight: 1.5,
          }}
        >
          <strong>Paid Plan Unavailable — NeMo Guardrails Integrity Failed:</strong>{' '}
          {guardrailsIntegrity?.reason ?? 'Bundled NeMo Guardrails files were removed or modified.'} Removing or modifying Guardrails violates Nefertiti&apos;s Terms of Service and makes this installation incompatible with the Paid Plan.
        </div>
      )}

      {/* Encryption Status Card */}
      <div
        className="card"
        style={{
          borderColor: pq.active ? 'rgba(52,211,153,0.48)' : 'rgba(148,163,184,0.22)',
          background: pq.active ? 'rgba(6,78,59,0.2)' : 'var(--bg-panel)',
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: '0.75rem',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: '0.65rem' }}>
          <Lock size={19} color={pq.active ? '#34d399' : '#94a3b8'} />
          <div>
            <div style={{ fontWeight: 800, fontSize: '0.9rem', color: pq.active ? '#6ee7b7' : '#f8fafc' }}>
              {pq.active
                ? 'Quantum-Safe Encryption Active'
                : 'Offline — No Cloud Connection'}
            </div>
            <div style={{ fontSize: '0.78rem', color: '#cbd5e1', marginTop: '0.15rem' }}>
              {pq.active
                ? 'Your messages and tasks are encrypted end-to-end and deleted from the server right after processing.'
                : 'Nothing leaves your computer until you connect a product key or start a free 7-day trial.'}
            </div>
          </div>
        </div>
        {hiveStatus.connected && (
          <button type="button" className="btn" onClick={onRekeyPq}>
            <RefreshCw size={14} />
            <span>Refresh Encryption Key</span>
          </button>
        )}
      </div>

      {/* Vault Subscription Key Auto-Auth Status */}
      <div
        className="card"
        style={{
          padding: '0.75rem 0.95rem',
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: '0.6rem',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: '0.55rem', fontSize: '0.82rem' }}>
          <KeyRound size={16} color={subKeyStatus?.configured ? '#c0fd12' : '#fbbf24'} />
          <div>
            <strong>Saved Subscription Key: </strong>
            {subKeyStatus?.configured ? (
              <span style={{ color: '#6ee7b7' }}>
                Ready ({subKeyStatus.plan_tier} · {subKeyStatus.key_preview}) — click Connect below.
              </span>
            ) : subKeyStatus?.vault_unlocked ? (
              <span style={{ color: '#fbbf24' }}>
                No key saved yet. Paste a key below or start a free 7-day trial.
              </span>
            ) : (
              <span style={{ color: '#94a3b8' }}>
                Password Vault is locked — unlock it to use your saved key, or paste a key below.
              </span>
            )}
          </div>
        </div>
        <button type="button" className="btn" style={{ padding: '0.35rem 0.7rem', fontSize: '0.77rem' }} onClick={() => onNavigate('vault')}>
          <KeyRound size={13} />
          <span>Open Password Vault</span>
        </button>
      </div>

      {/* Connection Form */}
      <form className="card" onSubmit={handleSubmit} style={{ display: 'flex', flexDirection: 'column', gap: '0.8rem' }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.5rem' }}>
          <span
            className="pill"
            style={{
              background: hiveStatus.connected ? 'rgba(52,211,153,0.16)' : 'rgba(148,163,184,0.16)',
              border: `1px solid ${hiveStatus.connected ? 'rgba(52,211,153,0.45)' : 'rgba(148,163,184,0.35)'}`,
              color: hiveStatus.connected ? '#6ee7b7' : '#cbd5e1',
            }}
          >
            {hiveStatus.connected ? '● CLOUD PLAN CONNECTED' : '● OFFLINE MODE'}
          </span>
          {hiveStatus.last_sync && (
            <span style={{ fontSize: '0.78rem', color: '#94a3b8' }}>
              Last synced: {new Date(hiveStatus.last_sync).toLocaleTimeString()}
            </span>
          )}
        </div>

        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(260px, 1fr))', gap: '0.75rem' }}>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Nefertiti Server Address</span>
            <input
              type="text"
              value={backendUrl}
              onChange={(e) => setBackendUrl(e.target.value)}
              placeholder="https://www.nefertitiai.com"
              disabled={hiveStatus.connected}
            />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>
              Product Key{' '}
              {subKeyStatus?.configured ? '(optional — using saved Vault key)' : '(paste your subscription or trial key)'}
            </span>
            <input
              type="password"
              value={authToken}
              onChange={(e) => setAuthToken(e.target.value)}
              placeholder={
                subKeyStatus?.configured
                  ? `Leave blank to use ${subKeyStatus.key_preview}`
                  : 'NFRT-...'
              }
              disabled={hiveStatus.connected}
            />
          </label>
        </div>

        <details style={{ fontSize: '0.78rem', color: '#94a3b8' }}>
          <summary style={{ cursor: 'pointer', userSelect: 'none' }}>Advanced Custom Server Paths (Optional)</summary>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(240px, 1fr))', gap: '0.65rem', marginTop: '0.65rem' }}>
            <label style={{ display: 'flex', flexDirection: 'column', gap: '0.25rem' }}>
              <span>Custom Chat URL</span>
              <input
                type="text"
                value={hostedLlmApiUrl}
                onChange={(e) => setHostedLlmApiUrl(e.target.value)}
                placeholder="<server>/api/pq/chat"
                disabled={hiveStatus.connected}
              />
            </label>
            <label style={{ display: 'flex', flexDirection: 'column', gap: '0.25rem' }}>
              <span>Custom Capabilities URL</span>
              <input
                type="text"
                value={hostedMcpUrl}
                onChange={(e) => setHostedMcpUrl(e.target.value)}
                placeholder="<server>/api/pq/mcp"
                disabled={hiveStatus.connected}
              />
            </label>
            <label style={{ display: 'flex', flexDirection: 'column', gap: '0.25rem' }}>
              <span>Custom Task Queue URL</span>
              <input
                type="text"
                value={hostedFifoQueueUrl}
                onChange={(e) => setHostedFifoQueueUrl(e.target.value)}
                placeholder="<server>/api/pq/fifo/enqueue"
                disabled={hiveStatus.connected}
              />
            </label>
          </div>
        </details>

        <div style={{ display: 'flex', gap: '0.55rem', flexWrap: 'wrap' }}>
          {!hiveStatus.connected ? (
            <>
              <button type="submit" className="btn btn-lime" disabled={!canConnect}>
                <Lock size={14} />
                <span>{connecting ? 'Connecting...' : 'Connect Cloud Plan'}</span>
              </button>
              <button type="button" className="btn" disabled={connecting} onClick={onActivateTrial}>
                <KeyRound size={14} color="#c0fd12" />
                <span>Get 7-Day Trial / Subscribe on Website</span>
              </button>
            </>
          ) : (
            <>
              <button type="button" className="btn btn-lime" onClick={onSyncMcp}>
                <Cpu size={14} />
                <span>Refresh Cloud Features</span>
              </button>
              <button type="button" className="btn" onClick={onRefreshOverview}>
                <RefreshCw size={14} />
                <span>Refresh Status</span>
              </button>
              <button type="button" className="btn btn-danger" onClick={onDisconnect}>
                <Unlink size={14} />
                <span>Disconnect (Go Offline)</span>
              </button>
            </>
          )}
        </div>
      </form>

      {/* Available Cloud Capabilities */}
      {hiveStatus.connected && (
        <div className="card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: '0.65rem' }}>
            <h2 style={{ margin: 0, fontSize: '0.96rem', display: 'flex', alignItems: 'center', gap: '0.45rem' }}>
              <Cpu size={16} color="#38bdf8" />
              <span>Available Cloud Features</span>
            </h2>
            <span className="pill" style={{ background: mcpCaps?.connected ? 'rgba(52,211,153,0.16)' : 'rgba(251,191,36,0.16)', color: mcpCaps?.connected ? '#6ee7b7' : '#fbbf24' }}>
              {mcpCaps?.connected ? `${mcpCaps.tools.length} Ready` : 'Connecting'}
            </span>
          </div>
          {mcpCaps?.error && (
            <div style={{ fontSize: '0.8rem', color: '#fde68a', marginBottom: '0.5rem' }}>
              Note: {mcpCaps.error}
            </div>
          )}
          {mcpCaps && mcpCaps.tools.length > 0 ? (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '0.55rem' }}>
              {mcpCaps.tools.map((t) => (
                <div key={t.name} style={{ padding: '0.6rem', borderRadius: '0.55rem', background: '#0b101b', border: '1px solid rgba(148,163,184,0.16)' }}>
                  <div style={{ fontWeight: 700, fontSize: '0.8rem', color: '#c0fd12' }}>
                    {t.name.replace(/_/g, ' ')}
                  </div>
                  <div style={{ fontSize: '0.74rem', color: '#94a3b8', marginTop: '0.2rem' }}>
                    {t.description || 'Cloud assistant capability'}
                  </div>
                </div>
              ))}
            </div>
          ) : (
            <div style={{ fontSize: '0.8rem', color: '#94a3b8' }}>
              Click <strong>Refresh Cloud Features</strong> to check available cloud tools.
            </div>
          )}
        </div>
      )}

      {/* Hive Mesh Redundancy & Remediation History */}
      {hiveStatus.connected && hiveOverview && (
        <div className="card">
          <h2 style={{ margin: '0 0 0.75rem', fontSize: '0.96rem', display: 'flex', alignItems: 'center', gap: '0.45rem' }}>
            <ShieldCheck size={16} color="#a855f7" />
            <span>Queen Redundancy &amp; Security Oversight</span>
          </h2>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(175px, 1fr))', gap: '0.65rem', fontSize: '0.8rem' }}>
            <div style={{ padding: '0.7rem', borderRadius: '0.6rem', background: '#0b101b' }}>
              <div style={{ color: '#94a3b8', fontSize: '0.72rem' }}>ESCALATION</div>
              <div style={{ fontWeight: 700, marginTop: '0.2rem' }}>{queen?.escalation_level || 'NORMAL'}</div>
            </div>
            <div style={{ padding: '0.7rem', borderRadius: '0.6rem', background: '#0b101b' }}>
              <div style={{ color: '#94a3b8', fontSize: '0.72rem' }}>HIVE MONITOR</div>
              <div style={{ fontWeight: 700, marginTop: '0.2rem' }}>{(queen?.hive_monitor_status || 'unknown').toUpperCase()}</div>
            </div>
            <div style={{ padding: '0.7rem', borderRadius: '0.6rem', background: '#0b101b' }}>
              <div style={{ color: '#94a3b8', fontSize: '0.72rem' }}>SECURITY AGENT</div>
              <div style={{ fontWeight: 700, marginTop: '0.2rem' }}>{(queen?.security_monitor_status || 'unknown').toUpperCase()}</div>
            </div>
            <div style={{ padding: '0.7rem', borderRadius: '0.6rem', background: '#0b101b' }}>
              <div style={{ color: '#94a3b8', fontSize: '0.72rem' }}>QUEEN TAKEOVERS</div>
              <div style={{ fontWeight: 700, marginTop: '0.2rem' }}>{queen?.queen_takeover_count ?? 0}</div>
            </div>
          </div>

          {remediations.length > 0 && (
            <div style={{ marginTop: '0.85rem', display: 'flex', flexDirection: 'column', gap: '0.4rem' }}>
              <div style={{ fontSize: '0.78rem', fontWeight: 700, color: '#cbd5e1', display: 'flex', alignItems: 'center', gap: '0.35rem' }}>
                <Activity size={13} color="#38bdf8" />
                <span>Recent Queen Remediation Events</span>
              </div>
              {remediations.slice(0, 6).map((r) => (
                <div key={r.id} style={{ padding: '0.5rem 0.7rem', borderRadius: '0.55rem', background: '#0b101b', fontSize: '0.77rem', display: 'flex', justifyContent: 'space-between', gap: '0.5rem' }}>
                  <span>
                    <strong style={{ color: r.success ? '#6ee7b7' : '#fca5a5' }}>{r.success ? '✓' : '✗'}</strong>{' '}
                    <strong>{r.failed_agent}</strong> via <code>{r.remediation_path}</code> — {r.summary}
                  </span>
                  <span style={{ color: '#64748b', whiteSpace: 'nowrap' }}>{new Date(r.timestamp).toLocaleTimeString()}</span>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
};
