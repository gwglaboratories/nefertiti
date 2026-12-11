import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { AlertTriangle, Globe, Link2, Settings, Shield } from 'lucide-react';
import { FindingsPanel } from './components/FindingsPanel';
import { HiveBridgePanel } from './components/HiveBridgePanel';
import { NetworkMonitor } from './components/NetworkMonitor';
import { OverviewPanel } from './components/OverviewPanel';
import { SettingsPanel } from './components/SettingsPanel';
import { isTauriRuntime, SecurityBridge } from './services/tauri';
import type {
  AppSettings,
  HiveConnectionStatus,
  HiveOverviewData,
  LocalFinding,
  NetworkSnapshot,
  PacketCaptureStatus,
  PostureReport,
} from './types/security';

type Tab = 'overview' | 'network' | 'findings' | 'hive' | 'settings';

const DEFAULT_SETTINGS: AppSettings = {
  scan_interval_sec: 60,
  trusted_hosts: ['127.0.0.1', '::1'],
  extra_scan_paths: [],
  local_only_mode: true,
  hive_backend_url: 'http://127.0.0.1:42617',
};

const DEFAULT_HIVE_STATUS: HiveConnectionStatus = {
  connected: false,
  local_only_mode: true,
  backend_url: 'http://127.0.0.1:42617',
  last_sync: null,
  error: null,
};

