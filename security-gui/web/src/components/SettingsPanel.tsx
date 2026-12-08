import React, { useEffect, useState } from 'react';
import { Save, Settings } from 'lucide-react';
import type { AppSettings } from '../types/security';

interface Props {
  settings: AppSettings;
  onSave: (next: AppSettings) => Promise<void>;
}

export const SettingsPanel: React.FC<Props> = ({ settings, onSave }) => {
  const [scanInterval, setScanInterval] = useState(settings.scan_interval_sec);
  const [trustedText, setTrustedText] = useState(settings.trusted_hosts.join(', '));
  const [extraPathsText, setExtraPathsText] = useState(settings.extra_scan_paths.join(', '));
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setScanInterval(settings.scan_interval_sec);
    setTrustedText(settings.trusted_hosts.join(', '));
    setExtraPathsText(settings.extra_scan_paths.join(', '));
  }, [settings]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    try {
      await onSave({
        ...settings,
        scan_interval_sec: Math.max(15, Number(scanInterval) || 60),
        trusted_hosts: trustedText
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
        extra_scan_paths: extraPathsText
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
      });
    } finally {
      setSaving(false);
    }
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem' }}>
      <div>
        <h1 style={{ margin: 0, fontSize: '1.4rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
          <Settings size={20} color="#c0fd12" />
          <span>Local Scanner &amp; Privacy Settings</span>
        </h1>
        <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.84rem' }}>
          All configuration and scan state stay in volatile local memory — zero telemetry leaves your device in Local-Only mode.
        </p>
      </div>

      <form className="card" onSubmit={handleSubmit} style={{ display: 'flex', flexDirection: 'column', gap: '0.9rem', maxWidth: '720px' }}>
        <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.82rem', color: '#94a3b8' }}>
          <span>Background Local Posture Scan Interval (seconds, min 15s)</span>
          <input
            type="number"
            min={15}
            max={3600}
            value={scanInterval}
            onChange={(e) => setScanInterval(Number(e.target.value))}
          />
        </label>

        <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.82rem', color: '#94a3b8' }}>
          <span>Trusted Hive / Allowlisted Remote IPs or Prefixes (comma-separated)</span>
          <input
            type="text"
            value={trustedText}
            onChange={(e) => setTrustedText(e.target.value)}
            placeholder="127.0.0.1, ::1, 100.117.87.65"
          />
        </label>

        <label style={{ display: 'flex', flexDirection: 'column', gap: '0.3rem', fontSize: '0.82rem', color: '#94a3b8' }}>
          <span>Extra Local Directories to Scan for Key / Cert / .env Permissions (comma-separated)</span>
          <input
            type="text"
            value={extraPathsText}
            onChange={(e) => setExtraPathsText(e.target.value)}
            placeholder="/opt/nefertiti/certs, ~/.ssh"
          />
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
