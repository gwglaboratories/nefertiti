import React, { useEffect, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { motion } from 'framer-motion';
import { User, Mail, Shield, Camera, Save, ArrowLeft, Loader2, AlertCircle, Key, Copy, Check, Trash2, X } from 'lucide-react';
import { AuthService } from '../services/auth.service';
import { sanitizeImageUrl } from '../utils/security';
import type { User as UserType } from '../types/auth.types';

export const Profile: React.FC = () => {
  const navigate = useNavigate();
  const [user, setUser] = useState<UserType | null>(null);
  const [invitationInfo, setInvitationInfo] = useState<{ code: string | null; is_used: boolean; beta_active: boolean } | null>(null);
  const [copied, setCopied] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);

  // Form states
  const [fullName, setFullName] = useState('');
  const [bio, setBio] = useState('');

  // Delete account states
  const [showDeleteModal, setShowDeleteModal] = useState(false);
  const [confirmInput, setConfirmInput] = useState('');
  const [isDeleting, setIsDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState('');

  const handleDeleteAccount = async () => {
    const trimmed = confirmInput.trim();
    if (trimmed.toUpperCase() !== 'DELETE' && trimmed !== user?.username) {
      setDeleteError('Please type DELETE or your username to confirm.');
      return;
    }

    setIsDeleting(true);
    setDeleteError('');

    try {
      await AuthService.deleteAccount();
      navigate('/login?deleted=true');
    } catch (err: any) {
      console.error('Account deletion error:', err);
      const msg = err?.message ? err.message.replace(/\s*over ML-KEM encrypted channel/i, '') : 'Failed to delete account';
      setDeleteError(msg || 'Failed to delete account');
      setIsDeleting(false);
    }
  };

  useEffect(() => {
    const fetchData = async () => {
      try {
        const profile = await AuthService.getProfile();
        setUser(profile);
        setFullName(profile.full_name || '');
        setBio(profile.bio || '');

        const invite = await AuthService.getInvitationCode();
        setInvitationInfo(invite);
      } catch (err: any) {
        console.error('Failed to load profile:', err);
        // If unauthorized or not found, it's a session issue - go back to login
        if (err.message.includes('Unauthorized') || err.message.includes('Not found')) {
          AuthService.logout();
          navigate('/login');
        } else {
          setError('Failed to load profile from the Hive. Please try reconnecting.');
        }
      } finally {
        setLoading(false);
      }
    };
    fetchData();
  }, [navigate]);

  const handleSave = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const btn = e.currentTarget.querySelector('button[type="submit"]') as HTMLButtonElement | null;
    
    setSaving(true);
    setError('');
    
    try {
      await AuthService.updateProfile({
        full_name: fullName,
        bio: bio,
        avatar_url: user?.avatar_url // Preserve existing avatar
      });

      if (btn) {
        const originalText = btn.textContent;
        const span = btn.querySelector('span');
        if (span) span.textContent = '✓ Saved';
        else btn.textContent = '✓ Saved';
        
        setTimeout(() => { 
          if (btn) {
            if (span) span.textContent = 'Save Changes';
            else btn.textContent = originalText;
          }
        }, 2000);
      }
    } catch (err) {
      console.error('Profile update error:', err);
      setError(err instanceof Error ? err.message : 'Failed to save profile changes');
    } finally {
      setSaving(false);
    }
  };

  if (loading) {
    return (
      <div style={{ minHeight: '100vh', display: 'flex', alignItems: 'center', justifyContent: 'center', backgroundColor: '#08090d' }}>
        <Loader2 className="w-12 h-12 animate-spin" style={{ width: '3rem', height: '3rem', color: '#c0fd12' }} />
      </div>
    );
  }

  return (
    <div style={{ minHeight: '100vh', backgroundColor: '#08090d', color: '#ffffff', padding: '3rem 1rem' }}>
      <div style={{ maxWidth: '44rem', margin: '0 auto', display: 'flex', flexDirection: 'column', gap: '2rem' }}>
        
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
          <button 
            onClick={() => navigate('/dashboard')}
            style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', background: 'none', border: 'none', cursor: 'pointer', color: '#94a3b8', transition: 'color 0.2s', fontSize: '0.9rem', fontWeight: 500 }}
            onMouseEnter={(e) => e.currentTarget.style.color = '#c0fd12'}
            onMouseLeave={(e) => e.currentTarget.style.color = '#94a3b8'}
          >
            <ArrowLeft size={18} />
            <span>Back to My Hive</span>
          </button>
        </div>

        <motion.div 
          initial={{ opacity: 0, y: 20 }}
          animate={{ opacity: 1, y: 0 }}
          style={{ 
            background: 'rgba(18, 20, 29, 0.85)', 
            border: '1px solid rgba(192, 253, 18, 0.25)', 
            borderRadius: '1.5rem', 
            padding: '2.5rem 2rem', 
            boxShadow: '0 20px 50px rgba(0, 0, 0, 0.6)',
            backdropFilter: 'blur(16px)'
          }}
        >
          <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', textAlign: 'center' }}>
            <div style={{ position: 'relative' }}>
              <div 
                style={{ 
                  width: '7.5rem', 
                  height: '7.5rem', 
                  borderRadius: '1.5rem', 
                  backgroundColor: 'rgba(192, 253, 18, 0.1)', 
                  border: '2px solid rgba(192, 253, 18, 0.35)', 
                  overflow: 'hidden', 
                  display: 'flex', 
                  alignItems: 'center', 
                  justifyContent: 'center',
                  boxShadow: '0 0 25px rgba(192, 253, 18, 0.15)'
                }}
              >
                {sanitizeImageUrl(user?.avatar_url) ? (
                  <img src={sanitizeImageUrl(user?.avatar_url)!} alt="Avatar" style={{ width: '100%', height: '100%', objectFit: 'cover' }} />
                ) : (
                  <User size={56} style={{ color: '#c0fd12' }} />
                )}
              </div>
              <button 
                type="button"
                style={{ 
                  position: 'absolute', 
                  bottom: '-0.4rem', 
                  right: '-0.4rem', 
                  padding: '0.5rem', 
                  backgroundColor: '#12141d', 
                  borderRadius: '0.75rem', 
                  border: '1px solid rgba(192, 253, 18, 0.35)', 
                  color: '#c0fd12', 
                  cursor: 'pointer',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  transition: 'transform 0.2s'
                }}
                title="Change Avatar"
              >
                <Camera size={16} />
              </button>
            </div>
            <div style={{ marginTop: '1rem' }}>
              <h1 style={{ fontSize: '1.6rem', fontWeight: 800, color: '#ffffff', margin: 0, letterSpacing: '-0.02em' }}>{user?.username}</h1>
              <p style={{ fontSize: '0.875rem', color: '#c0fd12', margin: '0.25rem 0 0 0', fontWeight: 500, letterSpacing: '0.05em', textTransform: 'uppercase' }}>Nefertiti Identity Layer</p>
            </div>
          </div>

          {error && (
            <motion.div 
              initial={{ opacity: 0, scale: 0.95 }}
              animate={{ opacity: 1, scale: 1 }}
              style={{ 
                marginTop: '1.5rem', 
                padding: '1rem', 
                backgroundColor: 'rgba(239, 68, 68, 0.15)', 
                border: '1px solid rgba(239, 68, 68, 0.3)', 
                borderRadius: '0.75rem', 
                display: 'flex', 
                alignItems: 'center', 
                gap: '0.75rem', 
                color: '#fca5a5', 
                fontSize: '0.875rem' 
              }}
            >
              <AlertCircle size={18} />
              <p style={{ margin: 0 }}>{error}</p>
            </motion.div>
          )}

          <form onSubmit={handleSave} style={{ marginTop: '2rem', display: 'flex', flexDirection: 'column', gap: '1.5rem' }}>
            <div style={{ display: 'flex', flexDirection: 'column', gap: '1.25rem' }}>
              <div style={{ display: 'flex', flexDirection: 'column', gap: '0.5rem' }}>
                <label style={{ fontSize: '0.75rem', fontWeight: 700, color: '#94a3b8', textTransform: 'uppercase', letterSpacing: '0.05em' }}>Full Name</label>
                <div style={{ position: 'relative' }}>
                  <User size={18} style={{ position: 'absolute', left: '0.85rem', top: '50%', transform: 'translateY(-50%)', color: '#64748b' }} />
                  <input 
                    type="text" 
                    value={fullName}
                    onChange={(e) => setFullName(e.target.value)}
                    placeholder="Enter your full name"
                    style={{ 
                      width: '100%', 
                      paddingLeft: '2.75rem', 
                      paddingRight: '1rem', 
                      paddingTop: '0.75rem', 
                      paddingBottom: '0.75rem', 
                      backgroundColor: 'rgba(255, 255, 255, 0.04)', 
                      border: '1px solid rgba(192, 253, 18, 0.2)', 
                      borderRadius: '0.75rem', 
                      outline: 'none',
                      color: '#ffffff',
                      fontSize: '0.95rem',
                      boxSizing: 'border-box'
                    }}
                  />
                </div>
              </div>

              <div style={{ display: 'flex', flexDirection: 'column', gap: '0.5rem' }}>
                <label style={{ fontSize: '0.75rem', fontWeight: 700, color: '#94a3b8', textTransform: 'uppercase', letterSpacing: '0.05em' }}>Email Address</label>
                <div style={{ position: 'relative' }}>
                  <Mail size={18} style={{ position: 'absolute', left: '0.85rem', top: '50%', transform: 'translateY(-50%)', color: '#64748b' }} />
                  <input 
                    type="email" 
                    disabled
                    value={user?.email || ''}
                    placeholder="Email cannot be changed"
                    style={{ 
                      width: '100%', 
                      paddingLeft: '2.75rem', 
                      paddingRight: '1rem', 
                      paddingTop: '0.75rem', 
                      paddingBottom: '0.75rem', 
                      backgroundColor: 'rgba(255, 255, 255, 0.02)', 
                      border: '1px solid rgba(255, 255, 255, 0.08)', 
                      borderRadius: '0.75rem', 
                      color: '#64748b', 
                      cursor: 'not-allowed',
                      fontSize: '0.95rem',
                      boxSizing: 'border-box'
                    }}
                  />
                </div>
              </div>

              <div style={{ display: 'flex', flexDirection: 'column', gap: '0.5rem' }}>
                <label style={{ fontSize: '0.75rem', fontWeight: 700, color: '#94a3b8', textTransform: 'uppercase', letterSpacing: '0.05em' }}>Bio</label>
                <textarea 
                  rows={4}
                  value={bio}
                  onChange={(e) => setBio(e.target.value)}
                  placeholder="Tell the Hive about yourself..."
                  style={{ 
                    width: '100%', 
                    padding: '1rem', 
                    backgroundColor: 'rgba(255, 255, 255, 0.04)', 
                    border: '1px solid rgba(192, 253, 18, 0.2)', 
                    borderRadius: '0.75rem', 
                    outline: 'none', 
                    resize: 'none', 
                    minHeight: '100px',
                    color: '#ffffff',
                    fontSize: '0.95rem',
                    boxSizing: 'border-box'
                  }}
                />
              </div>
            </div>

            {/* Beta Invitation Code Section */}
            {invitationInfo?.code && (
              <div style={{ padding: '1.25rem', backgroundColor: 'rgba(192, 253, 18, 0.06)', border: '1px solid rgba(192, 253, 18, 0.25)', borderRadius: '1rem' }}>
                <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: '0.5rem' }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
                    <Key size={18} style={{ color: '#c0fd12' }} />
                    <span style={{ fontSize: '0.875rem', fontWeight: 700, color: '#c0fd12' }}>Your Beta Invitation Code</span>
                  </div>
                  <span style={{ fontSize: '0.75rem', padding: '0.2rem 0.6rem', borderRadius: '1rem', backgroundColor: invitationInfo.is_used ? 'rgba(239, 68, 68, 0.2)' : 'rgba(16, 185, 129, 0.2)', color: invitationInfo.is_used ? '#f87171' : '#34d399', fontWeight: 600 }}>
                    {invitationInfo.is_used ? 'Used' : 'Available'}
                  </span>
                </div>
                <p style={{ fontSize: '0.75rem', color: '#94a3b8', margin: '0 0 0.75rem 0' }}>
                  Share this unique code to invite a colleague or friend to join the Nefertiti Beta.
                </p>
                <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
                  <input
                    type="text"
                    readOnly
                    value={invitationInfo.code}
                    style={{ flex: 1, padding: '0.6rem 0.8rem', backgroundColor: 'rgba(0, 0, 0, 0.4)', border: '1px solid rgba(192, 253, 18, 0.3)', borderRadius: '0.5rem', fontWeight: 700, fontFamily: 'monospace', letterSpacing: '0.05em', color: '#c0fd12', fontSize: '0.95rem' }}
                  />
                  <button
                    type="button"
                    onClick={() => {
                      if (invitationInfo.code) {
                        navigator.clipboard.writeText(invitationInfo.code);
                        setCopied(true);
                        setTimeout(() => setCopied(false), 2000);
                      }
                    }}
                    style={{ padding: '0.6rem 1rem', border: 'none', backgroundColor: '#c0fd12', borderRadius: '0.5rem', color: '#08090d', fontWeight: 700, fontSize: '0.875rem', cursor: 'pointer', display: 'flex', alignItems: 'center', gap: '0.4rem', transition: 'all 0.2s' }}
                  >
                    {copied ? <Check size={16} /> : <Copy size={16} />}
                    <span>{copied ? 'Copied!' : 'Copy'}</span>
                  </button>
                </div>
              </div>
            )}

            <div style={{ padding: '1rem', backgroundColor: 'rgba(192, 253, 18, 0.05)', border: '1px solid rgba(192, 253, 18, 0.15)', borderRadius: '1rem', display: 'flex', alignItems: 'flex-start', gap: '1rem' }}>
              <Shield size={20} style={{ color: '#c0fd12', marginTop: '0.2rem', flexShrink: 0 }} />
              <div>
                <p style={{ fontSize: '0.875rem', fontWeight: 700, color: '#c0fd12', margin: 0 }}>Advanced Security Enabled</p>
                <p style={{ fontSize: '0.75rem', color: '#94a3b8', margin: '0.25rem 0 0 0', lineHeight: 1.5 }}>
                  Your identity is protected by the Nefertiti sovereignty layer with post-quantum ML-KEM encryption. Changes propagate directly to your authorized agent hive.
                </p>
              </div>
            </div>

            <div style={{ display: 'flex', alignItems: 'center', gap: '0.75rem', width: '100%', marginTop: '1.5rem' }}>
              <button
                type="button"
                onClick={() => {
                  setConfirmInput('');
                  setDeleteError('');
                  setShowDeleteModal(true);
                }}
                title="Delete Account"
                style={{
                  padding: '0.875rem',
                  backgroundColor: 'rgba(239, 68, 68, 0.12)',
                  color: '#ef4444',
                  border: '1px solid rgba(239, 68, 68, 0.3)',
                  borderRadius: '0.75rem',
                  cursor: 'pointer',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  transition: 'all 0.2s',
                  flexShrink: 0
                }}
                onMouseEnter={(e) => {
                  e.currentTarget.style.backgroundColor = '#dc2626';
                  e.currentTarget.style.color = '#ffffff';
                  e.currentTarget.style.borderColor = '#dc2626';
                }}
                onMouseLeave={(e) => {
                  e.currentTarget.style.backgroundColor = 'rgba(239, 68, 68, 0.12)';
                  e.currentTarget.style.color = '#ef4444';
                  e.currentTarget.style.borderColor = 'rgba(239, 68, 68, 0.3)';
                }}
              >
                <Trash2 size={18} />
              </button>

              <button
                type="submit"
                disabled={saving}
                style={{ 
                  flex: 1, 
                  padding: '0.875rem 0', 
                  backgroundColor: '#c0fd12', 
                  color: '#08090d', 
                  border: 'none', 
                  borderRadius: '0.75rem', 
                  fontWeight: 700, 
                  fontSize: '0.95rem',
                  cursor: saving ? 'not-allowed' : 'pointer', 
                  display: 'flex', 
                  alignItems: 'center', 
                  justifyContent: 'center', 
                  gap: '0.5rem', 
                  boxShadow: '0 0 20px rgba(192, 253, 18, 0.25)', 
                  opacity: saving ? 0.5 : 1,
                  transition: 'all 0.2s'
                }}
              >
                {saving ? <Loader2 className="animate-spin" size={18} /> : <Save size={18} />}
                <span>{saving ? 'Synchronizing...' : 'Save Changes'}</span>
              </button>
            </div>
          </form>
        </motion.div>

        {/* Delete Confirmation Modal */}
        {showDeleteModal && (
          <div
            style={{
              position: 'fixed',
              inset: 0,
              backgroundColor: 'rgba(0, 0, 0, 0.8)',
              backdropFilter: 'blur(8px)',
              zIndex: 100,
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              padding: '1rem'
            }}
          >
            <motion.div
              initial={{ opacity: 0, scale: 0.95 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0, scale: 0.95 }}
              style={{
                backgroundColor: '#12141d',
                borderRadius: '1.5rem',
                maxWidth: '28rem',
                width: '100%',
                padding: '2rem',
                boxShadow: '0 25px 50px -12px rgba(0, 0, 0, 0.8)',
                border: '1px solid rgba(239, 68, 68, 0.4)'
              }}
            >
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: '1.25rem' }}>
                <div style={{ display: 'flex', alignItems: 'center', gap: '0.75rem' }}>
                  <div style={{ padding: '0.6rem', borderRadius: '0.75rem', backgroundColor: 'rgba(239, 68, 68, 0.2)', color: '#ef4444' }}>
                    <Trash2 size={20} />
                  </div>
                  <h3 style={{ margin: 0, fontSize: '1.25rem', fontWeight: 700, color: '#ffffff' }}>
                    Delete Account
                  </h3>
                </div>
                <button
                  type="button"
                  onClick={() => !isDeleting && setShowDeleteModal(false)}
                  disabled={isDeleting}
                  style={{ background: 'none', border: 'none', color: '#64748b', cursor: isDeleting ? 'not-allowed' : 'pointer' }}
                >
                  <X size={20} />
                </button>
              </div>

              <p style={{ fontSize: '0.875rem', color: '#94a3b8', lineHeight: 1.6, marginBottom: '1.25rem' }}>
                Are you sure you want to delete your account? This action is permanent and cannot be undone.
              </p>

              <div style={{ marginBottom: '1.5rem' }}>
                <label style={{ display: 'block', fontSize: '0.75rem', fontWeight: 700, color: '#94a3b8', textTransform: 'uppercase', letterSpacing: '0.05em', marginBottom: '0.5rem' }}>
                  Type <span style={{ color: '#ef4444', fontWeight: 800 }}>DELETE</span> to confirm:
                </label>
                <input
                  type="text"
                  value={confirmInput}
                  onChange={(e) => setConfirmInput(e.target.value)}
                  placeholder="Type DELETE"
                  disabled={isDeleting}
                  style={{
                    width: '100%',
                    padding: '0.75rem 1rem',
                    backgroundColor: 'rgba(255, 255, 255, 0.05)',
                    border: '2px solid rgba(239, 68, 68, 0.4)',
                    borderRadius: '0.75rem',
                    fontSize: '0.95rem',
                    outline: 'none',
                    fontFamily: 'monospace',
                    boxSizing: 'border-box',
                    color: '#ffffff'
                  }}
                  autoFocus
                />
                {deleteError && (
                  <p style={{ fontSize: '0.75rem', color: '#ef4444', margin: '0.5rem 0 0 0', fontWeight: 600 }}>
                    {deleteError}
                  </p>
                )}
              </div>

              <div style={{ display: 'flex', gap: '0.75rem', justifyContent: 'flex-end' }}>
                <button
                  type="button"
                  onClick={() => setShowDeleteModal(false)}
                  disabled={isDeleting}
                  style={{
                    padding: '0.75rem 1.25rem',
                    borderRadius: '0.75rem',
                    border: '1px solid rgba(255, 255, 255, 0.1)',
                    backgroundColor: 'rgba(255, 255, 255, 0.05)',
                    color: '#94a3b8',
                    fontWeight: 600,
                    fontSize: '0.875rem',
                    cursor: isDeleting ? 'not-allowed' : 'pointer'
                  }}
                >
                  Cancel
                </button>
                <button
                  type="button"
                  onClick={handleDeleteAccount}
                  disabled={isDeleting || (confirmInput.trim().toUpperCase() !== 'DELETE' && confirmInput.trim() !== user?.username)}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: '0.5rem',
                    padding: '0.75rem 1.5rem',
                    borderRadius: '0.75rem',
                    border: 'none',
                    backgroundColor: '#dc2626',
                    color: '#ffffff',
                    fontWeight: 700,
                    fontSize: '0.875rem',
                    cursor: (isDeleting || (confirmInput.trim().toUpperCase() !== 'DELETE' && confirmInput.trim() !== user?.username)) ? 'not-allowed' : 'pointer',
                    opacity: (isDeleting || (confirmInput.trim().toUpperCase() !== 'DELETE' && confirmInput.trim() !== user?.username)) ? 0.5 : 1
                  }}
                >
                  {isDeleting ? <Loader2 size={16} className="animate-spin" /> : <Trash2 size={16} />}
                  <span>{isDeleting ? 'Deleting...' : 'Delete Account'}</span>
                </button>
              </div>
            </motion.div>
          </div>
        )}
      </div>
    </div>
  );
};
