import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  AppSettings,
  ChatMessage,
  ChatReply,
  CloudJobUpdate,
  DelegateResult,
  FifoDispatchResult,
  GoalConfirmationRequest,
  HiveConnectionStatus,
  HiveOverviewData,
  HostedMcpCapabilities,
  KanbanBoardSnapshot,
  KanbanCard,
  LayaModelStatus,
  LocalEnginesSnapshot,
  LocalFinding,
  NetworkSnapshot,
  PacketBatchResponse,
  PacketCaptureStatus,
  PostureReport,
  PqTunnelStatus,
  RoutaStatus,
  SubscriptionKeyStatus,
  SystemResourceMetrics,
  VaultEntryInput,
  VaultEntrySummary,
  VaultStatus,
} from '../types/security';

export const isTauriRuntime = (): boolean =>
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export const SecurityBridge = {
  // Security & Packet Monitor
  async getNetworkSnapshot(): Promise<NetworkSnapshot> {
    return invoke<NetworkSnapshot>('get_network_snapshot');
  },
  async runPostureScan(): Promise<PostureReport> {
    return invoke<PostureReport>('run_posture_scan');
  },
  async getPassiveSecurityFindings(): Promise<LocalFinding[]> {
    return invoke<LocalFinding[]>('get_passive_security_findings');
  },
  async getPacketStatus(): Promise<PacketCaptureStatus> {
    return invoke<PacketCaptureStatus>('get_packet_status');
  },
  async getPackets(sinceSeq?: number | null, limit = 2000): Promise<PacketBatchResponse> {
    return invoke<PacketBatchResponse>('get_packets', {
      sinceSeq: sinceSeq ?? null,
      limit,
    });
  },
  async setPacketCapturePaused(paused: boolean): Promise<PacketCaptureStatus> {
    return invoke<PacketCaptureStatus>('set_packet_capture_paused', { paused });
  },
  async clearPacketBuffer(): Promise<PacketCaptureStatus> {
    return invoke<PacketCaptureStatus>('clear_packet_buffer');
  },
  async exportPacketsJson(): Promise<string> {
    return invoke<string>('export_packets_json');
  },
  async exportPacketsCsv(): Promise<string> {
    return invoke<string>('export_packets_csv');
  },
  async exportAuditJson(): Promise<string> {
    return invoke<string>('export_audit_json');
  },

  // Local Encrypted Vault
  async vaultStatus(): Promise<VaultStatus> {
    return invoke<VaultStatus>('vault_status');
  },
  async vaultUnlock(masterPassword: string): Promise<VaultStatus> {
    return invoke<VaultStatus>('vault_unlock', { masterPassword });
  },
  async vaultLock(): Promise<VaultStatus> {
    return invoke<VaultStatus>('vault_lock');
  },
  async vaultList(): Promise<VaultEntrySummary[]> {
    return invoke<VaultEntrySummary[]>('vault_list');
  },
  async vaultUpsert(entry: VaultEntryInput): Promise<VaultEntrySummary> {
    return invoke<VaultEntrySummary>('vault_upsert', { entry });
  },
  async vaultReveal(id: string): Promise<string> {
    return invoke<string>('vault_reveal', { id });
  },
  async vaultDelete(id: string): Promise<VaultStatus> {
    return invoke<VaultStatus>('vault_delete', { id });
  },
  async vaultGetSubscriptionKeyStatus(): Promise<SubscriptionKeyStatus> {
    return invoke<SubscriptionKeyStatus>('vault_get_subscription_key_status');
  },
  async vaultSetSubscriptionKey(productKey: string): Promise<SubscriptionKeyStatus> {
    return invoke<SubscriptionKeyStatus>('vault_set_subscription_key', { productKey });
  },
  async vaultClearSubscriptionKey(): Promise<SubscriptionKeyStatus> {
    return invoke<SubscriptionKeyStatus>('vault_clear_subscription_key');
  },

  // System CPU/RAM Resource Monitor & 95% Trial Offer
  async getSystemResources(): Promise<SystemResourceMetrics> {
    return invoke<SystemResourceMetrics>('get_system_resources');
  },
  async dismissTrialOffer(permanent = false): Promise<void> {
    return invoke<void>('dismiss_trial_offer', { permanent });
  },

  // Local Routa & Kanban Board
  async routaStatus(): Promise<RoutaStatus> {
    return invoke<RoutaStatus>('routa_status');
  },
  async routaStartOrConnect(): Promise<RoutaStatus> {
    return invoke<RoutaStatus>('routa_start_or_connect');
  },
  async routaStop(): Promise<RoutaStatus> {
    return invoke<RoutaStatus>('routa_stop');
  },
  // Bundled Guardrails & Laya Sidecars + Opt-In Laya Model Downloader
  async enginesStatus(): Promise<LocalEnginesSnapshot> {
    return invoke<LocalEnginesSnapshot>('engines_status');
  },
  async enginesStartOrConnect(): Promise<LocalEnginesSnapshot> {
    return invoke<LocalEnginesSnapshot>('engines_start_or_connect');
  },
  async enginesStop(): Promise<LocalEnginesSnapshot> {
    return invoke<LocalEnginesSnapshot>('engines_stop');
  },
  async layaModelStatus(): Promise<LayaModelStatus> {
    return invoke<LayaModelStatus>('laya_model_status');
  },
  async layaModelStartDownload(
    releaseUrl?: string | null,
    expectedSha256?: string | null
  ): Promise<LayaModelStatus> {
    return invoke<LayaModelStatus>('laya_model_start_download', {
      releaseUrl: releaseUrl ?? null,
      expectedSha256: expectedSha256 ?? null,
    });
  },
  async layaModelCancelDownload(): Promise<LayaModelStatus> {
    return invoke<LayaModelStatus>('laya_model_cancel_download');
  },
  async layaModelImportArchive(
    archivePath: string,
    expectedSha256?: string | null
  ): Promise<LayaModelStatus> {
    return invoke<LayaModelStatus>('laya_model_import_archive', {
      archivePath,
      expectedSha256: expectedSha256 ?? null,
    });
  },
  async kanbanGetBoard(): Promise<KanbanBoardSnapshot> {
    return invoke<KanbanBoardSnapshot>('kanban_get_board');
  },
  async kanbanCreateCard(
    title: string,
    description: string,
    columnId: string,
    labels: string[]
  ): Promise<KanbanCard> {
    return invoke<KanbanCard>('kanban_create_card', {
      title,
      description,
      columnId,
      labels,
    });
  },
  async kanbanMoveCard(
    cardId: string,
    targetColumnId: string,
    comment?: string | null
  ): Promise<void> {
    return invoke<void>('kanban_move_card', {
      cardId,
      targetColumnId,
      comment: comment ?? null,
    });
  },
  async kanbanDeleteCard(cardId: string): Promise<void> {
    return invoke<void>('kanban_delete_card', { cardId });
  },
  async kanbanCommitGoal(goal: GoalConfirmationRequest): Promise<KanbanCard[]> {
    return invoke<KanbanCard[]>('kanban_commit_goal', { goal });
  },
  async kanbanDelegateNextBacklogFifo(): Promise<FifoDispatchResult> {
    return invoke<FifoDispatchResult>('kanban_delegate_next_backlog_fifo');
  },
  async kanbanPollCloudJobs(): Promise<CloudJobUpdate[]> {
    return invoke<CloudJobUpdate[]>('kanban_poll_cloud_jobs');
  },

  // Chat & Queen Goal Confirmation
  async chatGetHistory(): Promise<ChatMessage[]> {
    return invoke<ChatMessage[]>('chat_get_history');
  },
  async chatClearHistory(): Promise<void> {
    return invoke<void>('chat_clear_history');
  },
  async chatSendMessage(
    prompt: string,
    forceHiveGoal = false,
    includeDiagnostics = false
  ): Promise<ChatReply> {
    return invoke<ChatReply>('chat_send_message', {
      prompt,
      forceHiveGoal,
      includeDiagnostics,
    });
  },

  // Settings & Paid Plan Cloud Bridge
  async getSettings(): Promise<AppSettings> {
    return invoke<AppSettings>('get_settings');
  },
  async updateSettings(settings: AppSettings): Promise<AppSettings> {
    return invoke<AppSettings>('update_settings', { settings });
  },
  async getHiveStatus(): Promise<HiveConnectionStatus> {
    return invoke<HiveConnectionStatus>('get_hive_status');
  },
  async establishPqTunnel(backendUrl?: string): Promise<PqTunnelStatus> {
    return invoke<PqTunnelStatus>('establish_pq_tunnel', { backendUrl: backendUrl ?? null });
  },
  async activateFree14DayTrial(backendUrl?: string): Promise<HiveConnectionStatus> {
    return invoke<HiveConnectionStatus>('activate_free_14_day_trial', {
      backendUrl: backendUrl ?? null,
    });
  },
  async connectHive(params: {
    backendUrl: string;
    authToken?: string;
    hostedLlmApiUrl?: string;
    hostedMcpUrl?: string;
    hostedFifoQueueUrl?: string;
  }): Promise<HiveConnectionStatus> {
    return invoke<HiveConnectionStatus>('connect_hive', {
      backendUrl: params.backendUrl,
      authToken: params.authToken ?? null,
      hostedLlmApiUrl: params.hostedLlmApiUrl ?? null,
      hostedMcpUrl: params.hostedMcpUrl ?? null,
      hostedFifoQueueUrl: params.hostedFifoQueueUrl ?? null,
    });
  },
  async disconnectHive(): Promise<HiveConnectionStatus> {
    return invoke<HiveConnectionStatus>('disconnect_hive');
  },
  async syncHostedMcp(): Promise<HostedMcpCapabilities> {
    return invoke<HostedMcpCapabilities>('sync_hosted_mcp');
  },
  async getHostedMcpCapabilities(): Promise<HostedMcpCapabilities | null> {
    return invoke<HostedMcpCapabilities | null>('get_hosted_mcp_capabilities');
  },
  async fetchHiveOverview(): Promise<HiveOverviewData> {
    return invoke<HiveOverviewData>('fetch_hive_overview');
  },
  async delegateRemediationToHive(finding: LocalFinding): Promise<DelegateResult> {
    return invoke<DelegateResult>('delegate_remediation_to_hive', { finding });
  },
  async openExternalUrl(url: string): Promise<void> {
    const trimmed = url.trim();
    if (!trimmed) return;
    if (isTauriRuntime()) {
      return invoke<void>('open_external_url', { url: trimmed });
    }
    window.open(trimmed, '_blank', 'noopener,noreferrer');
  },

  async onNetworkSnapshot(cb: (snapshot: NetworkSnapshot) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<NetworkSnapshot>('network:snapshot', (event) => cb(event.payload));
  },
  async onResourceMetrics(cb: (metrics: SystemResourceMetrics) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<SystemResourceMetrics>('system:resource_metrics', (event) => cb(event.payload));
  },
  async onTrialOfferTriggered(cb: (metrics: SystemResourceMetrics) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<SystemResourceMetrics>('system:trial_offer_triggered', (event) => cb(event.payload));
  },
  async onCloudJobUpdated(cb: (update: CloudJobUpdate) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<CloudJobUpdate>('kanban:cloud_job_updated', (event) => cb(event.payload));
  },
  async onLayaModelProgress(cb: (status: LayaModelStatus) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<LayaModelStatus>('engines:laya_model_progress', (event) => cb(event.payload));
  },
};
