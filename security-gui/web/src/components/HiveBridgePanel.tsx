import React, { useState } from 'react';
import { Activity, Link2, RefreshCw, Unlink } from 'lucide-react';
import type { HiveConnectionStatus, HiveOverviewData } from '../types/security';

interface Props {
  hiveStatus: HiveConnectionStatus;
  hiveOverview: HiveOverviewData | null;
  connecting: boolean;
  onConnect: (backendUrl: string, authToken: string) => void;
  onDisconnect: () => void;
  onRefreshOverview: () => void;
}

export const HiveBridgePanel: React.FC<Props> = ({
  hiveStatus,
  hiveOverview,
  connecting,
  onConnect,
  onDisconnect,
  onRefreshOverview,
}) => {
  const [backendUrl, setBackendUrl] = useState(hiveStatus.backend_url || 'http://127.0.0.1:42617');
  const [authToken, setAuthToken] = useState('');

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    onConnect(backendUrl.trim(), authToken.trim());
  };

  const queen = hiveOverview?.queen_redundancy;
  const remediations = queen?.remediations ?? [];

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1.1rem' }}>
      <div>
        <h1 style={{ margin: 0, fontSize: '1.4rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
          <Link2 size={20} color="#c0fd12" />
          <span>Hive Bridge &amp; Queen Oversight</span>
        </h1>
        <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.84rem' }}>
          Optional opt-in bridge to your local or cloud Nefertiti Hive for Vault-gated remediation delegation
        </p>
      </div>

      <form className="card" onSubmit={handleSubmit} style={{ display: 'flex', flexDirection: 'column', gap: '0.85rem' }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.5rem' }}>
          <strong style={{ fontSize: '0.94rem' }}>
            Status:{' '}
            <span style={{ color: hiveStatus.connected ? '#34d399' : '#94a3b8' }}>
              {hiveStatus.connected ? 'CONNECTED' : 'LOCAL-ONLY (DISCONNECTED)'}
            </span>
          </strong>
          {hiveStatus.connected && (
            <div style={{ display: 'flex', gap: '0.5rem' }}>
              <button type="button" className="btn" onClick={onRefreshOverview}>
                <RefreshCw size={14} />
                <span>Refresh Mesh</span>
              </button>
              <button type="button" className="btn btn-danger" onClick={onDisconnect}>
                <Unlink size={14} />
                <span>Return to Local-Only</span>
              </button>
            </div>
          )}
        </div>

        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(260px, 1fr))', gap: '0.75rem' }}>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#94a3b8' }}>
            <span>Nefertiti Backend URL</span>
            <input
              type="text"
              value={backendUrl}
              onChange={(e) => setBackendUrl(e.target.value)}
              placeholder="http://127.0.0.1:42617"
            />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#94a3b8' }}>
            <span>Bearer JWT Token (RAM only — never written to disk)</span>
            <input
              type="password"
              value={authToken}
              onChange={(e) => setAuthToken(e.target.value)}
              placeholder="Paste session JWT token"
            />
          </label>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: '0.75rem', flexWrap: 'wrap' }}>
          <button type="submit" className="btn btn-lime" disabled={connecting || !backendUrl.trim() || !authToken.trim()}>
            <Link2 size={14} />
            <span>{connecting ? 'Connecting...' : hiveStatus.connected ? 'Reconnect Bridge' : 'Connect to Hive'}</span>
          </button>
          {hiveStatus.last_sync && (
            <span style={{ fontSize: '0.76rem', color: '#94a3b8' }}>
              Last synced: {new Date(hiveStatus.last_sync).toLocaleTimeString()}
            </span>
          )}
        </div>

        {hiveStatus.error && (
          <div style={{ color: '#fca5a5', fontSize: '0.82rem' }}>{hiveStatus.error}</div>
        )}
      </form>

      {hiveStatus.connected && hiveOverview && (
        <div className="card">
          <h2 style={{ margin: '0 0 0.75rem', fontSize: '1rem', display: 'flex', alignItems: 'center', gap: '0.45rem' }}>
            <Activity size={17} color="#a855f7" />
            <span>Queen Oversight &amp; Remediation History</span>
          </h2>

          {remediations.length > 0 && (
            <div style={{ display: 'flex', flexDirection: 'column', gap: '0.5rem', marginBottom: '0.85rem' }}>
              {remediations
                .slice()
                .reverse()
                .map((rem) => (
                  <div
                    key={rem.id}
                    style={{
                      padding: '0.65rem 0.8rem',
                      borderRadius: '0.6rem',
                      background: '#0b101b',
                      border: `1px solid ${rem.success ? 'rgba(52,211,153,0.35)' : 'rgba(248,113,113,0.4)'}`,
                      fontSize: '0.8rem',
                    }}
                  >
                    <strong style={{ color: rem.success ? '#6ee7b7' : '#fca5a5' }}>
                      {rem.success ? 'RESOLVED' : 'FAILED'} · {rem.failed_agent} ({rem.remediation_path})
                    </strong>
                    <div style={{ color: '#cbd5e1', marginTop: '0.2rem' }}>{rem.summary}</div>
                  </div>
                ))}
            </div>
          )}

          {(queen?.queen_logs ?? []).length === 0 ? (
            <div style={{ fontSize: '0.82rem', color: '#94a3b8' }}>No Queen takeover logs recorded.</div>
          ) : (
            <div
              style={{
                fontFamily: 'ui-monospace, monospace',
                fontSize: '0.76rem',
                background: '#090c14',
                padding: '0.75rem',
                borderRadius: '0.6rem',
                maxHeight: '220px',
                overflowY: 'auto',
                lineHeight: 1.5,
              }}
            >
              {(queen?.queen_logs ?? []).map((line, i) => (
                <div key={i}>{line}</div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
};
