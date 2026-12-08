import React, { useState, useEffect } from 'react';
import { createPortal } from 'react-dom';
import { motion } from 'framer-motion';
import { Key, Globe, Eye, EyeOff, RefreshCw, X, Save } from 'lucide-react';
import type { CredentialItem, CredentialType } from '../types/credential.types';

interface CredentialModalProps {
  isOpen: boolean;
  onClose: () => void;
  onSave: (item: Partial<CredentialItem>) => void;
  initialItem?: CredentialItem | null;
}

export const CredentialModal: React.FC<CredentialModalProps> = ({
  isOpen,
  onClose,
  onSave,
  initialItem,
}) => {
  const [type, setType] = useState<CredentialType>('site');
  const [title, setTitle] = useState('');
  const [category, setCategory] = useState('General');
  const [websiteUrl, setWebsiteUrl] = useState('');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [apiKey, setApiKey] = useState('');
  const [apiSecret, setApiSecret] = useState('');
  const [notes, setNotes] = useState('');

  const [showPassword, setShowPassword] = useState(false);
  const [showApiSecret, setShowApiSecret] = useState(false);

  useEffect(() => {
    if (initialItem) {
      setType(initialItem.type);
      setTitle(initialItem.title || '');
      setCategory(initialItem.category || 'General');
      setWebsiteUrl(initialItem.websiteUrl || '');
      setUsername(initialItem.username || '');
      setPassword(initialItem.password || '');
      setApiKey(initialItem.apiKey || '');
      setApiSecret(initialItem.apiSecret || '');
      setNotes(initialItem.notes || '');
    } else {
      setType('site');
      setTitle('');
      setCategory('General');
      setWebsiteUrl('');
      setUsername('');
      setPassword('');
      setApiKey('');
      setApiSecret('');
      setNotes('');
    }
  }, [initialItem, isOpen]);

  if (!isOpen) return null;

  // Password & API Key Generator Helper
  const generateRandomSecret = (length = 24) => {
    const charset = 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!@#$%^&*()_+-=[]{}|;:,.<>?';
    const randomValues = new Uint32Array(length);
    window.crypto.getRandomValues(randomValues);
    let result = '';
    for (let i = 0; i < length; i++) {
      result += charset[randomValues[i] % charset.length];
    }
    return result;
  };

  const handleGeneratePassword = () => {
    setPassword(generateRandomSecret(20));
  };

  const handleGenerateApiKey = () => {
    setApiKey(`nk_${generateRandomSecret(32).replace(/[^a-zA-Z0-9]/g, '')}`);
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!title.trim()) return;

    onSave({
      id: initialItem?.id,
      type,
      title: title.trim(),
      category: category.trim() || 'General',
      websiteUrl: websiteUrl.trim(),
      username: username.trim(),
      password,
      apiKey: apiKey.trim(),
      apiSecret,
      notes: notes.trim(),
    });

    onClose();
  };

  const categories = ['General', 'Work', 'Personal', 'AI Services', 'Cloud & DevOps', 'Finance', 'Social'];

  return createPortal(
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/60 backdrop-blur-md" style={{ position: 'fixed', top: 0, left: 0, right: 0, bottom: 0, zIndex: 9999, display: 'flex', alignItems: 'center', justifyContent: 'center', backgroundColor: 'rgba(0, 0, 0, 0.6)', backdropFilter: 'blur(8px)' }}>
      <motion.div
        initial={{ opacity: 0, scale: 0.95, y: 15 }}
        animate={{ opacity: 1, scale: 1, y: 0 }}
        exit={{ opacity: 0, scale: 0.95, y: 15 }}
        className="w-full max-w-xl bg-white border border-gold/30 rounded-3xl p-6 shadow-2xl relative overflow-hidden"
        style={{
          width: '100%',
          maxWidth: '36rem',
          maxHeight: '90vh',
          overflowY: 'auto',
          backgroundColor: '#ffffff',
          border: '1px solid rgba(212, 175, 55, 0.3)',
          borderRadius: '1.5rem',
          padding: '1.75rem',
          boxShadow: '0 25px 50px -12px rgba(0, 0, 0, 0.25)',
        }}
      >
        <div className="flex items-center justify-between mb-5 border-b border-gold/10 pb-3" style={{ borderBottom: '1px solid rgba(212,175,55,0.15)', paddingBottom: '0.75rem' }}>
          <div className="flex items-center gap-3">
            <div className="w-10 h-10 rounded-2xl bg-gold-muted text-gold-dark flex items-center justify-center" style={{ width: '2.5rem', height: '2.5rem', borderRadius: '0.75rem', backgroundColor: 'var(--gold-muted)', color: 'var(--gold-dark)', display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
              {type === 'site' ? <Globe size={20} /> : <Key size={20} />}
            </div>
            <h3 className="text-xl font-bold text-slate-800 m-0" style={{ margin: 0, fontSize: '1.25rem', fontFamily: 'var(--serif)', color: 'var(--gold-dark)' }}>
              {initialItem ? 'Edit Credential' : 'Add New Credential'}
            </h3>
          </div>
          <button
            onClick={onClose}
            className="p-2 rounded-xl text-slate-400 hover:text-slate-600 hover:bg-slate-100 border-none bg-transparent cursor-pointer"
            style={{ border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer', padding: '0.5rem', borderRadius: '0.5rem' }}
          >
            <X size={20} />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="space-y-4">
          {/* Credential Type Toggle */}
          <div>
            <label className="block text-xs font-semibold text-slate-600 mb-1" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.35rem', display: 'block' }}>
              Credential Type
            </label>
            <div className="grid grid-cols-2 gap-2 p-1 bg-slate-100 rounded-xl" style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: '0.5rem', padding: '0.25rem', backgroundColor: '#f1f5f9', borderRadius: '0.75rem' }}>
              <button
                type="button"
                onClick={() => setType('site')}
                className={`flex items-center justify-center gap-2 py-2 rounded-lg text-sm font-medium border-none cursor-pointer transition-all ${
                  type === 'site' ? 'bg-white text-gold-dark shadow-sm font-bold' : 'text-slate-500 bg-transparent'
                }`}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  gap: '0.5rem',
                  padding: '0.5rem',
                  borderRadius: '0.5rem',
                  fontSize: '0.875rem',
                  fontWeight: type === 'site' ? 700 : 500,
                  backgroundColor: type === 'site' ? '#ffffff' : 'transparent',
                  color: type === 'site' ? 'var(--gold-dark)' : '#64748b',
                  border: 'none',
                  cursor: 'pointer',
                  boxShadow: type === 'site' ? '0 1px 3px rgba(0,0,0,0.1)' : 'none',
                }}
              >
                <Globe size={16} /> Site Login
              </button>
              <button
                type="button"
                onClick={() => setType('api_key')}
                className={`flex items-center justify-center gap-2 py-2 rounded-lg text-sm font-medium border-none cursor-pointer transition-all ${
                  type === 'api_key' ? 'bg-white text-gold-dark shadow-sm font-bold' : 'text-slate-500 bg-transparent'
                }`}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  gap: '0.5rem',
                  padding: '0.5rem',
                  borderRadius: '0.5rem',
                  fontSize: '0.875rem',
                  fontWeight: type === 'api_key' ? 700 : 500,
                  backgroundColor: type === 'api_key' ? '#ffffff' : 'transparent',
                  color: type === 'api_key' ? 'var(--gold-dark)' : '#64748b',
                  border: 'none',
                  cursor: 'pointer',
                  boxShadow: type === 'api_key' ? '0 1px 3px rgba(0,0,0,0.1)' : 'none',
                }}
              >
                <Key size={16} /> API Key / Token
              </button>
            </div>
          </div>

          {/* Title & Category */}
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3" style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: '0.75rem' }}>
            <div>
              <label className="block text-xs font-semibold text-slate-600 mb-1" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.25rem', display: 'block' }}>
                Title / Service Name *
              </label>
              <input
                type="text"
                required
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                placeholder={type === 'site' ? 'e.g. GitHub, Google' : 'e.g. OpenAI API, AWS Key'}
                className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm"
                style={{ width: '100%', padding: '0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.875rem', outline: 'none', boxSizing: 'border-box' }}
              />
            </div>
            <div>
              <label className="block text-xs font-semibold text-slate-600 mb-1" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.25rem', display: 'block' }}>
                Category
              </label>
              <select
                value={category}
                onChange={(e) => setCategory(e.target.value)}
                className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm bg-white"
                style={{ width: '100%', padding: '0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.875rem', outline: 'none', backgroundColor: '#ffffff', boxSizing: 'border-box' }}
              >
                {categories.map((cat) => (
                  <option key={cat} value={cat}>
                    {cat}
                  </option>
                ))}
              </select>
            </div>
          </div>

          {/* Site Login Specific Fields */}
          {type === 'site' ? (
            <>
              <div>
                <label className="block text-xs font-semibold text-slate-600 mb-1" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.25rem', display: 'block' }}>
                  Website URL
                </label>
                <input
                  type="url"
                  value={websiteUrl}
                  onChange={(e) => setWebsiteUrl(e.target.value)}
                  placeholder="https://github.com"
                  className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm"
                  style={{ width: '100%', padding: '0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.875rem', outline: 'none', boxSizing: 'border-box' }}
                />
              </div>

              <div>
                <label className="block text-xs font-semibold text-slate-600 mb-1" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.25rem', display: 'block' }}>
                  Username / Email
                </label>
                <input
                  type="text"
                  value={username}
                  onChange={(e) => setUsername(e.target.value)}
                  placeholder="user@example.com"
                  className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm"
                  style={{ width: '100%', padding: '0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.875rem', outline: 'none', boxSizing: 'border-box' }}
                />
              </div>

              <div>
                <div className="flex items-center justify-between mb-1" style={{ display: 'flex', justifyContent: 'space-between', marginBottom: '0.25rem' }}>
                  <label className="text-xs font-semibold text-slate-600" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569' }}>
                    Password
                  </label>
                  <button
                    type="button"
                    onClick={handleGeneratePassword}
                    className="text-xs font-medium text-gold-dark hover:underline flex items-center gap-1 border-none bg-transparent cursor-pointer"
                    style={{ fontSize: '0.75rem', color: 'var(--gold-dark)', textDecoration: 'none', border: 'none', background: 'transparent', cursor: 'pointer', display: 'flex', alignItems: 'center', gap: '0.25rem' }}
                  >
                    <RefreshCw size={12} /> Generate Strong Password
                  </button>
                </div>
                <div className="relative flex items-center" style={{ position: 'relative' }}>
                  <input
                    type={showPassword ? 'text' : 'password'}
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    placeholder="Enter password"
                    className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm pr-10"
                    style={{ width: '100%', padding: '0.55rem 2.5rem 0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.875rem', outline: 'none', boxSizing: 'border-box' }}
                  />
                  <button
                    type="button"
                    onClick={() => setShowPassword(!showPassword)}
                    className="absolute right-3 border-none bg-transparent text-slate-400 hover:text-slate-600 cursor-pointer"
                    style={{ position: 'absolute', right: '0.75rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                  >
                    {showPassword ? <EyeOff size={16} /> : <Eye size={16} />}
                  </button>
                </div>
              </div>
            </>
          ) : (
            /* API Key Specific Fields */
            <>
              <div>
                <label className="block text-xs font-semibold text-slate-600 mb-1" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.25rem', display: 'block' }}>
                  API Endpoint / Service Domain (Optional)
                </label>
                <input
                  type="text"
                  value={websiteUrl}
                  onChange={(e) => setWebsiteUrl(e.target.value)}
                  placeholder="https://api.openai.com/v1"
                  className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm"
                  style={{ width: '100%', padding: '0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.875rem', outline: 'none', boxSizing: 'border-box' }}
                />
              </div>

              <div>
                <div className="flex items-center justify-between mb-1" style={{ display: 'flex', justifyContent: 'space-between', marginBottom: '0.25rem' }}>
                  <label className="text-xs font-semibold text-slate-600" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569' }}>
                    API Key / Token
                  </label>
                  <button
                    type="button"
                    onClick={handleGenerateApiKey}
                    className="text-xs font-medium text-gold-dark hover:underline flex items-center gap-1 border-none bg-transparent cursor-pointer"
                    style={{ fontSize: '0.75rem', color: 'var(--gold-dark)', textDecoration: 'none', border: 'none', background: 'transparent', cursor: 'pointer', display: 'flex', alignItems: 'center', gap: '0.25rem' }}
                  >
                    <RefreshCw size={12} /> Generate Key
                  </button>
                </div>
                <input
                  type="text"
                  value={apiKey}
                  onChange={(e) => setApiKey(e.target.value)}
                  placeholder="sk-proj-..."
                  className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm font-mono"
                  style={{ width: '100%', padding: '0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.85rem', fontFamily: 'var(--mono)', outline: 'none', boxSizing: 'border-box' }}
                />
              </div>

              <div>
                <label className="block text-xs font-semibold text-slate-600 mb-1" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.25rem', display: 'block' }}>
                  API Secret / Private Key (Optional)
                </label>
                <div className="relative flex items-center" style={{ position: 'relative' }}>
                  <input
                    type={showApiSecret ? 'text' : 'password'}
                    value={apiSecret}
                    onChange={(e) => setApiSecret(e.target.value)}
                    placeholder="Secret key or token secret"
                    className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm pr-10 font-mono"
                    style={{ width: '100%', padding: '0.55rem 2.5rem 0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.85rem', fontFamily: 'var(--mono)', outline: 'none', boxSizing: 'border-box' }}
                  />
                  <button
                    type="button"
                    onClick={() => setShowApiSecret(!showApiSecret)}
                    className="absolute right-3 border-none bg-transparent text-slate-400 hover:text-slate-600 cursor-pointer"
                    style={{ position: 'absolute', right: '0.75rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                  >
                    {showApiSecret ? <EyeOff size={16} /> : <Eye size={16} />}
                  </button>
                </div>
              </div>
            </>
          )}

          {/* Notes */}
          <div>
            <label className="block text-xs font-semibold text-slate-600 mb-1" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.25rem', display: 'block' }}>
              Notes (Encrypted)
            </label>
            <textarea
              rows={3}
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
              placeholder="Additional encrypted notes or usage context..."
              className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm"
              style={{ width: '100%', padding: '0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.875rem', outline: 'none', resize: 'vertical', boxSizing: 'border-box' }}
            />
          </div>

          <div className="pt-3 flex items-center justify-end gap-3" style={{ paddingTop: '0.75rem', display: 'flex', justifyContent: 'flex-end', gap: '0.75rem' }}>
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-2 rounded-xl text-sm font-medium text-slate-600 hover:bg-slate-100 border-none bg-transparent cursor-pointer"
              style={{ padding: '0.5rem 1rem', borderRadius: '0.75rem', fontSize: '0.875rem', color: '#475569', border: 'none', background: 'transparent', cursor: 'pointer' }}
            >
              Cancel
            </button>
            <button
              type="submit"
              className="px-5 py-2.5 rounded-xl text-sm font-semibold bg-gradient-to-r from-gold to-gold-dark text-white shadow-md hover:shadow-lg transition-all border-none cursor-pointer flex items-center gap-2"
              style={{
                padding: '0.65rem 1.25rem',
                borderRadius: '0.75rem',
                fontSize: '0.875rem',
                fontWeight: 600,
                background: 'linear-gradient(135deg, #d4af37 0%, #996515 100%)',
                color: '#ffffff',
                border: 'none',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                gap: '0.5rem',
              }}
            >
              <Save size={16} /> Save Credential
            </button>
          </div>
        </form>
      </motion.div>
    </div>,
    document.body
  );
};
