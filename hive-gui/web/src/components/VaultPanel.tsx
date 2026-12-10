import React, { useCallback, useEffect, useState } from 'react';
import {
  Check,
  Copy,
  Eye,
  EyeOff,
  KeyRound,
  Lock,
  Plus,
  ShieldCheck,
  Trash2,
  Unlock,
} from 'lucide-react';
import { isTauriRuntime, SecurityBridge } from '../services/tauri';
import type {
  SubscriptionKeyStatus,
  VaultEntrySummary,
  VaultStatus,
} from '../types/security';

interface Props {
  onStatusChange?: (status: VaultStatus) => void;
  onSubscriptionKeyChange?: (status: SubscriptionKeyStatus) => void;
}

export const VaultPanel: React.FC<Props> = ({ onStatusChange, onSubscriptionKeyChange }) => {
  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [subKeyStatus, setSubKeyStatus] = useState<SubscriptionKeyStatus | null>(null);
  const [entries, setEntries] = useState<VaultEntrySummary[]>([]);
  const [masterPassword, setMasterPassword] = useState('');
  const [productKeyInput, setProductKeyInput] = useState('');
  const [revealed, setRevealed] = useState<Record<string, string>>({});
  const [copiedId, setCopiedId] = useState<string | null>(null);

  // Add general credential form
  const [label, setLabel] = useState('');
  const [service, setService] = useState('');
  const [username, setUsername] = useState('');
  const [secret, setSecret] = useState('');
  const [notes, setNotes] = useState('');

  const [error, setError] = useState<string | null>(null);
  const [banner, setBanner] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    if (!isTauriRuntime()) return;
    const [st, subSt] = await Promise.all([
      SecurityBridge.vaultStatus(),
      SecurityBridge.vaultGetSubscriptionKeyStatus(),
    ]);
    setStatus(st);
    setSubKeyStatus(subSt);
    onStatusChange?.(st);
    onSubscriptionKeyChange?.(subSt);
    if (st.unlocked) {
      const list = await SecurityBridge.vaultList();
      setEntries(list);
    } else {
      setEntries([]);
      setRevealed({});
    }
  }, [onStatusChange, onSubscriptionKeyChange]);

  useEffect(() => {
    refresh().catch(() => {});
  }, [refresh]);

  const handleUnlock = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setBanner(null);
    try {
      await SecurityBridge.vaultUnlock(masterPassword);
      setMasterPassword('');
      await refresh();
      setBanner('Local encrypted vault unlocked in memory.');
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleLock = async () => {
    setError(null);
    await SecurityBridge.vaultLock();
    await refresh();
    setBanner('Local vault locked — all plaintext secrets wiped from RAM.');
  };

  const handleSaveSubscriptionKey = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setBanner(null);
    try {
      const updated = await SecurityBridge.vaultSetSubscriptionKey(productKeyInput);
      setProductKeyInput('');
      setSubKeyStatus(updated);
      onSubscriptionKeyChange?.(updated);
      await refresh();
      setBanner(
        `Saved ${updated.plan_tier || 'Subscription'} Product Key in pre-built Vault container. The Post-Quantum Bridge will authenticate with it automatically.`
      );
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleClearSubscriptionKey = async () => {
    setError(null);
    try {
      const updated = await SecurityBridge.vaultClearSubscriptionKey();
      setSubKeyStatus(updated);
      onSubscriptionKeyChange?.(updated);
      await refresh();
      setBanner('Cleared subscription product key from pre-built Vault container.');
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleUpsert = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setBanner(null);
    try {
      await SecurityBridge.vaultUpsert({ label, service, username, secret, notes });
      setLabel('');
      setService('');
      setUsername('');
      setSecret('');
      setNotes('');
      await refresh();
      setBanner('Credential encrypted (AES-256-GCM) and saved locally.');
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleToggleReveal = async (id: string) => {
    if (revealed[id] !== undefined) {
      setRevealed((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      return;
    }
    try {
      const val = await SecurityBridge.vaultReveal(id);
      setRevealed((prev) => ({ ...prev, [id]: val }));
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCopy = async (id: string) => {
    try {
      const val = revealed[id] ?? (await SecurityBridge.vaultReveal(id));
      navigator.clipboard?.writeText(val);
      setCopiedId(id);
      window.setTimeout(() => setCopiedId(null), 1800);
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDelete = async (id: string) => {
    setError(null);
    try {
      await SecurityBridge.vaultDelete(id);
      await refresh();
      setBanner('Credential updated/removed from local vault.');
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const regularEntries = entries.filter((e) => !e.is_reserved);

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.75rem' }}>
        <div>
          <h1 style={{ margin: 0, fontSize: '1.35rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <KeyRound size={21} color="#c0fd12" />
            <span>Local Encrypted Credential Vault</span>
            <span
              className="pill"
              style={{
                background: status?.unlocked ? 'rgba(52,211,153,0.16)' : 'rgba(251,191,36,0.16)',
                border: `1px solid ${status?.unlocked ? 'rgba(52,211,153,0.45)' : 'rgba(251,191,36,0.45)'}`,
                color: status?.unlocked ? '#6ee7b7' : '#fbbf24',
              }}
            >
              {status?.unlocked ? '● UNLOCKED (LOCAL RAM)' : '● LOCKED (AES-256-GCM)'}
            </span>
          </h1>
          <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.82rem' }}>
            Encrypted strictly on this PC (PBKDF2-HMAC-SHA256 + AES-256-GCM, 0600 permissions) · Includes pre-built Nefertiti Subscription Key container
          </p>
        </div>

        {status?.unlocked && (
          <button className="btn btn-danger" onClick={handleLock}>
            <Lock size={14} />
            <span>Lock Vault</span>
          </button>
        )}
      </div>

      {error && (
        <div style={{ padding: '0.65rem 0.9rem', borderRadius: '0.65rem', background: 'rgba(239,68,68,0.14)', border: '1px solid rgba(239,68,68,0.4)', color: '#fca5a5', fontSize: '0.82rem' }}>
          {error}
        </div>
      )}
      {banner && (
        <div style={{ padding: '0.65rem 0.9rem', borderRadius: '0.65rem', background: 'rgba(16,185,129,0.14)', border: '1px solid rgba(16,185,129,0.4)', color: '#6ee7b7', fontSize: '0.82rem' }}>
          {banner}
        </div>
      )}

      {!status?.unlocked ? (
        <form className="card" onSubmit={handleUnlock} style={{ maxWidth: '520px', display: 'flex', flexDirection: 'column', gap: '0.85rem' }}>
          <div style={{ fontWeight: 700, fontSize: '0.98rem' }}>
            {status?.initialized ? 'Unlock Local Vault' : 'Create Your Local Encrypted Vault'}
          </div>
          <div style={{ fontSize: '0.81rem', color: '#94a3b8', lineHeight: 1.5 }}>
            {status?.initialized
              ? 'Enter your master password to decrypt your locally stored credentials and Paid Subscription Product Key in memory.'
              : 'Choose a master password (min 6 characters). It creates an AES-256-GCM vault on this PC with a pre-built container for your Nefertiti Subscription Product Key.'}
          </div>
          <input
            type="password"
            value={masterPassword}
            onChange={(e) => setMasterPassword(e.target.value)}
            placeholder="Master password..."
            autoComplete="current-password"
          />
          <div style={{ fontSize: '0.73rem', color: '#64748b', fontFamily: 'ui-monospace, monospace' }}>
            Path: {status?.vault_path ?? '~/.local/share/nefertiti-hive-gui/vault.enc'}
          </div>
          <div>
            <button type="submit" className="btn btn-lime" disabled={masterPassword.length < 6}>
              <Unlock size={14} />
              <span>{status?.initialized ? 'Unlock Vault' : 'Initialize Local Vault'}</span>
            </button>
          </div>
        </form>
      ) : (
        <>
          {/* Pre-Built Reserved Container: Nefertiti Subscription Product Key */}
          <form
            className="card"
            onSubmit={handleSaveSubscriptionKey}
            style={{
              borderColor: subKeyStatus?.configured
                ? 'rgba(52,211,153,0.48)'
                : 'rgba(192,253,18,0.42)',
              background: 'linear-gradient(180deg, rgba(192,253,18,0.05), rgba(17,21,33,0.95))',
              display: 'flex',
              flexDirection: 'column',
              gap: '0.7rem',
            }}
          >
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.5rem' }}>
              <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', fontWeight: 800, fontSize: '0.94rem' }}>
                <ShieldCheck size={17} color="#c0fd12" />
                <span>Pre-Built Container: Nefertiti Paid Subscription Product Key</span>
              </div>
              <span
                className="pill"
                style={{
                  background: subKeyStatus?.configured ? 'rgba(52,211,153,0.16)' : 'rgba(148,163,184,0.16)',
                  border: `1px solid ${subKeyStatus?.configured ? 'rgba(52,211,153,0.45)' : 'rgba(148,163,184,0.35)'}`,
                  color: subKeyStatus?.configured ? '#6ee7b7' : '#cbd5e1',
                }}
              >
                {subKeyStatus?.configured
                  ? `● ${subKeyStatus.plan_tier || 'ACTIVE'} (${subKeyStatus.key_preview})`
                  : '● EMPTY — OFFLINE MODE'}
              </span>
            </div>

            <div style={{ fontSize: '0.8rem', color: '#94a3b8' }}>
              Store your purchased subscription or 14-day trial Product Key (e.g. <code>NFRT-PRO-XXXX-XXXX</code>) here.
              The Post-Quantum ML-KEM-768 Bridge automatically authenticates with this key — zero email or personal account needed.
            </div>

            <div style={{ display: 'flex', gap: '0.55rem', flexWrap: 'wrap', alignItems: 'center' }}>
              <input
                type="password"
                value={productKeyInput}
                onChange={(e) => setProductKeyInput(e.target.value)}
                placeholder={
                  subKeyStatus?.configured
                    ? 'Enter a new Product Key to replace stored key...'
                    : 'Paste your Nefertiti Product Key (NFRT-...)...'
                }
                style={{ flex: '1 1 280px' }}
              />
              <button type="submit" className="btn btn-lime" disabled={productKeyInput.trim().length < 8}>
                <KeyRound size={14} />
                <span>{subKeyStatus?.configured ? 'Update Product Key' : 'Save Product Key'}</span>
              </button>
              {subKeyStatus?.configured && (
                <button type="button" className="btn btn-danger" onClick={handleClearSubscriptionKey}>
                  <Trash2 size={14} />
                  <span>Clear Key</span>
                </button>
              )}
            </div>
          </form>

          {/* Add General Local Credential Form */}
          <form className="card" onSubmit={handleUpsert} style={{ display: 'flex', flexDirection: 'column', gap: '0.7rem' }}>
            <div style={{ fontWeight: 700, fontSize: '0.9rem' }}>Store Additional Local Credentials (Used by Queen Goal Confirmation)</div>
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: '0.55rem' }}>
              <input type="text" value={label} onChange={(e) => setLabel(e.target.value)} placeholder="Label (e.g. GitHub Token) *" required />
              <input type="text" value={service} onChange={(e) => setService(e.target.value)} placeholder="Service / Host (e.g. github.com)" />
              <input type="text" value={username} onChange={(e) => setUsername(e.target.value)} placeholder="Username / Account" />
              <input type="password" value={secret} onChange={(e) => setSecret(e.target.value)} placeholder="Password / API Key / Token *" required />
            </div>
            <div style={{ display: 'flex', gap: '0.55rem', flexWrap: 'wrap' }}>
              <input type="text" value={notes} onChange={(e) => setNotes(e.target.value)} placeholder="Notes (optional)..." style={{ flex: '1 1 280px' }} />
              <button type="submit" className="btn btn-lime" disabled={!label.trim() || !secret}>
                <Plus size={14} />
                <span>Encrypt &amp; Save Locally</span>
              </button>
            </div>
          </form>

          {/* Stored User Entries */}
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Label</th>
                  <th>Service</th>
                  <th>Username</th>
                  <th>Secret</th>
                  <th>Actions</th>
                </tr>
              </thead>
              <tbody>
                {regularEntries.length === 0 ? (
                  <tr>
                    <td colSpan={5} style={{ textAlign: 'center', color: '#94a3b8', padding: '1.5rem' }}>
                      No additional user credentials stored yet.
                    </td>
                  </tr>
                ) : (
                  regularEntries.map((entry) => (
                    <tr key={entry.id}>
                      <td style={{ fontWeight: 700 }}>{entry.label}</td>
                      <td style={{ color: '#94a3b8' }}>{entry.service || '—'}</td>
                      <td style={{ fontFamily: 'ui-monospace, monospace' }}>{entry.username || '—'}</td>
                      <td style={{ fontFamily: 'ui-monospace, monospace', color: revealed[entry.id] ? '#c0fd12' : '#64748b' }}>
                        {revealed[entry.id] ?? '••••••••••••'}
                      </td>
                      <td>
                        <div style={{ display: 'flex', gap: '0.35rem' }}>
                          <button className="btn" style={{ padding: '0.28rem 0.5rem' }} onClick={() => handleToggleReveal(entry.id)}>
                            {revealed[entry.id] ? <EyeOff size={13} /> : <Eye size={13} />}
                          </button>
                          <button className="btn" style={{ padding: '0.28rem 0.5rem' }} onClick={() => handleCopy(entry.id)}>
                            {copiedId === entry.id ? <Check size={13} color="#6ee7b7" /> : <Copy size={13} />}
                          </button>
                          <button className="btn btn-danger" style={{ padding: '0.28rem 0.5rem' }} onClick={() => handleDelete(entry.id)}>
                            <Trash2 size={13} />
                          </button>
                        </div>
                      </td>
                    </tr>
                  ))
                )}
              </tbody>
            </table>
          </div>
        </>
      )}
    </div>
  );
};
