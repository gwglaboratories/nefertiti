import React from 'react';
import {
  CheckCircle2,
  Circle,
  Cpu,
  Download,
  ExternalLink,
  KeyRound,
  Link2,
  MessageSquare,
  ShieldCheck,
  Sparkles,
  X,
} from 'lucide-react';
import { SecurityBridge } from '../services/tauri';
import type {
  AppTab,
  HiveConnectionStatus,
  LocalEnginesSnapshot,
  PostureReport,
  VaultStatus,
} from '../types/security';

const OLLAMA_DOWNLOAD_URL = 'https://ollama.com/download';

interface Props {
  posture: PostureReport | null;
  enginesStatus: LocalEnginesSnapshot | null;
  vaultStatus: VaultStatus | null;
  hiveStatus: HiveConnectionStatus;
  onScan: () => void;
  onStartLayaDownload: () => void;
  onNavigate: (tab: AppTab) => void;
  onClose: () => void;
}

export const QuickStartModal: React.FC<Props> = ({
  posture,
  enginesStatus,
  vaultStatus,
  hiveStatus,
  onScan,
  onStartLayaDownload,
  onNavigate,
  onClose,
}) => {
  const layaInstalled = Boolean(enginesStatus?.laya_model?.installed);
  const layaDownloading = Boolean(enginesStatus?.laya_model?.downloading);
  const vaultReady = Boolean(vaultStatus?.initialized);
  const scanDone = Boolean(posture?.scanned_at);

  const jump = (tab: AppTab) => {
    onNavigate(tab);
    onClose();
  };

  const openExternal = (url: string) => {
    SecurityBridge.openExternalUrl(url).catch(() => {});
  };

  return (
    <div
      style={{
        position: 'fixed',
        inset: 0,
        zIndex: 1000,
        background: 'rgba(4, 6, 12, 0.82)',
        backdropFilter: 'blur(5px)',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        padding: '1.25rem',
      }}
    >
      <div
        className="card"
        style={{
          maxWidth: '610px',
          width: '100%',
          maxHeight: '90vh',
          overflowY: 'auto',
          borderColor: 'rgba(192, 253, 18, 0.45)',
          background: '#0d111d',
          boxShadow: '0 24px 64px rgba(0, 0, 0, 0.72)',
          display: 'flex',
          flexDirection: 'column',
          gap: '1rem',
        }}
      >
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: '0.75rem' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.65rem' }}>
            <div
              style={{
                width: '38px',
                height: '38px',
                borderRadius: '0.75rem',
                background: 'rgba(192, 253, 18, 0.14)',
                border: '1px solid rgba(192, 253, 18, 0.45)',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
              }}
            >
              <Sparkles size={19} color="#c0fd12" />
            </div>
            <div>
              <div style={{ fontWeight: 800, fontSize: '1.08rem', color: '#f8fafc' }}>
                Nefertiti AI Quick Start Guide
              </div>
              <div style={{ fontSize: '0.78rem', color: '#94a3b8' }}>
                Complete these steps to set up private offline AI, security monitoring, and optional Cloud Plan offloading.
              </div>
            </div>
          </div>
          <button
            type="button"
            className="btn"
            style={{ padding: '0.32rem 0.5rem' }}
            onClick={onClose}
            aria-label="Close Quick Start Guide"
          >
            <X size={15} />
          </button>
        </div>

        <div style={{ display: 'flex', flexDirection: 'column', gap: '0.65rem' }}>
          {/* Step 1 */}
          <div
            style={{
              padding: '0.75rem 0.9rem',
              borderRadius: '0.75rem',
              background: '#090d17',
              border: '1px solid rgba(148, 163, 184, 0.2)',
              display: 'flex',
              justifyContent: 'space-between',
              alignItems: 'center',
              gap: '0.75rem',
              flexWrap: 'wrap',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'flex-start', gap: '0.6rem', flex: 1 }}>
              {scanDone ? (
                <CheckCircle2 size={18} color="#34d399" style={{ marginTop: '2px', flexShrink: 0 }} />
              ) : (
                <Circle size={18} color="#64748b" style={{ marginTop: '2px', flexShrink: 0 }} />
              )}
              <div>
                <div style={{ fontWeight: 700, fontSize: '0.86rem', color: '#f8fafc' }}>
                  1. Review Overview &amp; Run Security Check
                </div>
                <div style={{ fontSize: '0.77rem', color: '#94a3b8', marginTop: '0.15rem' }}>
                  Scans open ports &amp; vulnerabilities. Passive network intrusion monitoring is always active and flags anomalies automatically in <strong>Security Alerts</strong>.
                </div>
              </div>
            </div>
            <button
              type="button"
              className="btn"
              onClick={() => {
                onScan();
                onClose();
              }}
            >
              <ShieldCheck size={14} color="#34d399" />
              <span>Run Check</span>
            </button>
          </div>

          {/* Step 2 */}
          <div
            style={{
              padding: '0.75rem 0.9rem',
              borderRadius: '0.75rem',
              background: '#090d17',
              border: '1px solid rgba(148, 163, 184, 0.2)',
              display: 'flex',
              justifyContent: 'space-between',
              alignItems: 'center',
              gap: '0.75rem',
              flexWrap: 'wrap',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'flex-start', gap: '0.6rem', flex: 1 }}>
              {layaInstalled ? (
                <CheckCircle2 size={18} color="#34d399" style={{ marginTop: '2px', flexShrink: 0 }} />
              ) : (
                <Circle size={18} color="#38bdf8" style={{ marginTop: '2px', flexShrink: 0 }} />
              )}
              <div>
                <div style={{ fontWeight: 700, fontSize: '0.86rem', color: '#f8fafc' }}>
                  2. Download the Laya Decision Model (Recommended)
                </div>
                <div style={{ fontSize: '0.77rem', color: '#94a3b8', marginTop: '0.15rem' }}>
                  Enables smarter routing, clarifying questions, and natural conversations completely offline (~804 MB background download).
                </div>
              </div>
            </div>
            {layaInstalled ? (
              <span className="pill" style={{ color: '#6ee7b7', background: 'rgba(52,211,153,0.14)', border: '1px solid rgba(52,211,153,0.4)' }}>
                Installed
              </span>
            ) : (
              <button
                type="button"
                className="btn btn-lime"
                disabled={layaDownloading}
                onClick={() => {
                  onStartLayaDownload();
                  onClose();
                }}
              >
                <Download size={14} />
                <span>{layaDownloading ? 'Downloading...' : 'Download Laya'}</span>
              </button>
            )}
          </div>

          {/* Step 3 */}
          <div
            style={{
              padding: '0.75rem 0.9rem',
              borderRadius: '0.75rem',
              background: '#090d17',
              border: '1px solid rgba(148, 163, 184, 0.2)',
              display: 'flex',
              justifyContent: 'space-between',
              alignItems: 'center',
              gap: '0.75rem',
              flexWrap: 'wrap',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'flex-start', gap: '0.6rem', flex: 1 }}>
              {vaultReady ? (
                <CheckCircle2 size={18} color="#34d399" style={{ marginTop: '2px', flexShrink: 0 }} />
              ) : (
                <Circle size={18} color="#fbbf24" style={{ marginTop: '2px', flexShrink: 0 }} />
              )}
              <div>
                <div style={{ fontWeight: 700, fontSize: '0.86rem', color: '#f8fafc' }}>
                  3. Set Up Your Local Password Vault
                </div>
                <div style={{ fontSize: '0.77rem', color: '#94a3b8', marginTop: '0.15rem' }}>
                  Store credentials needed by tasks and your Cloud Plan Product Key encrypted strictly on your computer.
                </div>
              </div>
            </div>
            <button type="button" className="btn" onClick={() => jump('vault')}>
              <KeyRound size={14} color="#fbbf24" />
              <span>{vaultReady ? 'Open Vault' : 'Set Up Vault'}</span>
            </button>
          </div>

          {/* Step 4 */}
          <div
            style={{
              padding: '0.75rem 0.9rem',
              borderRadius: '0.75rem',
              background: '#090d17',
              border: '1px solid rgba(148, 163, 184, 0.2)',
              display: 'flex',
              justifyContent: 'space-between',
              alignItems: 'center',
              gap: '0.75rem',
              flexWrap: 'wrap',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'flex-start', gap: '0.6rem', flex: 1 }}>
              {hiveStatus.connected ? (
                <CheckCircle2 size={18} color="#34d399" style={{ marginTop: '2px', flexShrink: 0 }} />
              ) : (
                <Cpu size={18} color="#c0fd12" style={{ marginTop: '2px', flexShrink: 0 }} />
              )}
              <div>
                <div style={{ fontWeight: 700, fontSize: '0.86rem', color: '#f8fafc' }}>
                  4. Start Chatting (Offline Ollama or Hosted Cloud Plan)
                </div>
                <div style={{ fontSize: '0.77rem', color: '#94a3b8', marginTop: '0.15rem' }}>
                  Chat offline with a local Ollama model on gaming-PC hardware, or connect a <strong>Cloud Plan</strong> (7-day card trial or Paid Beta via{' '}
                  <a
                    href="https://www.nefertitiai.com/billing"
                    onClick={(e) => {
                      e.preventDefault();
                      openExternal('https://www.nefertitiai.com/billing');
                    }}
                    style={{ color: '#38bdf8', textDecoration: 'underline' }}
                  >
                    nefertitiai.com/billing
                  </a>
                  ) for post-quantum encrypted, RAM-only server offloading with zero logs.
                </div>
              </div>
            </div>
            <div style={{ display: 'flex', gap: '0.4rem', flexWrap: 'wrap' }}>
              <button
                type="button"
                className="btn"
                onClick={() => openExternal(OLLAMA_DOWNLOAD_URL)}
                title="Open https://ollama.com/download in your browser"
              >
                <ExternalLink size={14} color="#38bdf8" />
                <span>Download Ollama</span>
              </button>
              <button type="button" className="btn" onClick={() => jump('chat')}>
                <MessageSquare size={14} />
                <span>Chat</span>
              </button>
              <button type="button" className="btn" onClick={() => jump('hive')}>
                <Link2 size={14} color="#c0fd12" />
                <span>Cloud Plan</span>
              </button>
            </div>
          </div>
        </div>

        <div style={{ display: 'flex', justifyContent: 'flex-end' }}>
          <button type="button" className="btn btn-lime" onClick={onClose}>
            <span>Got It — Go to Overview</span>
          </button>
        </div>
      </div>
    </div>
  );
};
