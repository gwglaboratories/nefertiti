import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  Globe,
  Kanban,
  KeyRound,
  Link2,
  MessageSquare,
  Settings,
  Shield,
} from 'lucide-react';
import { ChatPanel } from './components/ChatPanel';
import { FindingsPanel } from './components/FindingsPanel';
import { HiveBridgePanel } from './components/HiveBridgePanel';
import { KanbanPanel } from './components/KanbanPanel';
import { NetworkMonitor } from './components/NetworkMonitor';
import { OverviewPanel } from './components/OverviewPanel';
import { SettingsPanel } from './components/SettingsPanel';
import { TrialOfferModal } from './components/TrialOfferModal';
import { VaultPanel } from './components/VaultPanel';
import { isTauriRuntime, SecurityBridge } from './services/tauri';
import type {
  AppSettings,
  AppTab,
  HiveConnectionStatus,
  HiveOverviewData,
  HostedMcpCapabilities,
  LocalFinding,
  NetworkSnapshot,
  PacketCaptureStatus,
  PostureReport,
  RoutaStatus,
  SubscriptionKeyStatus,
  SystemResourceMetrics,
  VaultStatus,
} from './types/security';

const DEFAULT_SETTINGS: AppSettings = {
  scan_interval_sec: 60,
  trusted_hosts: ['127.0.0.1', '::1'],
  extra_scan_paths: [],
  local_only_mode: true,
  local_llm_url: 'http://127.0.0.1:11434',
  local_llm_model: 'llama3.2',
  local_routa_url: 'http://127.0.0.1:3210',
  local_routa_binary: '',
  paid_plan_enabled: false,
  hive_backend_url: 'https://www.nefertitiai.com',
  hosted_llm_api_url: '',
  hosted_llm_model: 'nefertiti-no-logs',
  hosted_mcp_url: '',
  hosted_fifo_queue_url: '',
};

const DEFAULT_HIVE_STATUS: HiveConnectionStatus = {
  connected: false,
  local_only_mode: true,
  paid_plan_enabled: false,
  backend_url: 'https://www.nefertitiai.com',
  auth_mode: 'none',
  pq_tunnel: {
    active: false,
    algorithm: 'ML-KEM-768 (FIPS 203) + AES-256-GCM',
    session_id_prefix: null,
    established_at: null,
    expires_at: null,
    ephemeral_purge_enforced: true,
    error: null,
  },
  mcp_connected: false,
  mcp_tool_count: 0,
  last_sync: null,
  error: null,
};