export const App: React.FC = () => {
  const [tab, setTab] = useState<Tab>('overview');
  const [posture, setPosture] = useState<PostureReport | null>(null);
  const [network, setNetwork] = useState<NetworkSnapshot | null>(null);
  const [packetStatus, setPacketStatus] = useState<PacketCaptureStatus | null>(null);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [hiveStatus, setHiveStatus] = useState<HiveConnectionStatus>(DEFAULT_HIVE_STATUS);
  const [hiveOverview, setHiveOverview] = useState<HiveOverviewData | null>(null);
  const [scanning, setScanning] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [delegatingId, setDelegatingId] = useState<string | null>(null);
  const [banner, setBanner] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const runScan = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setScanning(true);
    setError(null);
    try {
      const report = await SecurityBridge.runPostureScan();
      setPosture(report);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setScanning(false);
    }
  }, []);

  const refreshNetwork = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [snap, pktStatus] = await Promise.all([
        SecurityBridge.getNetworkSnapshot(),
        SecurityBridge.getPacketStatus(),
      ]);
      setNetwork(snap);
      setPacketStatus(pktStatus);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  const refreshHiveOverview = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const data = await SecurityBridge.fetchHiveOverview();
      setHiveOverview(data);
      const status = await SecurityBridge.getHiveStatus();
      setHiveStatus(status);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    if (!isTauriRuntime()) {
      setError('Running in standalone browser preview — launch via the Nefertiti Security Manager Rust binary for live OS inspection.');
      return;
    }

    let unlisten: (() => void) | null = null;
    (async () => {
      try {
        const [s, hs] = await Promise.all([
          SecurityBridge.getSettings(),
          SecurityBridge.getHiveStatus(),
        ]);
        setSettings(s);
        setHiveStatus(hs);
      } catch (e: unknown) {
        setError(e instanceof Error ? e.message : String(e));
      }
      await Promise.all([runScan(), refreshNetwork()]);
      unlisten = await SecurityBridge.onNetworkSnapshot((snap) => setNetwork(snap));
    })();

    const pollNet = window.setInterval(refreshNetwork, 2000);
    return () => {
      window.clearInterval(pollNet);
      if (unlisten) unlisten();
    };
  }, [runScan, refreshNetwork]);

  const handleConnectHive = async (backendUrl: string, authToken: string) => {
    setConnecting(true);
    setError(null);
    setBanner(null);
    try {
      const status = await SecurityBridge.connectHive(backendUrl, authToken);
      setHiveStatus(status);
      if (status.connected) {
        const overview = await SecurityBridge.fetchHiveOverview();
        setHiveOverview(overview);
        setBanner(`Connected to Nefertiti Hive at ${backendUrl}.`);
      }
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setConnecting(false);
    }
  };

  const handleDisconnectHive = async () => {
    setError(null);
    const status = await SecurityBridge.disconnectHive();
    setHiveStatus(status);
    setHiveOverview(null);
    setBanner('Disconnected from Hive. Returned to 100% Local-Only Mode.');
  };

  const handleDelegate = async (finding: LocalFinding) => {
    setDelegatingId(finding.id);
    setError(null);
    setBanner(null);
    try {
      const res = await SecurityBridge.delegateRemediationToHive(finding);
      setBanner(
        `'${finding.title}' ${res.remediation_status || res.status} (task ${res.task_id || 'queued'}).`
      );
      if (hiveStatus.connected) {
        await refreshHiveOverview();
      }
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setDelegatingId(null);
    }
  };

  const handleExportJson = async () => {
    setError(null);
    try {
      const jsonStr = await SecurityBridge.exportAuditJson();
      const blob = new Blob([jsonStr], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `nefertiti-security-audit-${new Date().toISOString().slice(0, 19).replace(/[:T]/g, '-')}.json`;
      a.click();
      URL.revokeObjectURL(url);
      setBanner('Exported local security audit JSON.');
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleSaveSettings = async (next: AppSettings) => {
    setError(null);
    const saved = await SecurityBridge.updateSettings(next);
    setSettings(saved);
    setBanner('Local scanner settings saved (in memory).');
    await Promise.all([runScan(), refreshNetwork()]);
  };

  const combinedFindings = useMemo<LocalFinding[]>(() => {
    const local = posture?.findings ?? [];
    const hive = (hiveOverview?.security_agent?.findings ?? []).map<LocalFinding>((f) => ({
      id: f.id,
      severity: f.severity,
      category: f.category,
      title: f.title,
      description: f.description,
      target: f.target ?? '',
      recommendation: 'Delegate through Vault-verified Routa remediation.',
      source: 'hive',
      status: f.status,
      detected_at: f.detected_at ?? new Date().toISOString(),
      remediation_report: f.remediation_report ?? null,
    }));
    return [...local, ...hive];
  }, [posture, hiveOverview]);

  const openCount = combinedFindings.filter((f) => f.status !== 'remediated').length;

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div style={{ display: 'flex', alignItems: 'center', gap: '0.6rem', padding: '0.25rem 0.35rem' }}>
          <div
            style={{
              width: '34px',
              height: '34px',
              borderRadius: '0.65rem',
              background: 'rgba(192,253,18,0.14)',
              border: '1px solid rgba(192,253,18,0.45)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
            }}
          >
            <Shield size={18} color="#c0fd12" />
          </div>
          <div>
            <div style={{ fontWeight: 800, fontSize: '0.95rem', letterSpacing: '0.01em' }}>NefertitiAI</div>
            <div style={{ fontSize: '0.72rem', color: '#94a3b8' }}>Security Monitor</div>
          </div>
        </div>

        <nav style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', flex: 1 }}>
          <button className={`nav-item ${tab === 'overview' ? 'active' : ''}`} onClick={() => setTab('overview')}>
            <Shield size={16} />
            <span>Overview</span>
          </button>
          <button className={`nav-item ${tab === 'network' ? 'active' : ''}`} onClick={() => setTab('network')}>
            <Globe size={16} />
            <span>Network Monitor</span>
          </button>
          <button className={`nav-item ${tab === 'findings' ? 'active' : ''}`} onClick={() => setTab('findings')}>
            <AlertTriangle size={16} />
            <span>Security Alerts ({openCount})</span>
          </button>
          <button className={`nav-item ${tab === 'hive' ? 'active' : ''}`} onClick={() => setTab('hive')}>
            <Link2 size={16} />
            <span>Cloud Connection</span>
          </button>
          <button className={`nav-item ${tab === 'settings' ? 'active' : ''}`} onClick={() => setTab('settings')}>
            <Settings size={16} />
            <span>Settings</span>
          </button>
        </nav>

        <div
          style={{
            padding: '0.7rem',
            borderRadius: '0.7rem',
            background: '#0d111b',
            border: '1px solid rgba(148,163,184,0.16)',
            fontSize: '0.74rem',
            color: '#94a3b8',
          }}
        >
          <div style={{ fontWeight: 700, color: hiveStatus.connected ? '#34d399' : '#c0fd12' }}>
            {hiveStatus.connected ? '● Cloud Connected' : '● Offline Mode'}
          </div>
          <div style={{ marginTop: '0.2rem' }}>Private · No Tracking</div>
        </div>
      </aside>

      <main className="main-area">
        {error && (
          <div
            style={{
              marginBottom: '1rem',
              padding: '0.75rem 1rem',
              borderRadius: '0.7rem',
              background: 'rgba(239,68,68,0.14)',
              border: '1px solid rgba(239,68,68,0.45)',
              color: '#fca5a5',
              fontSize: '0.84rem',
            }}
          >
            {error}
          </div>
        )}
        {banner && (
          <div
            style={{
              marginBottom: '1rem',
              padding: '0.75rem 1rem',
              borderRadius: '0.7rem',
              background: 'rgba(16,185,129,0.14)',
              border: '1px solid rgba(16,185,129,0.45)',
              color: '#6ee7b7',
              fontSize: '0.84rem',
            }}
          >
            {banner}
          </div>
        )}

        {tab === 'overview' && (
          <OverviewPanel
            posture={posture}
            network={network}
            packetStatus={packetStatus}
            hiveStatus={hiveStatus}
            hiveOverview={hiveOverview}
            scanning={scanning}
            onScan={runScan}
            onNavigate={setTab}
          />
        )}
        {tab === 'network' && <NetworkMonitor network={network} onRefresh={refreshNetwork} />}
        {tab === 'findings' && (
          <FindingsPanel
            findings={combinedFindings}
            hiveStatus={hiveStatus}
            scanning={scanning}
            delegatingId={delegatingId}
            onScan={runScan}
            onDelegate={handleDelegate}
            onExportJson={handleExportJson}
          />
        )}
        {tab === 'hive' && (
          <HiveBridgePanel
            hiveStatus={hiveStatus}
            hiveOverview={hiveOverview}
            connecting={connecting}
            onConnect={handleConnectHive}
            onDisconnect={handleDisconnectHive}
            onRefreshOverview={refreshHiveOverview}
          />
        )}
        {tab === 'settings' && <SettingsPanel settings={settings} onSave={handleSaveSettings} />}
      </main>
    </div>
  );
};
