import React, { useCallback, useEffect, useState } from 'react';
import { CheckCircle2, Download, FolderUp, RefreshCw, Save, Settings, X } from 'lucide-react';
import { isTauriRuntime, SecurityBridge } from '../services/tauri';
import type { AppSettings, LocalEnginesSnapshot, LocalLlmStatus } from '../types/security';

interface Props {
  settings: AppSettings;
  enginesStatus: LocalEnginesSnapshot | null;
  onSave: (next: AppSettings) => Promise<void>;
  onStartLayaDownload: () => Promise<void>;
  onCancelLayaDownload: () => Promise<void>;
  onImportLayaArchive: (archivePath: string) => Promise<void>;
}

export const SettingsPanel: React.FC<Props> = ({
  settings,
  enginesStatus,
  onSave,
  onStartLayaDownload,
  onCancelLayaDownload,
  onImportLayaArchive,
}) => {
  const [scanInterval, setScanInterval] = useState(settings.scan_interval_sec);
  const [trustedText, setTrustedText] = useState(settings.trusted_hosts.join('\n'));
  const [pathsText, setPathsText] = useState(settings.extra_scan_paths.join('\n'));
  const [localLlmUrl, setLocalLlmUrl] = useState(settings.local_llm_url);
  const [localLlmModel, setLocalLlmModel] = useState(settings.local_llm_model);
  const [localRoutaUrl, setLocalRoutaUrl] = useState(settings.local_routa_url);
  const [localRoutaBinary, setLocalRoutaBinary] = useState(settings.local_routa_binary);
  const [localLayaUrl, setLocalLayaUrl] = useState(settings.local_laya_url);
  const [localResearchUrl, setLocalResearchUrl] = useState(settings.local_research_url);
  const [localTtsUrl, setLocalTtsUrl] = useState(settings.local_tts_url || 'http://127.0.0.1:3002');
  const [localSttUrl, setLocalSttUrl] = useState(settings.local_stt_url || 'http://127.0.0.1:8006');
  const [ttsVoice, setTtsVoice] = useState(settings.tts_voice || 'expr-voice-2-f');
  const [webResearchEnabled, setWebResearchEnabled] = useState(settings.web_research_enabled);
  const [layaModelReleaseUrl, setLayaModelReleaseUrl] = useState(settings.laya_model_release_url);
  const [layaModelSha256, setLayaModelSha256] = useState(settings.laya_model_sha256);
  const [offlineArchivePath, setOfflineArchivePath] = useState('');
  const [importingArchive, setImportingArchive] = useState(false);
  const [hostedLlmModel, setHostedLlmModel] = useState(settings.hosted_llm_model);
  const [emailFinalResults, setEmailFinalResults] = useState(settings.email_final_results);
  const [notificationEmail, setNotificationEmail] = useState(settings.notification_email);
  const [saving, setSaving] = useState(false);
  const [localLlmStatus, setLocalLlmStatus] = useState<LocalLlmStatus | null>(null);
  const [probingLocalLlm, setProbingLocalLlm] = useState(false);

  const probeLocalModels = useCallback(async (urlOverride?: string) => {
    if (!isTauriRuntime()) return;
    setProbingLocalLlm(true);
    try {
      const status = await SecurityBridge.listLocalLlmModels(urlOverride ?? localLlmUrl);
      setLocalLlmStatus(status);
    } catch (err) {
      setLocalLlmStatus({
        reachable: false,
        api_url: urlOverride ?? localLlmUrl,
        models: [],
        resolved_model: null,
        error: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setProbingLocalLlm(false);
    }
  }, [localLlmUrl]);

  useEffect(() => {
    probeLocalModels(settings.local_llm_url);
  }, [settings.local_llm_url]);

  useEffect(() => {
    setScanInterval(settings.scan_interval_sec);
    setTrustedText(settings.trusted_hosts.join('\n'));
    setPathsText(settings.extra_scan_paths.join('\n'));
    setLocalLlmUrl(settings.local_llm_url);
    setLocalLlmModel(settings.local_llm_model);
    setLocalRoutaUrl(settings.local_routa_url);
    setLocalRoutaBinary(settings.local_routa_binary);
    setLocalLayaUrl(settings.local_laya_url);
    setLocalResearchUrl(settings.local_research_url);
    setLocalTtsUrl(settings.local_tts_url || 'http://127.0.0.1:3002');
    setLocalSttUrl(settings.local_stt_url || 'http://127.0.0.1:8006');
    setTtsVoice(settings.tts_voice || 'expr-voice-2-f');
    setWebResearchEnabled(settings.web_research_enabled);
    setLayaModelReleaseUrl(settings.laya_model_release_url);
    setLayaModelSha256(settings.laya_model_sha256);
    setHostedLlmModel(settings.hosted_llm_model);
    setEmailFinalResults(settings.email_final_results);
    setNotificationEmail(settings.notification_email);
  }, [settings]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    try {
      await onSave({
        ...settings,
        scan_interval_sec: Math.max(15, Number(scanInterval) || 60),
        trusted_hosts: trustedText
          .split('\n')
          .map((s) => s.trim())
          .filter(Boolean),
        extra_scan_paths: pathsText
          .split('\n')
          .map((s) => s.trim())
          .filter(Boolean),
        local_llm_url: localLlmUrl.trim() || 'http://127.0.0.1:11434',
        local_llm_model: localLlmModel.trim() || 'llama3.2',
        local_routa_url: localRoutaUrl.trim() || 'http://127.0.0.1:3210',
        local_routa_binary: localRoutaBinary.trim(),
        local_guardrails_url: settings.local_guardrails_url || 'http://127.0.0.1:8000',
        local_laya_url: localLayaUrl.trim() || 'http://127.0.0.1:8088',
        local_research_url: localResearchUrl.trim() || 'http://127.0.0.1:8180',
        local_tts_url: localTtsUrl.trim() || 'http://127.0.0.1:3002',
        local_stt_url: localSttUrl.trim() || 'http://127.0.0.1:8006',
        tts_voice: ttsVoice.trim() || 'expr-voice-2-f',
        web_research_enabled: webResearchEnabled,
        laya_model_release_url: layaModelReleaseUrl.trim(),
        laya_model_sha256: layaModelSha256.trim(),
        hosted_llm_model: hostedLlmModel.trim() || 'nefertiti-no-logs',
        email_final_results: emailFinalResults,
        notification_email: notificationEmail.trim(),
      });
    } finally {
      setSaving(false);
    }
  };

  const handleImportArchive = async () => {
    if (!offlineArchivePath.trim()) return;
    setImportingArchive(true);
    try {
      await onImportLayaArchive(offlineArchivePath.trim());
      setOfflineArchivePath('');
    } finally {
      setImportingArchive(false);
    }
  };

  const layaModel = enginesStatus?.laya_model ?? null;

  const textareaStyle: React.CSSProperties = {
    width: '100%',
    minHeight: '84px',
    background: '#090c14',
    border: '1px solid rgba(148,163,184,0.18)',
    borderRadius: '0.55rem',
    color: '#f8fafc',
    padding: '0.6rem 0.75rem',
    fontFamily: 'ui-monospace, monospace',
    fontSize: '0.8rem',
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem' }}>
      <div>
        <h1 style={{ margin: 0, fontSize: '1.35rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
          <Settings size={21} color="#c0fd12" />
          <span>Settings</span>
        </h1>
        <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.83rem' }}>
          Configure your offline AI model, task engine, trusted addresses, and folders to check for security issues.
        </p>
      </div>

      <form className="card" onSubmit={handleSubmit} style={{ display: 'flex', flexDirection: 'column', gap: '0.95rem' }}>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(240px, 1fr))', gap: '0.8rem' }}>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Offline AI Server Address (e.g. Ollama)</span>
            <input type="text" value={localLlmUrl} onChange={(e) => setLocalLlmUrl(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Offline AI Model Name</span>
            <div style={{ display: 'flex', gap: '0.4rem' }}>
              <input
                type="text"
                value={localLlmModel}
                onChange={(e) => setLocalLlmModel(e.target.value)}
                style={{ flex: 1, minWidth: 0 }}
              />
              <button
                type="button"
                className="btn"
                onClick={() => probeLocalModels(localLlmUrl)}
                disabled={probingLocalLlm}
                title="Detect models installed on your local Ollama / OpenAI server"
                style={{ whiteSpace: 'nowrap', padding: '0.35rem 0.65rem' }}
              >
                <RefreshCw size={13} className={probingLocalLlm ? 'spin' : ''} />
                <span>{probingLocalLlm ? 'Detecting...' : 'Detect'}</span>
              </button>
            </div>
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Local Task Engine Address</span>
            <input type="text" value={localRoutaUrl} onChange={(e) => setLocalRoutaUrl(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Custom Task Engine Path (optional)</span>
            <input
              type="text"
              value={localRoutaBinary}
              onChange={(e) => setLocalRoutaBinary(e.target.value)}
              placeholder="Found automatically if blank"
            />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Local Laya Engine Address</span>
            <input type="text" value={localLayaUrl} onChange={(e) => setLocalLayaUrl(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Local Research API Address</span>
            <input type="text" value={localResearchUrl} onChange={(e) => setLocalResearchUrl(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Local TTS Service Address (KittenTTS)</span>
            <input type="text" value={localTtsUrl} onChange={(e) => setLocalTtsUrl(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Local STT Service Address (Parakeet)</span>
            <input type="text" value={localSttUrl} onChange={(e) => setLocalSttUrl(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Voice (TTS)</span>
            <input type="text" value={ttsVoice} onChange={(e) => setTtsVoice(e.target.value)} placeholder="expr-voice-2-f" />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Cloud Plan AI Model</span>
            <input type="text" value={hostedLlmModel} onChange={(e) => setHostedLlmModel(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Security Check Interval (seconds)</span>
            <input type="number" min={15} value={scanInterval} onChange={(e) => setScanInterval(Number(e.target.value))} />
          </label>
        </div>

        {/* Detected Local Ollama / OpenAI Models */}
        {localLlmStatus && (
          <div
            style={{
              padding: '0.75rem 0.9rem',
              borderRadius: '0.65rem',
              background: '#0d111b',
              border: `1px solid ${localLlmStatus.reachable ? 'rgba(52,211,153,0.35)' : 'rgba(251,191,36,0.35)'}`,
              display: 'flex',
              flexDirection: 'column',
              gap: '0.5rem',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '0.5rem' }}>
              <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', fontSize: '0.8rem', fontWeight: 600, color: localLlmStatus.reachable ? '#6ee7b7' : '#fcd34d' }}>
                {localLlmStatus.reachable && <CheckCircle2 size={14} />}
                <span>
                  {localLlmStatus.reachable
                    ? `Local AI Server Connected (${localLlmStatus.api_url}) · ${localLlmStatus.models.length} model(s) installed`
                    : `Local AI Server Not Reachable at ${localLlmStatus.api_url}`}
                </span>
              </div>
              {localLlmStatus.reachable && localLlmStatus.resolved_model && localLlmStatus.resolved_model !== localLlmModel.trim() && (
                <span style={{ fontSize: '0.74rem', color: '#94a3b8' }}>
                  Auto-resolves to <strong style={{ color: '#c0fd12' }}>{localLlmStatus.resolved_model}</strong>
                </span>
              )}
            </div>
            {localLlmStatus.reachable && localLlmStatus.models.length > 0 ? (
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '0.4rem' }}>
                {localLlmStatus.models.map((m) => {
                  const selected = m.toLowerCase() === localLlmModel.trim().toLowerCase();
                  return (
                    <button
                      key={m}
                      type="button"
                      className={`btn ${selected ? 'btn-lime' : ''}`}
                      style={{ padding: '0.25rem 0.6rem', fontSize: '0.75rem' }}
                      onClick={() => setLocalLlmModel(m)}
                    >
                      {m}
                    </button>
                  );
                })}
              </div>
            ) : localLlmStatus.error ? (
              <div style={{ fontSize: '0.74rem', color: '#fca5a5' }}>{localLlmStatus.error}</div>
            ) : (
              <div style={{ fontSize: '0.74rem', color: '#94a3b8' }}>
                No models installed yet — run <code>ollama run llama3.2</code> in your terminal, then click Detect.
              </div>
            )}
          </div>
        )}

        {/* Opt-In Web Research */}
        <div
          style={{
            padding: '0.8rem 0.9rem',
            borderRadius: '0.65rem',
            background: '#0d111b',
            border: '1px solid rgba(148,163,184,0.18)',
            display: 'flex',
            flexDirection: 'column',
            gap: '0.35rem',
          }}
        >
          <label style={{ display: 'flex', alignItems: 'center', gap: '0.55rem', cursor: 'pointer', fontSize: '0.83rem', color: '#f8fafc', fontWeight: 600 }}>
            <input
              type="checkbox"
              checked={webResearchEnabled}
              onChange={(e) => setWebResearchEnabled(e.target.checked)}
              style={{ width: '16px', height: '16px', accentColor: '#c0fd12' }}
            />
            <span>Enable Web Research via bundled Research API</span>
          </label>
          <div style={{ fontSize: '0.75rem', color: '#94a3b8' }}>
            Off by default to keep Nefertiti strictly offline. When enabled, research prompts (or prompts containing URLs) retrieve live grounded web sources via the local Research API sidecar.
          </div>
        </div>

        {/* Bundled Laya AI Neural Model (Opt-In GitHub Release Download / Offline Archive Import) */}
        <div
          style={{
            padding: '0.85rem',
            borderRadius: '0.65rem',
            background: '#0d111b',
            border: '1px solid rgba(56,189,248,0.28)',
            display: 'flex',
            flexDirection: 'column',
            gap: '0.65rem',
          }}
        >
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.5rem' }}>
            <div>
              <div style={{ fontSize: '0.86rem', fontWeight: 700, color: '#f8fafc' }}>
                Laya Local AI Model ({layaModel?.installed ? 'Installed' : layaModel?.downloading ? `${layaModel.percent.toFixed(1)}%` : 'Not Downloaded'})
              </div>
              <div style={{ fontSize: '0.75rem', color: '#94a3b8' }}>
                Bundled Laya sidecar runs offline via cache/heuristics by default. Download the neural model in the background from Hugging Face (or a custom `.tar.gz` GitHub Release) or import an offline `.tar.gz` pack.
              </div>
            </div>
            <div style={{ display: 'flex', gap: '0.45rem' }}>
              {layaModel?.downloading ? (
                <button type="button" className="btn btn-danger" onClick={onCancelLayaDownload}>
                  <X size={14} />
                  <span>Cancel Download</span>
                </button>
              ) : (
                <button type="button" className="btn btn-lime" onClick={onStartLayaDownload}>
                  <Download size={14} />
                  <span>{layaModel?.installed ? 'Re-Download Model' : 'Download in Background'}</span>
                </button>
              )}
            </div>
          </div>

          {layaModel?.downloading && (
            <div style={{ height: '6px', width: '100%', borderRadius: '999px', background: '#1e293b', overflow: 'hidden' }}>
              <div
                style={{
                  height: '100%',
                  width: `${Math.max(2, Math.min(100, layaModel.percent))}%`,
                  background: 'linear-gradient(90deg, #38bdf8, #c0fd12)',
                }}
              />
            </div>
          )}

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(260px, 1fr))', gap: '0.65rem' }}>
            <label style={{ display: 'flex', flexDirection: 'column', gap: '0.25rem', fontSize: '0.77rem', color: '#cbd5e1' }}>
              <span>Model Source URL (Hugging Face base URL or .tar.gz Release)</span>
              <input
                type="text"
                value={layaModelReleaseUrl}
                onChange={(e) => setLayaModelReleaseUrl(e.target.value)}
              />
            </label>
            <label style={{ display: 'flex', flexDirection: 'column', gap: '0.25rem', fontSize: '0.77rem', color: '#cbd5e1' }}>
              <span>Optional Expected SHA-256 Checksum</span>
              <input
                type="text"
                value={layaModelSha256}
                onChange={(e) => setLayaModelSha256(e.target.value)}
                placeholder="64-char hex digest (recommended for verification)"
              />
            </label>
          </div>

          <div style={{ display: 'flex', gap: '0.5rem', alignItems: 'center', flexWrap: 'wrap' }}>
            <input
              type="text"
              value={offlineArchivePath}
              onChange={(e) => setOfflineArchivePath(e.target.value)}
              placeholder="Air-gapped install: paste local path to laya-model-v1.tar.gz..."
              style={{ flex: '1 1 280px' }}
            />
            <button
              type="button"
              className="btn"
              disabled={!offlineArchivePath.trim() || importingArchive}
              onClick={handleImportArchive}
            >
              <FolderUp size={14} />
              <span>{importingArchive ? 'Importing...' : 'Import Local Archive'}</span>
            </button>
          </div>
        </div>

        {/* Optional Final-Result Email Delivery */}
        <div
          style={{
            padding: '0.85rem',
            borderRadius: '0.65rem',
            background: '#0d111b',
            border: '1px solid rgba(148,163,184,0.18)',
            display: 'flex',
            flexDirection: 'column',
            gap: '0.6rem',
          }}
        >
          <label style={{ display: 'flex', alignItems: 'center', gap: '0.55rem', cursor: 'pointer', fontSize: '0.83rem', color: '#f8fafc', fontWeight: 600 }}>
            <input
              type="checkbox"
              checked={emailFinalResults}
              onChange={(e) => setEmailFinalResults(e.target.checked)}
              style={{ width: '16px', height: '16px', accentColor: '#c0fd12' }}
            />
            <span>Email me the final result when a Cloud Plan job finishes</span>
          </label>
          <div style={{ fontSize: '0.76rem', color: '#94a3b8' }}>
            Only the final completed summary is emailed — never individual task updates, and your email is never saved on the server.
          </div>
          {emailFinalResults && (
            <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1', maxWidth: '380px' }}>
              <span>Recipient Email Address</span>
              <input
                type="text"
                value={notificationEmail}
                onChange={(e) => setNotificationEmail(e.target.value)}
                placeholder="you@example.com"
              />
            </label>
          )}
        </div>

        <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
          <span>Trusted Network Addresses (one per line)</span>
          <textarea value={trustedText} onChange={(e) => setTrustedText(e.target.value)} style={textareaStyle} />
        </label>

        <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
          <span>Extra Folders to Check for Exposed Keys (one per line)</span>
          <textarea value={pathsText} onChange={(e) => setPathsText(e.target.value)} style={textareaStyle} />
        </label>

        <div>
          <button type="submit" className="btn btn-lime" disabled={saving}>
            <Save size={14} />
            <span>{saving ? 'Saving...' : 'Save Settings'}</span>
          </button>
        </div>
      </form>
    </div>
  );
};
