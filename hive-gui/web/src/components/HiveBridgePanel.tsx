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
  HiveConnectionStatus,
  HiveOverviewData,
  HostedMcpCapabilities,
  SubscriptionKeyStatus,
} from '../types/security';

interface Props {
  settings: AppSettings;
  hiveStatus: HiveConnectionStatus;
  subKeyStatus: SubscriptionKeyStatus | null;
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

  const canConnect =
    !connecting &&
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
          <span>Paid Plan &amp; Post-Quantum Encrypted Bridge</span>
        </h1>
        <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.83rem' }}>
          Offline by default. Connecting a Paid Plan establishes an <strong>ML-KEM-768 (FIPS 203) + AES-256-GCM</strong> tunnel between your PC and Nefertiti servers for ephemeral Hosted Hive Mind execution &amp; API pass-through — purging 100% of user data post-processing.
        </p>
      </div>

      {/* Post-Quantum Tunnel Status Card */}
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
                ? `Post-Quantum Tunnel Active — ${pq.algorithm}`
                : `Post-Quantum Bridge Standby (${pq.algorithm})`}
            </div>
            <div style={{ fontSize: '0.78rem', color: '#cbd5e1', marginTop: '0.15rem' }}>
              {pq.active
                ? `Session ${pq.session_id_prefix}… · Ephemeral user-data purge enforced · Only sanitized new tools/agents retained server-side`
                : 'No outbound traffic until you connect using your Vault Product Key.'}
            </div>
          </div>
        </div>
        {hiveStatus.connected && (
          <button type="button" className="btn" onClick={onRekeyPq}>
            <RefreshCw size={14} />
            <span>Re-Key ML-KEM-768</span>
          </button>
        )}
      </div>

      {/* Vault Subscription Product Key Auto-Auth Status */}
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
            <strong>Local Vault Subscription Key Container: </strong>
            {subKeyStatus?.configured ? (
              <span style={{ color: '#6ee7b7' }}>
                Ready ({subKeyStatus.plan_tier} · {subKeyStatus.key_preview}) — click Connect below with blank key field to authenticate automatically.
              </span>
            ) : subKeyStatus?.vault_unlocked ? (
              <span style={{ color: '#fbbf24' }}>
                Vault unlocked, no Product Key stored yet. Paste one below or save it in Local Vault.
              </span>
            ) : (
              <span style={{ color: '#94a3b8' }}>
                Vault is locked — unlock Local Vault to auto-load your Product Key, or paste a key below.
              </span>
            )}
          </div>
        </div>
        <button type="button" className="btn" style={{ padding: '0.35rem 0.7rem', fontSize: '0.77rem' }} onClick={() => onNavigate('vault')}>
          <KeyRound size={13} />
          <span>Open Local Vault</span>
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
            {hiveStatus.connected
              ? `● PAID PLAN ACTIVE (${hiveStatus.auth_mode === 'vault_product_key' ? 'VAULT PRODUCT KEY' : 'BEARER'})`
              : '● OFFLINE BY DEFAULT (LOCAL-ONLY)'}
          </span>
          {hiveStatus.last_sync && (
            <span style={{ fontSize: '0.78rem', color: '#94a3b8' }}>
              Last sync: {new Date(hiveStatus.last_sync).toLocaleTimeString()}
            </span>
          )}
        </div>

        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(260px, 1fr))', gap: '0.75rem' }}>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Hosted Nefertiti Server URL</span>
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
              Product Key / Token{' '}
              {subKeyStatus?.configured ? '(optional — using Vault key automatically)' : '(saved in RAM / Vault)'}
            </span>
            <input
              type="password"
              value={authToken}
              onChange={(e) => setAuthToken(e.target.value)}
              placeholder={
                subKeyStatus?.configured
                  ? `Leave blank to use ${subKeyStatus.key_preview}`
                  : 'NFRT-PRO-... or Bearer token'
              }
              disabled={hiveStatus.connected}
            />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Hosted No-Logs LLM API Pass-Through URL (optional)</span>
            <input
              type="text"
              value={hostedLlmApiUrl}
              onChange={(e) => setHostedLlmApiUrl(e.target.value)}
              placeholder="<server>/api/pq/chat"
              disabled={hiveStatus.connected}
            />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Hosted Hive Mind MCP URL (optional)</span>
            <input
              type="text"
              value={hostedMcpUrl}
              onChange={(e) => setHostedMcpUrl(e.target.value)}
              placeholder="<server>/api/pq/mcp"
              disabled={hiveStatus.connected}
            />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Hosted FIFO Queue Endpoint (optional)</span>
            <input
              type="text"
              value={hostedFifoQueueUrl}
              onChange={(e) => setHostedFifoQueueUrl(e.target.value)}
              placeholder="<server>/api/pq/fifo/enqueue"
              disabled={hiveStatus.connected}
            />
          </label>
        </div>

        <div style={{ display: 'flex', gap: '0.55rem', flexWrap: 'wrap' }}>
          {!hiveStatus.connected ? (
            <>
              <button type="submit" className="btn btn-lime" disabled={!canConnect}>
                <Lock size={14} />
                <span>{connecting ? 'Establishing ML-KEM-768 Tunnel...' : 'Establish Post-Quantum Paid Bridge'}</span>
              </button>
              <button type="button" className="btn" disabled={connecting} onClick={onActivateTrial}>
                <KeyRound size={14} color="#c0fd12" />
                <span>Start Anonymous 14-Day Free Trial</span>
              </button>
            </>
          ) : (
            <>
              <button type="button" className="btn btn-lime" onClick={onSyncMcp}>
                <Cpu size={14} />
                <span>Sync Hosted MCP Capabilities</span>
              </button>
              <button type="button" className="btn" onClick={onRefreshOverview}>
                <RefreshCw size={14} />
                <span>Refresh Hive Telemetry</span>
              </button>
              <button type="button" className="btn btn-danger" onClick={onDisconnect}>
                <Unlink size={14} />
                <span>Disconnect &amp; Wipe PQ Keys</span>
              </button>
            </>
          )}
        </div>
      </form>

      {/* Hosted Hive Mind MCP Capabilities */}
      {hiveStatus.connected && (
        <div className="card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: '0.65rem' }}>
            <h2 style={{ margin: 0, fontSize: '0.96rem', display: 'flex', alignItems: 'center', gap: '0.45rem' }}>
              <Cpu size={16} color="#38bdf8" />
              <span>Hosted Hive Mind MCP Capability Context (For Local Routa)</span>
            </h2>
            <span className="pill" style={{ background: mcpCaps?.connected ? 'rgba(52,211,153,0.16)' : 'rgba(251,191,36,0.16)', color: mcpCaps?.connected ? '#6ee7b7' : '#fbbf24' }}>
              {mcpCaps?.connected ? `${mcpCaps.tools.length} Tools Discovered` : 'MCP Offline / Pending'}
            </span>
          </div>
          {mcpCaps?.error && (
            <div style={{ fontSize: '0.8rem', color: '#fde68a', marginBottom: '0.5rem' }}>
              MCP note: {mcpCaps.error}
            </div>
          )}
          {mcpCaps && mcpCaps.tools.length > 0 ? (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '0.55rem' }}>
              {mcpCaps.tools.map((t) => (
                <div key={t.name} style={{ padding: '0.6rem', borderRadius: '0.55rem', background: '#0b101b', border: '1px solid rgba(148,163,184,0.16)' }}>
                  <div style={{ fontFamily: 'ui-monospace, monospace', fontWeight: 700, fontSize: '0.78rem', color: '#c0fd12' }}>
                    {t.name}
                  </div>
                  <div style={{ fontSize: '0.74rem', color: '#94a3b8', marginTop: '0.2rem' }}>
                    {t.description || 'Hosted Hive Mind MCP tool'}
                  </div>
                </div>
              ))}
            </div>
          ) : (
            <div style={{ fontSize: '0.8rem', color: '#94a3b8' }}>
              No MCP tools reported yet. Click <strong>Sync Hosted MCP Capabilities</strong> once your Hosted Hive Mind MCP endpoint is online.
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
