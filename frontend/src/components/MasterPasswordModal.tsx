import React, { useState } from 'react';
import { createPortal } from 'react-dom';
import { motion } from 'framer-motion';
import { Shield, Eye, EyeOff, Lock, KeyRound, Loader2, AlertCircle } from 'lucide-react';

interface MasterPasswordModalProps {
  mode: 'setup' | 'unlock' | 'change';
  isOpen: boolean;
  onClose?: () => void;
  onSubmit: (password: string, newPassword?: string) => Promise<void>;
}

export const MasterPasswordModal: React.FC<MasterPasswordModalProps> = ({
  mode,
  isOpen,
  onClose,
  onSubmit,
}) => {
  const [password, setPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [showConfirmPassword, setShowConfirmPassword] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');

  if (!isOpen) return null;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');

    if (mode === 'setup' || mode === 'change') {
      if (password.length < 8) {
        setError('Master password must be at least 8 characters long.');
        return;
      }
      if (password !== confirmPassword) {
        setError('Passwords do not match.');
        return;
      }
    } else {
      if (!password) {
        setError('Please enter your master password.');
        return;
      }
    }

    setLoading(true);
    try {
      await onSubmit(password, confirmPassword);
      setPassword('');
      setConfirmPassword('');
    } catch (err: any) {
      setError(err.message || 'Failed to authenticate master password.');
    } finally {
      setLoading(false);
    }
  };

  return createPortal(
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/60 backdrop-blur-md" style={{ position: 'fixed', top: 0, left: 0, right: 0, bottom: 0, zIndex: 9999, display: 'flex', alignItems: 'center', justifyContent: 'center', backgroundColor: 'rgba(0, 0, 0, 0.6)', backdropFilter: 'blur(8px)' }}>
      <motion.div
        initial={{ opacity: 0, scale: 0.95, y: 15 }}
        animate={{ opacity: 1, scale: 1, y: 0 }}
        exit={{ opacity: 0, scale: 0.95, y: 15 }}
        className="w-full max-w-md rounded-3xl p-6 shadow-2xl relative overflow-hidden"
        style={{
          width: '100%',
          maxWidth: '28rem',
          backgroundColor: '#12141d',
          border: '1px solid rgba(192, 253, 18, 0.3)',
          borderRadius: '1.5rem',
          padding: '1.75rem',
          boxShadow: '0 25px 50px -12px rgba(0, 0, 0, 0.75)',
        }}
      >
        <div className="flex items-center gap-3 mb-5">
          <div className="w-12 h-12 rounded-2xl flex items-center justify-center" style={{ width: '3rem', height: '3rem', borderRadius: '1rem', backgroundColor: 'var(--neon-muted)', border: '1px solid rgba(192, 253, 18, 0.35)', display: 'flex', alignItems: 'center', justifyContent: 'center', color: 'var(--neon)' }}>
            {mode === 'setup' ? <Shield size={24} /> : mode === 'change' ? <KeyRound size={24} /> : <Lock size={24} />}
          </div>
          <div>
            <h3 className="text-xl font-bold m-0" style={{ margin: 0, fontSize: '1.25rem', fontFamily: 'var(--serif)', color: 'var(--neon)' }}>
              {mode === 'setup' ? 'Set Up Master Password' : mode === 'change' ? 'Change Master Password' : 'Unlock Credential Vault'}
            </h3>
            <p className="text-xs m-0" style={{ margin: 0, fontSize: '0.85rem', color: '#94a3b8' }}>
              {mode === 'setup'
                ? 'Create a strong master password to encrypt your credentials with AES-256 and Argon2id.'
                : mode === 'change'
                ? 'Enter a new master password for your vault.'
                : 'Enter your master password to decrypt your credentials.'}
            </p>
          </div>
        </div>

        {error && (
          <div className="mb-4 p-3 rounded-xl text-xs flex items-center gap-2" style={{ marginBottom: '1rem', padding: '0.75rem', borderRadius: '0.75rem', backgroundColor: 'rgba(239, 68, 68, 0.15)', border: '1px solid rgba(239, 68, 68, 0.35)', color: '#fca5a5', fontSize: '0.85rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <AlertCircle size={16} className="shrink-0" />
            <span>{error}</span>
          </div>
        )}

        <form onSubmit={handleSubmit} className="space-y-4">
          <div>
            <label className="block text-xs font-semibold mb-1" style={{ display: 'block', fontSize: '0.8rem', fontWeight: 600, color: '#cbd5e1', marginBottom: '0.25rem' }}>
              {mode === 'change' ? 'New Master Password' : 'Master Password'}
            </label>
            <div className="relative flex items-center" style={{ position: 'relative' }}>
              <input
                type={showPassword ? 'text' : 'password'}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder="••••••••••••"
                className="w-full px-3 py-2.5 rounded-xl focus:outline-none text-sm pr-10"
                style={{
                  width: '100%',
                  padding: '0.65rem 2.5rem 0.65rem 0.85rem',
                  borderRadius: '0.75rem',
                  backgroundColor: 'rgba(255, 255, 255, 0.05)',
                  border: '1px solid rgba(192, 253, 18, 0.25)',
                  color: '#ffffff',
                  fontSize: '0.9rem',
                  outline: 'none',
                  boxSizing: 'border-box',
                }}
                disabled={loading}
                autoFocus
              />
              <button
                type="button"
                onClick={() => setShowPassword(!showPassword)}
                className="absolute right-3 border-none bg-transparent cursor-pointer"
                style={{ position: 'absolute', right: '0.75rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
              >
                {showPassword ? <EyeOff size={18} /> : <Eye size={18} />}
              </button>
            </div>
          </div>

          {(mode === 'setup' || mode === 'change') && (
            <div>
              <label className="block text-xs font-semibold mb-1" style={{ display: 'block', fontSize: '0.8rem', fontWeight: 600, color: '#cbd5e1', marginBottom: '0.25rem' }}>
                Confirm Master Password
              </label>
              <div className="relative flex items-center" style={{ position: 'relative' }}>
                <input
                  type={showConfirmPassword ? 'text' : 'password'}
                  value={confirmPassword}
                  onChange={(e) => setConfirmPassword(e.target.value)}
                  placeholder="••••••••••••"
                  className="w-full px-3 py-2.5 rounded-xl focus:outline-none text-sm pr-10"
                  style={{
                    width: '100%',
                    padding: '0.65rem 2.5rem 0.65rem 0.85rem',
                    borderRadius: '0.75rem',
                    backgroundColor: 'rgba(255, 255, 255, 0.05)',
                    border: '1px solid rgba(192, 253, 18, 0.25)',
                    color: '#ffffff',
                    fontSize: '0.9rem',
                    outline: 'none',
                    boxSizing: 'border-box',
                  }}
                  disabled={loading}
                />
                <button
                  type="button"
                  onClick={() => setShowConfirmPassword(!showConfirmPassword)}
                  className="absolute right-3 border-none bg-transparent cursor-pointer"
                  style={{ position: 'absolute', right: '0.75rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                >
                  {showConfirmPassword ? <EyeOff size={18} /> : <Eye size={18} />}
                </button>
              </div>
            </div>
          )}

          <div className="pt-2 flex items-center justify-end gap-3" style={{ paddingTop: '0.5rem', display: 'flex', justifyContent: 'flex-end', gap: '0.75rem' }}>
            {onClose && (
              <button
                type="button"
                onClick={onClose}
                disabled={loading}
                className="px-4 py-2 rounded-xl text-sm font-medium border-none bg-transparent cursor-pointer"
                style={{ padding: '0.5rem 1rem', borderRadius: '0.75rem', fontSize: '0.875rem', fontWeight: 500, color: '#94a3b8', border: '1px solid rgba(255, 255, 255, 0.12)', backgroundColor: 'rgba(255, 255, 255, 0.04)', cursor: 'pointer' }}
              >
                Cancel
              </button>
            )}
            <button
              type="submit"
              disabled={loading}
              className="px-5 py-2.5 rounded-xl text-sm font-semibold shadow-md transition-all border-none cursor-pointer flex items-center gap-2"
              style={{
                padding: '0.65rem 1.25rem',
                borderRadius: '0.75rem',
                fontSize: '0.875rem',
                fontWeight: 700,
                backgroundColor: '#c0fd12',
                color: '#08090d',
                border: 'none',
                cursor: loading ? 'not-allowed' : 'pointer',
                opacity: loading ? 0.8 : 1,
                display: 'flex',
                alignItems: 'center',
                gap: '0.5rem',
                boxShadow: '0 0 18px rgba(192, 253, 18, 0.25)',
              }}
            >
              {loading && <Loader2 size={16} className="animate-spin" />}
              {mode === 'setup' ? 'Create Vault' : mode === 'change' ? 'Update Master Password' : 'Unlock Vault'}
            </button>
          </div>
        </form>
      </motion.div>
    </div>,
    document.body
  );
};