export const App: React.FC = () => {
  const [tab, setTab] = useState<AppTab>('overview');
  const [posture, setPosture] = useState<PostureReport | null>(null);
  const [network, setNetwork] = useState<NetworkSnapshot | null>(null);
  const [packetStatus, setPacketStatus] = useState<PacketCaptureStatus | null>(null);
  const [routaStatus, setRoutaStatus] = useState<RoutaStatus | null>(null);
  const [vaultStatus, setVaultStatus] = useState<VaultStatus | null>(null);
  const [subKeyStatus, setSubKeyStatus] = useState<SubscriptionKeyStatus | null>(null);
  const [resources, setResources] = useState<SystemResourceMetrics | null>(null);
  const [trialModalMetrics, setTrialModalMetrics] = useState<SystemResourceMetrics | null>(null);

  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [hiveStatus, setHiveStatus] = useState<HiveConnectionStatus>(DEFAULT_HIVE_STATUS);
  const [hiveOverview, setHiveOverview] = useState<HiveOverviewData | null>(null);
  const [mcpCaps, setMcpCaps] = useState<HostedMcpCapabilities | null>(null);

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
      const [snap, pktStatus, rStatus, vStatus, skStatus] = await Promise.all([
        SecurityBridge.getNetworkSnapshot(),
        SecurityBridge.getPacketStatus(),
        SecurityBridge.routaStatus(),
        SecurityBridge.vaultStatus(),
        SecurityBridge.vaultGetSubscriptionKeyStatus(),
      ]);
      setNetwork(snap);
      setPacketStatus(pktStatus);
      setRoutaStatus(rStatus);
      setVaultStatus(vStatus);
      setSubKeyStatus(skStatus);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  const refreshHiveOverview = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [data, status, caps] = await Promise.all([
        SecurityBridge.fetchHiveOverview().catch(() => null),
        SecurityBridge.getHiveStatus(),
        SecurityBridge.getHostedMcpCapabilities(),
      ]);
      if (data) setHiveOverview(data);
      setHiveStatus(status);
      setMcpCaps(caps);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    if (!isTauriRuntime()) {
      setError(
        'Running in standalone browser preview — launch via the Nefertiti Hive GUI Rust binary for live OS packet capture, ML-KEM-768 PQ bridge, local Routa, and encrypted Vault.'
      );
      return;
    }

    const unlisteners: Array<() => void> = [];
    (async () => {
      try {
        const [s, hs, caps, res] = await Promise.all([
          SecurityBridge.getSettings(),
          SecurityBridge.getHiveStatus(),
          SecurityBridge.getHostedMcpCapabilities(),
          SecurityBridge.getSystemResources(),
        ]);
        setSettings(s);
        setHiveStatus(hs);
        setMcpCaps(caps);
        setResources(res);
      } catch (e: unknown) {
        setError(e instanceof Error ? e.message : String(e));
      }
      await Promise.all([runScan(), refreshNetwork()]);
      unlisteners.push(await SecurityBridge.onNetworkSnapshot((snap) => setNetwork(snap)));
      unlisteners.push(await SecurityBridge.onResourceMetrics((m) => setResources(m)));
      unlisteners.push(
        await SecurityBridge.onTrialOfferTriggered((m) => {
          setTrialModalMetrics((curr) => curr ?? m);
        })
      );
    })();

    const pollNet = window.setInterval(refreshNetwork, 2000);
    return () => {
      window.clearInterval(pollNet);
      unlisteners.forEach((fn) => fn());
    };
  }, [runScan, refreshNetwork]);

  const handleConnectHive = async (params: {
    backendUrl: string;
    authToken?: string;
    hostedLlmApiUrl?: string;
    hostedMcpUrl?: string;
    hostedFifoQueueUrl?: string;
  }) => {
    setConnecting(true);
    setError(null);
    setBanner(null);
    try {
      const status = await SecurityBridge.connectHive(params);
      setHiveStatus(status);
      const [s, caps, sk] = await Promise.all([
        SecurityBridge.getSettings(),
        SecurityBridge.getHostedMcpCapabilities(),
        SecurityBridge.vaultGetSubscriptionKeyStatus(),
      ]);
      setSettings(s);
      setMcpCaps(caps);
      setSubKeyStatus(sk);
      if (status.connected) {
        const overview = await SecurityBridge.fetchHiveOverview().catch(() => null);
        if (overview) setHiveOverview(overview);
        setBanner(
          status.pq_tunnel.active
            ? `Post-Quantum ML-KEM-768 Paid Bridge connected to ${params.backendUrl}.`
            : `Paid Plan connected to ${params.backendUrl}.`
        );
      }
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setConnecting(false);
    }
  };

  const handleRekeyPq = async () => {
    setError(null);
    try {
      const pq = await SecurityBridge.establishPqTunnel();
      setHiveStatus(await SecurityBridge.getHiveStatus());
      setBanner(`Rotated ML-KEM-768 session key (session ${pq.session_id_prefix}…).`);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleDisconnectHive = async () => {
    setError(null);
    const status = await SecurityBridge.disconnectHive();
    setHiveStatus(status);
    setHiveOverview(null);
    setMcpCaps(null);
    setSettings(await SecurityBridge.getSettings());
    setBanner('Disconnected from Paid Plan & wiped ML-KEM-768 session keys. Returned to 100% Offline Mode.');
  };

  const handleSyncMcp = async () => {
    setError(null);
    try {
      const caps = await SecurityBridge.syncHostedMcp();
      setMcpCaps(caps);
      setHiveStatus(await SecurityBridge.getHiveStatus());
      setBanner(
        caps.connected
          ? `Synced ${caps.tools.length} Hosted Hive Mind MCP tools for local Routa.`
          : `MCP sync warning: ${caps.error || 'unreachable'}`
      );
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    }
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
      a.download = `nefertiti-hive-audit-${new Date().toISOString().slice(0, 19).replace(/[:T]/g, '-')}.json`;
      a.click();
      URL.revokeObjectURL(url);
      setBanner('Exported full Hive GUI local audit JSON.');
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleSaveSettings = async (next: AppSettings) => {
    setError(null);
    const saved = await SecurityBridge.updateSettings(next);
    setSettings(saved);
    setBanner('Local Hive GUI settings saved.');
    await Promise.all([runScan(), refreshNetwork()]);
  };

  const handleTrialSnooze = async () => {
    setTrialModalMetrics(null);
    if (isTauriRuntime()) {
      await SecurityBridge.dismissTrialOffer(false);
    }
  };

  const handleTrialDismissForever = async () => {
    setTrialModalMetrics(null);
    if (isTauriRuntime()) {
      await SecurityBridge.dismissTrialOffer(true);
    }
  };

  const handleActivateTrial = async () => {
    setTrialModalMetrics(null);
    setConnecting(true);
    setError(null);
    setBanner(null);
    try {
      if (isTauriRuntime()) {
        await SecurityBridge.dismissTrialOffer(false);
        const status = await SecurityBridge.activateFree14DayTrial(settings.hive_backend_url);
        setHiveStatus(status);
        const [s, caps, sk] = await Promise.all([
          SecurityBridge.getSettings(),
          SecurityBridge.getHostedMcpCapabilities(),
          SecurityBridge.vaultGetSubscriptionKeyStatus(),
        ]);
        setSettings(s);
        setMcpCaps(caps);
        setSubKeyStatus(sk);
        setTab('hive');
        setBanner(
          'Anonymous 14-Day Free Trial activated over ML-KEM-768 Post-Quantum Bridge! (Unlock Local Vault to persist key across restarts.)'
        );
      }
    } catch (e: unknown) {
      setTab('hive');
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setConnecting(false);
    }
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
            <div style={{ fontSize: '0.72rem', color: '#94a3b8' }}>Hive &amp; Security GUI</div>
          </div>
        </div>

        <nav style={{ display: 'flex', flexDirection: 'column', gap: '0.25rem', flex: 1 }}>
          <button className={`nav-item ${tab === 'overview' ? 'active' : ''}`} onClick={() => setTab('overview')}>
            <Shield size={16} />
            <span>Overview</span>
          </button>
          <button className={`nav-item ${tab === 'network' ? 'active' : ''}`} onClick={() => setTab('network')}>
            <Globe size={16} />
            <span>Network Monitor</span>
          </button>
          <button className={`nav-item ${tab === 'chat' ? 'active' : ''}`} onClick={() => setTab('chat')}>
            <MessageSquare size={16} />
            <span>Chat</span>
          </button>
          <button className={`nav-item ${tab === 'kanban' ? 'active' : ''}`} onClick={() => setTab('kanban')}>
            <Kanban size={16} />
            <span>Kanban Board</span>
          </button>
          <button className={`nav-item ${tab === 'vault' ? 'active' : ''}`} onClick={() => setTab('vault')}>
            <KeyRound size={16} />
            <span>Local Vault</span>
          </button>
          <button className={`nav-item ${tab === 'findings' ? 'active' : ''}`} onClick={() => setTab('findings')}>
            <AlertTriangle size={16} />
            <span>Findings ({openCount})</span>
          </button>
          <button className={`nav-item ${tab === 'hive' ? 'active' : ''}`} onClick={() => setTab('hive')}>
            <Link2 size={16} />
            <span>Plan &amp; PQ Bridge</span>
          </button>
          <button className={`nav-item ${tab === 'settings' ? 'active' : ''}`} onClick={() => setTab('settings')}>
            <Settings size={16} />
            <span>Settings</span>
          </button>
        </nav>

        {/* Live Local CPU / RAM Load & Mode Footer */}
        <div
          style={{
            padding: '0.7rem',
            borderRadius: '0.7rem',
            background: '#0d111b',
            border: '1px solid rgba(148,163,184,0.16)',
            fontSize: '0.74rem',
            color: '#94a3b8',
            display: 'flex',
            flexDirection: 'column',
            gap: '0.35rem',
          }}
        >
          <div style={{ fontWeight: 700, color: hiveStatus.connected ? '#38bdf8' : '#c0fd12' }}>
            {hiveStatus.connected
              ? hiveStatus.pq_tunnel.active
                ? '● Paid Plan (ML-KEM-768)'
                : '● Paid Plan Connected'
              : '● Offline by Default'}
          </div>
          {resources && (
            <div style={{ display: 'flex', justifyContent: 'space-between', fontFamily: 'ui-monospace, monospace', fontSize: '0.7rem' }}>
              <span style={{ color: resources.cpu_percent >= 95 ? '#fbbf24' : '#94a3b8' }}>
                CPU {resources.cpu_percent.toFixed(0)}%
              </span>
              <span style={{ color: resources.ram_percent >= 95 ? '#fbbf24' : '#94a3b8' }}>
                RAM {resources.ram_percent.toFixed(0)}%
              </span>
            </div>
          )}
          <div>Native Rust · Local Vault · Zero-Log</div>
        </div>
      </aside>

      <main className="main-area">
        {error && (
          <div
            style={{
              marginBottom: '0.85rem',
              padding: '0.7rem 1rem',
              borderRadius: '0.7rem',
              background: 'rgba(239,68,68,0.14)',
              border: '1px solid rgba(239,68,68,0.45)',
              color: '#fca5a5',
              fontSize: '0.83rem',
            }}
          >
            {error}
          </div>
        )}
        {banner && (
          <div
            style={{
              marginBottom: '0.85rem',
              padding: '0.7rem 1rem',
              borderRadius: '0.7rem',
              background: 'rgba(16,185,129,0.14)',
              border: '1px solid rgba(16,185,129,0.45)',
              color: '#6ee7b7',
              fontSize: '0.83rem',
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
            routaStatus={routaStatus}
            vaultStatus={vaultStatus}
            hiveStatus={hiveStatus}
            hiveOverview={hiveOverview}
            scanning={scanning}
            onScan={runScan}
            onNavigate={setTab}
          />
        )}
        {tab === 'network' && <NetworkMonitor network={network} onRefresh={refreshNetwork} />}
        {tab === 'chat' && (
          <ChatPanel
            settings={settings}
            hiveStatus={hiveStatus}
            onGoalCommitted={(count) =>
              setBanner(`Queen Goal confirmed — added ${count} cards to your local Routa Kanban Backlog.`)
            }
            onNavigate={setTab}
          />
        )}
        {tab === 'kanban' && <KanbanPanel hiveStatus={hiveStatus} onNavigate={setTab} />}
        {tab === 'vault' && (
          <VaultPanel onStatusChange={setVaultStatus} onSubscriptionKeyChange={setSubKeyStatus} />
        )}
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
            settings={settings}
            hiveStatus={hiveStatus}
            subKeyStatus={subKeyStatus}
            hiveOverview={hiveOverview}
            mcpCaps={mcpCaps}
            connecting={connecting}
            onConnect={handleConnectHive}
            onActivateTrial={handleActivateTrial}
            onDisconnect={handleDisconnectHive}
            onRekeyPq={handleRekeyPq}
            onSyncMcp={handleSyncMcp}
            onRefreshOverview={refreshHiveOverview}
            onNavigate={setTab}
          />
        )}
        {tab === 'settings' && <SettingsPanel settings={settings} onSave={handleSaveSettings} />}
      </main>

      {trialModalMetrics && !hiveStatus.paid_plan_enabled && (
        <TrialOfferModal
          metrics={trialModalMetrics}
          onActivateTrial={handleActivateTrial}
          onSnooze={handleTrialSnooze}
          onDismissForever={handleTrialDismissForever}
        />
      )}
    </div>
  );
};
