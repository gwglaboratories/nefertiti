import React, { useMemo, useState } from 'react';
import { AlertTriangle, CheckCircle2, Download, RefreshCw, Wrench } from 'lucide-react';
import type { HiveConnectionStatus, LocalFinding } from '../types/security';

interface Props {
  findings: LocalFinding[];
  hiveStatus: HiveConnectionStatus;
  scanning: boolean;
  delegatingId: string | null;
  onScan: () => void;
  onDelegate: (finding: LocalFinding) => void;
  onExportJson: () => void;
}

export const FindingsPanel: React.FC<Props> = ({
  findings,
  hiveStatus,
  scanning,
  delegatingId,
  onScan,
  onDelegate,
  onExportJson,
}) => {
  const [severityFilter, setSeverityFilter] = useState<'ALL' | 'CRITICAL' | 'HIGH' | 'MEDIUM' | 'LOW'>('ALL');
  const [sourceFilter, setSourceFilter] = useState<'all' | 'local' | 'hive'>('all');

  const filtered = useMemo(() => {
    return findings.filter((f) => {
      if (severityFilter !== 'ALL' && f.severity.toUpperCase() !== severityFilter) return false;
      if (sourceFilter !== 'all' && f.source !== sourceFilter) return false;
      return true;
    });
  }, [findings, severityFilter, sourceFilter]);

  const severityStyle = (sev: string) => {
    switch (sev.toUpperCase()) {
      case 'CRITICAL':
        return { bg: 'rgba(239,68,68,0.18)', border: 'rgba(239,68,68,0.5)', color: '#f87171' };
      case 'HIGH':
        return { bg: 'rgba(249,115,22,0.18)', border: 'rgba(249,115,22,0.5)', color: '#fb923c' };
      case 'MEDIUM':
        return { bg: 'rgba(245,158,11,0.18)', border: 'rgba(245,158,11,0.5)', color: '#fbbf24' };
      default:
        return { bg: 'rgba(56,189,248,0.15)', border: 'rgba(56,189,248,0.45)', color: '#38bdf8' };
    }
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.75rem' }}>
        <div>
          <h1 style={{ margin: 0, fontSize: '1.4rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <AlertTriangle size={20} color="#fbbf24" />
            <span>Vulnerability Findings ({filtered.length})</span>
          </h1>
          <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.84rem' }}>
            Local OS posture checks (key permissions, exposed ports, TLS certificates, firewall) and optional Hive findings
          </p>
        </div>

        <div style={{ display: 'flex', gap: '0.5rem', flexWrap: 'wrap' }}>
          <button className="btn" onClick={onExportJson}>
            <Download size={14} />
            <span>Export JSON Audit</span>
          </button>
          <button className="btn btn-lime" onClick={onScan} disabled={scanning}>
            <RefreshCw size={14} />
            <span>{scanning ? 'Scanning...' : 'Re-Scan'}</span>
          </button>
        </div>
      </div>

      <div className="card" style={{ display: 'flex', gap: '0.5rem', flexWrap: 'wrap', alignItems: 'center' }}>
        {(['ALL', 'CRITICAL', 'HIGH', 'MEDIUM', 'LOW'] as const).map((sev) => (
          <button
            key={sev}
            className={`btn ${severityFilter === sev ? 'btn-lime' : ''}`}
            onClick={() => setSeverityFilter(sev)}
          >
            {sev}
          </button>
        ))}
        <span style={{ color: '#475569', margin: '0 0.25rem' }}>|</span>
        {(['all', 'local', 'hive'] as const).map((src) => (
          <button
            key={src}
            className={`btn ${sourceFilter === src ? 'btn-lime' : ''}`}
            onClick={() => setSourceFilter(src)}
          >
            {src === 'all' ? 'All Sources' : src === 'local' ? 'Local Machine' : 'Connected Hive'}
          </button>
        ))}
      </div>

      {filtered.length === 0 ? (
        <div className="card" style={{ display: 'flex', alignItems: 'center', gap: '0.6rem', color: '#34d399' }}>
          <CheckCircle2 size={18} />
          <span>No matching vulnerabilities detected. Local posture looks clean.</span>
        </div>
      ) : (
        <div style={{ display: 'flex', flexDirection: 'column', gap: '0.75rem' }}>
          {filtered.map((f) => {
            const st = severityStyle(f.severity);
            const isRemediating = f.status === 'remediating' || delegatingId === f.id;
            const reportIsFailure =
              f.status !== 'remediated' ||
              Boolean(f.remediation_report?.toLowerCase().startsWith('remediation failed'));
            return (
              <div
                key={`${f.source}-${f.id}`}
                className="card"
                style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: '1rem', flexWrap: 'wrap' }}
              >
                <div style={{ flex: '1 1 320px' }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', flexWrap: 'wrap' }}>
                    <span className="pill" style={{ background: st.bg, border: `1px solid ${st.border}`, color: st.color }}>
                      {f.severity}
                    </span>
                    <span
                      className="pill"
                      style={{
                        background: f.source === 'local' ? 'rgba(56,189,248,0.14)' : 'rgba(168,85,247,0.16)',
                        border: `1px solid ${f.source === 'local' ? 'rgba(56,189,248,0.4)' : 'rgba(168,85,247,0.45)'}`,
                        color: f.source === 'local' ? '#38bdf8' : '#c084fc',
                      }}
                    >
                      {f.source === 'local' ? 'LOCAL' : 'HIVE'}
                    </span>
                    <strong style={{ fontSize: '0.94rem' }}>{f.title}</strong>
                    <span style={{ fontSize: '0.75rem', color: f.status === 'remediated' ? '#34d399' : '#94a3b8' }}>
                      ({f.status})
                    </span>
                  </div>

                  <p style={{ margin: '0.4rem 0 0', fontSize: '0.84rem', color: '#cbd5e1' }}>{f.description}</p>
                  {f.target && (
                    <div style={{ marginTop: '0.25rem', fontSize: '0.77rem', color: '#94a3b8', fontFamily: 'ui-monospace, monospace' }}>
                      Target: {f.target}
                    </div>
                  )}
                  {f.recommendation && (
                    <div style={{ marginTop: '0.3rem', fontSize: '0.78rem', color: '#a5f3fc' }}>
                      Recommended fix: {f.recommendation}
                    </div>
                  )}
                  {f.remediation_report && (
                    <div style={{ marginTop: '0.3rem', fontSize: '0.78rem', color: reportIsFailure ? '#fca5a5' : '#6ee7b7' }}>
                      {reportIsFailure ? 'Last Attempt: ' : 'Remediation Report: '}
                      {f.remediation_report}
                    </div>
                  )}
                </div>

                {f.status !== 'remediated' && (
                  <button
                    className="btn btn-lime"
                    disabled={!hiveStatus.connected || isRemediating}
                    title={
                      hiveStatus.connected
                        ? 'Delegate remediation through Vault & Routa Security Trigger pipeline'
                        : 'Connect to a Nefertiti Hive instance in Hive Bridge to delegate remediation'
                    }
                    onClick={() => onDelegate(f)}
                  >
                    <Wrench size={14} />
                    <span>
                      {delegatingId === f.id
                        ? 'Delegating...'
                        : f.status === 'remediating'
                        ? 'Remediating...'
                        : hiveStatus.connected
                        ? 'Delegate Remediation'
                        : 'Connect Hive to Delegate'}
                    </span>
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
};
