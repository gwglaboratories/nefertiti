import React, { useEffect, useState } from 'react';
import { Save, Settings } from 'lucide-react';
import type { AppSettings } from '../types/security';

interface Props {
  settings: AppSettings;
  onSave: (next: AppSettings) => Promise<void>;
}

export const SettingsPanel: React.FC<Props> = ({ settings, onSave }) => {
  const [scanInterval, setScanInterval] = useState(settings.scan_interval_sec);
  const [trustedText, setTrustedText] = useState(settings.trusted_hosts.join('\n'));
  const [pathsText, setPathsText] = useState(settings.extra_scan_paths.join('\n'));
  const [localLlmUrl, setLocalLlmUrl] = useState(settings.local_llm_url);
  const [localLlmModel, setLocalLlmModel] = useState(settings.local_llm_model);
  const [localRoutaUrl, setLocalRoutaUrl] = useState(settings.local_routa_url);
  const [localRoutaBinary, setLocalRoutaBinary] = useState(settings.local_routa_binary);
  const [hostedLlmModel, setHostedLlmModel] = useState(settings.hosted_llm_model);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setScanInterval(settings.scan_interval_sec);
    setTrustedText(settings.trusted_hosts.join('\n'));
    setPathsText(settings.extra_scan_paths.join('\n'));
    setLocalLlmUrl(settings.local_llm_url);
    setLocalLlmModel(settings.local_llm_model);
    setLocalRoutaUrl(settings.local_routa_url);
    setLocalRoutaBinary(settings.local_routa_binary);
    setHostedLlmModel(settings.hosted_llm_model);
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
        hosted_llm_model: hostedLlmModel.trim() || 'nefertiti-no-logs',
      });
    } finally {
      setSaving(false);
    }
  };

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
          <span>Local Hive GUI Settings</span>
        </h1>
        <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.83rem' }}>
          Configure your offline Local LLM, Local Routa binary/port, trusted IPs, and local posture scan paths.
        </p>
      </div>

      <form className="card" onSubmit={handleSubmit} style={{ display: 'flex', flexDirection: 'column', gap: '0.95rem' }}>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(240px, 1fr))', gap: '0.8rem' }}>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Local Offline LLM URL (Ollama / llama.cpp)</span>
            <input type="text" value={localLlmUrl} onChange={(e) => setLocalLlmUrl(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Local Offline LLM Model</span>
            <input type="text" value={localLlmModel} onChange={(e) => setLocalLlmModel(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Local Routa Server URL (127.0.0.1)</span>
            <input type="text" value={localRoutaUrl} onChange={(e) => setLocalRoutaUrl(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Custom Local Routa Binary Path (optional)</span>
            <input
              type="text"
              value={localRoutaBinary}
              onChange={(e) => setLocalRoutaBinary(e.target.value)}
              placeholder="Auto-detected if blank"
            />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Hosted Paid Plan LLM Model</span>
            <input type="text" value={hostedLlmModel} onChange={(e) => setHostedLlmModel(e.target.value)} />
          </label>
          <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
            <span>Posture Scan Interval (seconds, min 15)</span>
            <input type="number" min={15} value={scanInterval} onChange={(e) => setScanInterval(Number(e.target.value))} />
          </label>
        </div>

        <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
          <span>Trusted Hive Hosts / IP Prefixes (one per line)</span>
          <textarea value={trustedText} onChange={(e) => setTrustedText(e.target.value)} style={textareaStyle} />
        </label>

        <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.8rem', color: '#cbd5e1' }}>
          <span>Additional Local Paths to Scan for Keys/Certs (one per line)</span>
          <textarea value={pathsText} onChange={(e) => setPathsText(e.target.value)} style={textareaStyle} />
        </label>

        <div>
          <button type="submit" className="btn btn-lime" disabled={saving}>
            <Save size={14} />
            <span>{saving ? 'Saving...' : 'Save Local Settings'}</span>
          </button>
        </div>
      </form>
    </div>
  );
};
