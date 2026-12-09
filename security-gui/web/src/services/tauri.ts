import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  AppSettings,
  DelegateResult,
  HiveConnectionStatus,
  HiveOverviewData,
  LocalFinding,
  NetworkSnapshot,
  PacketBatchResponse,
  PacketCaptureStatus,
  PostureReport,
} from '../types/security';

export const isTauriRuntime = (): boolean =>
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export const SecurityBridge = {
  async getNetworkSnapshot(): Promise<NetworkSnapshot> {
    return invoke<NetworkSnapshot>('get_network_snapshot');
  },

  async runPostureScan(): Promise<PostureReport> {
    return invoke<PostureReport>('run_posture_scan');
  },

  async getSettings(): Promise<AppSettings> {
    return invoke<AppSettings>('get_settings');
  },

  async updateSettings(settings: AppSettings): Promise<AppSettings> {
    return invoke<AppSettings>('update_settings', { settings });
  },

  async getHiveStatus(): Promise<HiveConnectionStatus> {
    return invoke<HiveConnectionStatus>('get_hive_status');
  },

  async connectHive(backendUrl: string, authToken: string): Promise<HiveConnectionStatus> {
    return invoke<HiveConnectionStatus>('connect_hive', {
      backendUrl,
      authToken,
    });
  },

  async disconnectHive(): Promise<HiveConnectionStatus> {
    return invoke<HiveConnectionStatus>('disconnect_hive');
  },

  async fetchHiveOverview(): Promise<HiveOverviewData> {
    return invoke<HiveOverviewData>('fetch_hive_overview');
  },

  async delegateRemediationToHive(finding: LocalFinding): Promise<DelegateResult> {
    return invoke<DelegateResult>('delegate_remediation_to_hive', { finding });
  },

  async exportAuditJson(): Promise<string> {
    return invoke<string>('export_audit_json');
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

  async onNetworkSnapshot(cb: (snapshot: NetworkSnapshot) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<NetworkSnapshot>('network:snapshot', (event) => cb(event.payload));
  },
};
