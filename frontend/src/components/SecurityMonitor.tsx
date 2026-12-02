import React, { useCallback, useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import {
  Activity,
  AlertTriangle,
  ArrowLeft,
  CheckCircle2,
  RefreshCw,
  Shield,
  ShieldAlert,
  Wrench,
} from 'lucide-react';
import { AuthService } from '../services/auth.service';

const API_URL = import.meta.env.VITE_API_URL ?? '';

interface SecurityFinding {
  id: string;
  severity: string;
  category: string;
  title: string;
  description: string;
  target?: string;
  status: 'open' | 'remediating' | 'remediated' | string;
  detected_at?: string;
  remediation_task_id?: string;
  remediation_report?: string;
  remediated_at?: string;
}

interface SecurityOverview {
  timestamp?: string;
  security_scanner_supported?: boolean;
  security_agent?: {
    agent?: string;
    status?: string;
    reason?: string;
    missed_vulnerabilities?: string[];
    findings?: SecurityFinding[];
    last_report?: {
      scan_time?: string;
      vulnerabilities_found?: number;
      vault_integrity_ok?: boolean;
      healthy?: boolean;
    };
  };
  queen_redundancy?: {
    escalation_level?: string;
    hive_paused?: boolean;
    hive_monitor_status?: string;
    security_monitor_status?: string;
    queen_takeover_active?: boolean;
    queen_takeover_count?: number;
    incidents_count?: number;
    queen_logs?: string[];
    remediations?: Array<{
      id: string;
      failed_agent: string;
      category: string;
      remediation_path: string;
      success: boolean;
      summary: string;
      timestamp: string;
    }>;
  };
  hive_monitor?: {
    processes?: Array<{
      id: string;
      name: string;
      target_agent: string;
      trigger_source?: string;
      status: string;
      last_heartbeat?: string;
    }>;
    metrics?: {
      audit_count?: number;
      hive_paused?: boolean;
      processes_count?: number;
    };
  };
  coder_crew?: {
    agent?: string;
    status?: string;
    fixes_count?: number;
  };
}

export const SecurityMonitor: React.FC = () => {
  const [overview, setOverview] = useState<SecurityOverview | null>(null);
  const [loading, setLoading] = useState(true);
  const [scanning, setScanning] = useState(false);
  const [remediatingId, setRemediatingId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [banner, setBanner] = useState<string | null>(null);

  const loadOverview = useCallback(async () => {
    setError(null);
    try {
      const resp = await fetch(`${API_URL}/api/admin/security/overview`, {
        headers: AuthService.getAuthHeaders(),
      });
      if (!resp.ok) {
        const errBody = await resp.json().catch(() => ({}));
        throw new Error(errBody.error || `HTTP ${resp.status}`);
      }
      const data: SecurityOverview = await resp.json();
      setOverview(data);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : 'Failed to load security overview');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    loadOverview();
    const timer = window.setInterval(loadOverview, 15000);
    return () => window.clearInterval(timer);
  }, [loadOverview]);

  const handleScan = async (autoRemediate: boolean) => {
    setScanning(true);
    setError(null);
    setBanner(null);
    try {
      const resp = await fetch(`${API_URL}/api/admin/security/scan`, {
        method: 'POST',
        headers: AuthService.getAuthHeaders(),
        body: JSON.stringify({ auto_remediate: autoRemediate }),
      });
      const data = await resp.json().catch(() => ({}));
      if (!resp.ok) {
        throw new Error(data.error || `Scan failed (HTTP ${resp.status})`);
      }
      const found = data?.report?.vulnerabilities_found ?? 0;
      setBanner(
        autoRemediate
          ? `Security scan completed (${found} findings). High/Critical remediation delegated to Routa.`
          : `Security scan completed (${found} active findings).`
      );
      await loadOverview();
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : 'Security scan failed');
    } finally {
      setScanning(false);
    }
  };

  const handleRemediate = async (finding: SecurityFinding) => {
    setRemediatingId(finding.id);
    setError(null);
    setBanner(null);
    try {
      const resp = await fetch(`${API_URL}/api/admin/security/remediate`, {
        method: 'POST',
        headers: AuthService.getAuthHeaders(),
        body: JSON.stringify({
          finding_id: finding.id,
          severity: finding.severity,
          category: finding.category,
          title: finding.title,
          description: finding.description,
          target: finding.target,
        }),
      });
      const data = await resp.json().catch(() => ({}));
      if (!resp.ok) {
        throw new Error(data.error || `Remediation delegation failed (HTTP ${resp.status})`);
      }
      setBanner(`Delegated '${finding.title}' to Routa Security Trigger pipeline (task ${data.task_id || 'queued'}).`);
      await loadOverview();
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : 'Remediation failed');
    } finally {
      setRemediatingId(null);
    }
  };

  const findings = overview?.security_agent?.findings ?? [];
  const queen = overview?.queen_redundancy;
  const hive = overview?.hive_monitor;
  const coder = overview?.coder_crew;

  const severityColor = (sev: string) => {
    switch (sev.toUpperCase()) {
      case 'CRITICAL':
        return { bg: 'rgba(239, 68, 68, 0.16)', border: 'rgba(239, 68, 68, 0.5)', text: '#f87171' };
      case 'HIGH':
        return { bg: 'rgba(249, 115, 22, 0.16)', border: 'rgba(249, 115, 22, 0.5)', text: '#fb923c' };
      case 'MEDIUM':
        return { bg: 'rgba(245, 158, 11, 0.16)', border: 'rgba(245, 158, 11, 0.5)', text: '#fbbf24' };
      default:
        return { bg: 'rgba(56, 189, 248, 0.14)', border: 'rgba(56, 189, 248, 0.4)', text: '#38bdf8' };
    }
  };

  return (
    <div
      style={{
        minHeight: '100vh',
        backgroundColor: '#090d16',
        color: '#f8fafc',
        padding: '2rem',
        fontFamily: 'system-ui, -apple-system, sans-serif',
      }}
    >
      <div style={{ maxWidth: '1200px', margin: '0 auto' }}>
        {/* Header */}
        <div
          style={{
            display: 'flex',
            justifyContent: 'space-between',
            alignItems: 'center',
            flexWrap: 'wrap',
            gap: '1rem',
            marginBottom: '1.75rem',
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.85rem' }}>
            <Link
              to="/dashboard"
              style={{
                display: 'inline-flex',
                alignItems: 'center',
                gap: '0.4rem',
                padding: '0.5rem 0.85rem',
                borderRadius: '0.75rem',
                backgroundColor: 'rgba(255,255,255,0.06)',
                color: '#cbd5e1',
                textDecoration: 'none',
                fontSize: '0.85rem',
                fontWeight: 600,
              }}
            >
              <ArrowLeft size={16} />
              <span>Dashboard</span>
            </Link>
            <div>
              <h1 style={{ margin: 0, fontSize: '1.5rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
                <Shield size={22} style={{ color: '#c0fd12' }} />
                <span>Network Security GUI Layer</span>
              </h1>
              <p style={{ margin: '0.2rem 0 0', fontSize: '0.85rem', color: '#94a3b8' }}>
                Real-time vulnerability monitoring, Routa remediation delegation, and Queen Oversight status
              </p>
            </div>
          </div>

          <div style={{ display: 'flex', gap: '0.65rem', flexWrap: 'wrap' }}>
            <button
              onClick={loadOverview}
              disabled={loading}
              style={{
                display: 'inline-flex',
                alignItems: 'center',
                gap: '0.4rem',
                padding: '0.55rem 0.9rem',
                borderRadius: '0.75rem',
                border: '1px solid rgba(148,163,184,0.3)',
                backgroundColor: 'rgba(255,255,255,0.05)',
                color: '#e2e8f0',
                fontWeight: 600,
                cursor: 'pointer',
              }}
            >
              <RefreshCw size={15} />
              <span>Refresh</span>
            </button>
            <button
              onClick={() => handleScan(false)}
              disabled={scanning}
              style={{
                display: 'inline-flex',
                alignItems: 'center',
                gap: '0.4rem',
                padding: '0.55rem 0.95rem',
                borderRadius: '0.75rem',
                border: '1px solid rgba(192,253,18,0.45)',
                backgroundColor: 'rgba(192,253,18,0.14)',
                color: '#c0fd12',
                fontWeight: 700,
                cursor: scanning ? 'wait' : 'pointer',
              }}
            >
              <ShieldAlert size={15} />
              <span>{scanning ? 'Scanning...' : 'Run Security Scan'}</span>
            </button>
            <button
              onClick={() => handleScan(true)}
              disabled={scanning}
              style={{
                display: 'inline-flex',
                alignItems: 'center',
                gap: '0.4rem',
                padding: '0.55rem 0.95rem',
                borderRadius: '0.75rem',
                border: '1px solid rgba(239,68,68,0.45)',
                backgroundColor: 'rgba(239,68,68,0.16)',
                color: '#fca5a5',
                fontWeight: 700,
                cursor: scanning ? 'wait' : 'pointer',
              }}
            >
              <Wrench size={15} />
              <span>Scan &amp; Auto-Remediate</span>
            </button>
          </div>
        </div>

        {error && (
          <div
            style={{
              marginBottom: '1rem',
              padding: '0.85rem 1rem',
              borderRadius: '0.75rem',
              backgroundColor: 'rgba(239,68,68,0.14)',
              border: '1px solid rgba(239,68,68,0.4)',
              color: '#fca5a5',
              fontSize: '0.9rem',
            }}
          >
            {error}
          </div>
        )}

        {banner && (
          <div
            style={{
              marginBottom: '1rem',
              padding: '0.85rem 1rem',
              borderRadius: '0.75rem',
              backgroundColor: 'rgba(16,185,129,0.14)',
              border: '1px solid rgba(16,185,129,0.4)',
              color: '#6ee7b7',
              fontSize: '0.9rem',
            }}
          >
            {banner}
          </div>
        )}

        {/* Mesh Health Cards */}
        <div
          style={{
            display: 'grid',
            gridTemplateColumns: 'repeat(auto-fit, minmax(240px, 1fr))',
            gap: '1rem',
            marginBottom: '1.5rem',
          }}
        >
          <div style={{ padding: '1rem', borderRadius: '0.9rem', backgroundColor: '#111827', border: '1px solid rgba(148,163,184,0.2)' }}>
            <div style={{ fontSize: '0.75rem', color: '#94a3b8', textTransform: 'uppercase' }}>Queen Oversight</div>
            <div style={{ fontSize: '1.15rem', fontWeight: 700, marginTop: '0.35rem', color: queen?.hive_paused ? '#f87171' : '#34d399' }}>
              {queen?.hive_paused ? 'HIVE PAUSED' : queen?.escalation_level || 'NORMAL'}
            </div>
            <div style={{ fontSize: '0.8rem', color: '#94a3b8', marginTop: '0.25rem' }}>
              Takeovers: {queen?.queen_takeover_count ?? 0} · Incidents: {queen?.incidents_count ?? 0}
            </div>
          </div>

          <div style={{ padding: '1rem', borderRadius: '0.9rem', backgroundColor: '#111827', border: '1px solid rgba(148,163,184,0.2)' }}>
            <div style={{ fontSize: '0.75rem', color: '#94a3b8', textTransform: 'uppercase' }}>Jacque Security Agent</div>
            <div style={{ fontSize: '1.15rem', fontWeight: 700, marginTop: '0.35rem', color: overview?.security_agent?.status === 'healthy' ? '#34d399' : '#fbbf24' }}>
              {(overview?.security_agent?.status || 'unknown').toUpperCase()}
            </div>
            <div style={{ fontSize: '0.8rem', color: '#94a3b8', marginTop: '0.25rem' }}>
              Open Findings: {findings.filter((f) => f.status !== 'remediated').length} · Missed: {(overview?.security_agent?.missed_vulnerabilities || []).length}
            </div>
          </div>

          <div style={{ padding: '1rem', borderRadius: '0.9rem', backgroundColor: '#111827', border: '1px solid rgba(148,163,184,0.2)' }}>
            <div style={{ fontSize: '0.75rem', color: '#94a3b8', textTransform: 'uppercase' }}>Hive Integrity Monitor</div>
            <div style={{ fontSize: '1.15rem', fontWeight: 700, marginTop: '0.35rem', color: queen?.hive_monitor_status === 'healthy' ? '#34d399' : '#f87171' }}>
              {(queen?.hive_monitor_status || 'healthy').toUpperCase()}
            </div>
            <div style={{ fontSize: '0.8rem', color: '#94a3b8', marginTop: '0.25rem' }}>
              Audits: {hive?.metrics?.audit_count ?? 0} · Tracked Processes: {hive?.metrics?.processes_count ?? 0}
            </div>
          </div>

          <div style={{ padding: '1rem', borderRadius: '0.9rem', backgroundColor: '#111827', border: '1px solid rgba(148,163,184,0.2)' }}>
            <div style={{ fontSize: '0.75rem', color: '#94a3b8', textTransform: 'uppercase' }}>Coder Crew (Dev Agent)</div>
            <div style={{ fontSize: '1.15rem', fontWeight: 700, marginTop: '0.35rem', color: coder?.status === 'healthy' ? '#34d399' : '#f87171' }}>
              {(coder?.status || 'unknown').toUpperCase()}
            </div>
            <div style={{ fontSize: '0.8rem', color: '#94a3b8', marginTop: '0.25rem' }}>
              Completed Fixes: {coder?.fixes_count ?? 0}
            </div>
          </div>
        </div>

        {/* Vulnerability Findings Table */}
        <div
          style={{
            padding: '1.25rem',
            borderRadius: '0.9rem',
            backgroundColor: '#111827',
            border: '1px solid rgba(148,163,184,0.2)',
            marginBottom: '1.5rem',
          }}
        >
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: '1rem' }}>
            <h2 style={{ margin: 0, fontSize: '1.05rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
              <AlertTriangle size={18} style={{ color: '#fbbf24' }} />
              <span>Detected Security Findings ({findings.length})</span>
            </h2>
            {overview?.security_agent?.last_report?.scan_time && (
              <span style={{ fontSize: '0.75rem', color: '#94a3b8' }}>
                Last scan: {new Date(overview.security_agent.last_report.scan_time).toLocaleString()}
              </span>
            )}
          </div>

          {findings.length === 0 ? (
            <div style={{ display: 'flex', alignItems: 'center', gap: '0.6rem', color: '#34d399', fontSize: '0.9rem', padding: '0.75rem 0' }}>
              <CheckCircle2 size={18} />
              <span>No active vulnerabilities detected. System posture nominal.</span>
            </div>
          ) : (
            <div style={{ display: 'flex', flexDirection: 'column', gap: '0.75rem' }}>
              {findings.map((f) => {
                const sc = severityColor(f.severity);
                return (
                  <div
                    key={f.id}
                    style={{
                      display: 'flex',
                      justifyContent: 'space-between',
                      alignItems: 'center',
                      gap: '1rem',
                      flexWrap: 'wrap',
                      padding: '0.9rem',
                      borderRadius: '0.75rem',
                      backgroundColor: 'rgba(15,23,42,0.75)',
                      border: '1px solid rgba(148,163,184,0.18)',
                    }}
                  >
                    <div style={{ flex: 1, minWidth: '240px' }}>
                      <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', flexWrap: 'wrap' }}>
                        <span
                          style={{
                            padding: '0.15rem 0.5rem',
                            borderRadius: '999px',
                            fontSize: '0.7rem',
                            fontWeight: 700,
                            backgroundColor: sc.bg,
                            border: `1px solid ${sc.border}`,
                            color: sc.text,
                          }}
                        >
                          {f.severity}
                        </span>
                        <span style={{ fontWeight: 700, fontSize: '0.95rem' }}>{f.title}</span>
                        <span style={{ fontSize: '0.75rem', color: '#94a3b8' }}>({f.status})</span>
                      </div>
                      <p style={{ margin: '0.35rem 0 0', fontSize: '0.85rem', color: '#cbd5e1' }}>{f.description}</p>
                      {f.remediation_report && (
                        <p style={{ margin: '0.35rem 0 0', fontSize: '0.8rem', color: '#6ee7b7' }}>
                          Remediation Report: {f.remediation_report.slice(0, 220)}
                        </p>
                      )}
                    </div>

                    {f.status !== 'remediated' && (
                      <button
                        onClick={() => handleRemediate(f)}
                        disabled={remediatingId === f.id}
                        style={{
                          padding: '0.5rem 0.85rem',
                          borderRadius: '0.65rem',
                          border: '1px solid rgba(192,253,18,0.4)',
                          backgroundColor: 'rgba(192,253,18,0.12)',
                          color: '#c0fd12',
                          fontWeight: 700,
                          fontSize: '0.8rem',
                          cursor: remediatingId === f.id ? 'wait' : 'pointer',
                        }}
                      >
                        {remediatingId === f.id ? 'Delegating...' : 'Delegate Remediation'}
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>

        {/* Queen Oversight Audit Log */}
        <div
          style={{
            padding: '1.25rem',
            borderRadius: '0.9rem',
            backgroundColor: '#111827',
            border: '1px solid rgba(148,163,184,0.2)',
          }}
        >
          <h2 style={{ margin: '0 0 0.85rem', fontSize: '1.05rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <Activity size={18} style={{ color: '#a855f7' }} />
            <span>Queen Oversight &amp; Remediation Audit Trail</span>
          </h2>
          {(queen?.queen_logs || []).length === 0 ? (
            <div style={{ fontSize: '0.85rem', color: '#94a3b8' }}>No takeover or remediation events recorded yet.</div>
          ) : (
            <div
              style={{
                fontFamily: 'ui-monospace, SFMono-Regular, Menlo, monospace',
                fontSize: '0.78rem',
                color: '#cbd5e1',
                backgroundColor: '#0b1120',
                padding: '0.85rem',
                borderRadius: '0.65rem',
                maxHeight: '260px',
                overflowY: 'auto',
                lineHeight: 1.5,
              }}
            >
              {(queen?.queen_logs || []).map((line, i) => (
                <div key={i}>{line}</div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
