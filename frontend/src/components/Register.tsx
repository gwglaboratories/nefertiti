import React, { useState } from 'react';
import { useNavigate, Link, useSearchParams, Navigate } from 'react-router-dom';
import { motion } from 'framer-motion';
import { Mail, Lock, User, UserPlus, Cpu, ShieldCheck, AlertCircle, Loader2, Key } from 'lucide-react';
import { AuthService } from '../services/auth.service';
import { FEATURES } from '../config/features';
import { useSeo } from '../utils/seo';

export const Register: React.FC = () => {
  useSeo({
    title: 'Create Account',
    description: 'Create your Nefertiti AI account to manage your Cloud Plan and Product Key.',
    pathname: '/register',
    noIndex: true,
  });
  const [searchParams] = useSearchParams();
  const initialCode = searchParams.get('code') || '';
  const [username, setUsername] = useState('');
  const [fullName, setFullName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [invitationCode, setInvitationCode] = useState(initialCode);
  const [consentAccepted, setConsentAccepted] = useState(false);
  const [error, setError] = useState('');
  const [successMessage, setSuccessMessage] = useState('');
  const [loading, setLoading] = useState(false);
  const [showGoogleInviteModal, setShowGoogleInviteModal] = useState(false);
  const [googleNeedsInvite, setGoogleNeedsInvite] = useState(false);
  const [googleCredential, setGoogleCredential] = useState('');
  const consentAcceptedRef = React.useRef(false);
  const invitationCodeRef = React.useRef(initialCode);
  const navigate = useNavigate();
  if (!FEATURES.registration) return <Navigate to="/download" replace />;

  const updateConsentAccepted = (checked: boolean) => {
    consentAcceptedRef.current = checked;
    setConsentAccepted(checked);
  };

  const updateInvitationCode = (code: string) => {
    invitationCodeRef.current = code;
    setInvitationCode(code);
  };

  const handleGoogleLogin = async (res: any, codeOverride?: string, consentOverride?: boolean) => {
    const cred = res?.credential || googleCredential;
    const effectiveConsent = consentOverride !== undefined ? consentOverride : consentAcceptedRef.current;
    const effectiveCode = codeOverride !== undefined ? codeOverride : invitationCodeRef.current;
    if (cred) {
      setError('');
      setLoading(true);
      try {
        await AuthService.googleLogin(cred, effectiveCode, {
          age_confirmed: effectiveConsent,
          accepted_privacy_policy: effectiveConsent,
          accepted_terms: effectiveConsent,
        });
        setShowGoogleInviteModal(false);
        navigate('/dashboard');
      } catch (err: any) {
        if (err.invitationRequired || (err.message && err.message.toLowerCase().includes('invitation'))) {
          setGoogleCredential(cred);
          setGoogleNeedsInvite(true);
          setShowGoogleInviteModal(true);
          setError('Beta invitation code and 18+ / policy confirmation required to complete Google signup.');
        } else if (err.consentRequired) {
          setGoogleCredential(cred);
          setGoogleNeedsInvite(false);
          setShowGoogleInviteModal(true);
          setError((err as Error).message);
        } else {
          setError((err as Error).message);
        }
      } finally {
        setLoading(false);
      }
    }
  };

  React.useEffect(() => {
    AuthService.getGoogleConfig().then((cfg) => {
      const googleClientId = cfg.google_client_id;
      if (!googleClientId) return;
      const script = document.createElement('script');
      script.src = 'https://accounts.google.com/gsi/client';
      script.async = true;
      script.defer = true;
      script.onload = () => {
        if ((window as any).google?.accounts?.id) {
          (window as any).google.accounts.id.initialize({
            client_id: googleClientId,
            callback: handleGoogleLogin,
            use_fedcm_for_prompt: false,
            itp_support: true,
          });
          const container = document.getElementById('googleRegisterBtn');
          if (container) {
            (window as any).google.accounts.id.renderButton(container, {
              theme: 'outline',
              size: 'large',
              width: '320',
              text: 'signup_with',
              shape: 'pill'
            });
          }
        }
      };
      document.body.appendChild(script);
    });
  }, []);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    setSuccessMessage('');

    const passwordBytes = new TextEncoder().encode(password).length;
    if (password.length < 8) {
      setError('Password must be at least 8 characters long.');
      return;
    }
    if (passwordBytes > 72) {
      setError('Password must be 72 bytes or fewer.');
      return;
    }
    if (!/[A-Za-z]/.test(password) || !/[0-9]/.test(password)) {
      setError('Password must contain at least one letter and one number.');
      return;
    }

    if (!consentAccepted) {
      setError('You must confirm that you are at least 18 years old and accept the Privacy Policy and Terms of Service.');
      return;
    }

    setLoading(true);
    try {
      const res = await AuthService.register(username, email, password, fullName, invitationCode, {
        age_confirmed: true,
        accepted_privacy_policy: true,
        accepted_terms: true,
      });
      if (res.verification_required) {
        setSuccessMessage(res.message || 'Account created! Please check your email and click the verification link to complete registration.');
      } else {
        navigate('/login');
      }
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setLoading(false);
    }
  };

  return (
    <div style={{ minHeight: '100vh', display: 'flex', alignItems: 'center', justifyContent: 'center', padding: '1rem', backgroundColor: '#08090d', color: '#ffffff' }}>
      
      <motion.div 
        initial={{ opacity: 0, y: 20 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.5 }}
        className="w-full max-w-md p-8 rounded-3xl space-y-8"
        style={{ width: '100%', maxWidth: '28rem', padding: '2rem', borderRadius: '1.5rem', background: 'rgba(18, 20, 29, 0.85)', border: '1px solid rgba(192, 253, 18, 0.25)', backdropFilter: 'blur(16px)', boxShadow: '0 20px 50px rgba(0,0,0,0.6)' }}
      >
        <div className="text-center space-y-2">
          <div className="w-16 h-16 mx-auto rounded-2xl flex items-center justify-center border mb-4"
               style={{ width: '4rem', height: '4rem', margin: '0 auto 1rem', backgroundColor: 'rgba(192, 253, 18, 0.15)', borderRadius: '1rem', display: 'flex', alignItems: 'center', justifyContent: 'center', border: '1px solid rgba(192, 253, 18, 0.4)' }}>
            <Cpu size={32} style={{ color: '#c0fd12' }} />
          </div>
          <h1 className="text-3xl font-bold tracking-tight" style={{ fontSize: '1.875rem', fontWeight: 800, color: '#c0fd12', margin: 0, textAlign: 'center' }}>Join Nefertiti</h1>
          <p style={{ color: '#94a3b8', fontSize: '0.875rem', textAlign: 'center' }}>Create your sovereign AI identity</p>
        </div>

        {successMessage ? (
          <motion.div
            initial={{ opacity: 0, scale: 0.95 }}
            animate={{ opacity: 1, scale: 1 }}
            className="p-6 rounded-2xl space-y-4 text-center"
            style={{ padding: '1.5rem', backgroundColor: 'rgba(192, 253, 18, 0.1)', border: '1px solid rgba(192, 253, 18, 0.3)', borderRadius: '1rem', textAlign: 'center' }}
          >
            <Mail size={36} style={{ margin: '0 auto', color: '#c0fd12' }} />
            <h3 style={{ margin: '0.5rem 0 0.25rem', color: '#ffffff', fontWeight: 700, fontSize: '1.1rem' }}>Check Your Email</h3>
            <p style={{ color: '#cbd5e1', fontSize: '0.875rem', lineHeight: '1.5' }}>{successMessage}</p>
            <Link
              to="/login"
              style={{ display: 'inline-block', marginTop: '1rem', padding: '0.6rem 1.5rem', backgroundColor: '#c0fd12', color: '#000000', textDecoration: 'none', borderRadius: '0.75rem', fontSize: '0.875rem', fontWeight: 700 }}
            >
              Go to Sign In
            </Link>
          </motion.div>
        ) : (
          <>
            {error && (
              <motion.div 
                initial={{ opacity: 0, scale: 0.95 }}
                animate={{ opacity: 1, scale: 1 }}
                className="p-4 rounded-xl flex items-center gap-3 text-sm"
                style={{ padding: '1rem', backgroundColor: 'rgba(239, 68, 68, 0.15)', border: '1px solid rgba(239, 68, 68, 0.3)', borderRadius: '0.75rem', display: 'flex', alignItems: 'center', gap: '0.75rem', color: '#fca5a5', fontSize: '0.875rem' }}
              >
                <AlertCircle size={18} />
                <p className="m-0">{error}</p>
              </motion.div>
            )}

        <form onSubmit={handleSubmit} className="space-y-6">
          <div className="space-y-4">
            {FEATURES.invitationOnly && (
              <div className="relative">
                <div className="absolute inset-y-0 left-0 pl-3 flex items-center pointer-events-none" style={{ position: 'absolute', top: 0, bottom: 0, left: 0, paddingLeft: '0.75rem', display: 'flex', alignItems: 'center', pointerEvents: 'none' }}>
                  <Key size={18} style={{ color: '#64748b' }} />
                </div>
                <input
                  type="text"
                  value={invitationCode}
                  onChange={(e) => updateInvitationCode(e.target.value)}
                  className="w-full pl-10 pr-4 py-3 rounded-xl transition-all outline-none text-sm"
                  required
                  placeholder="Beta Invitation Code (e.g. NEF-BETA-2026)"
                  style={{ width: '100%', paddingLeft: '2.5rem', paddingRight: '1rem', paddingTop: '0.75rem', paddingBottom: '0.75rem', backgroundColor: 'rgba(255, 255, 255, 0.05)', border: '1px solid rgba(192, 253, 18, 0.2)', borderRadius: '0.75rem', fontSize: '0.875rem', color: '#ffffff', outline: 'none' }}
                />
              </div>
            )}

            <div className="relative">
              <div className="absolute inset-y-0 left-0 pl-3 flex items-center pointer-events-none" style={{ position: 'absolute', top: 0, bottom: 0, left: 0, paddingLeft: '0.75rem', display: 'flex', alignItems: 'center', pointerEvents: 'none' }}>
                <User size={18} style={{ color: '#64748b' }} />
              </div>
              <input
                type="text"
                required
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                className="w-full pl-10 pr-4 py-3 rounded-xl transition-all outline-none text-sm"
                placeholder="Username (e.g. nefertiti_user)"
                style={{ width: '100%', paddingLeft: '2.5rem', paddingRight: '1rem', paddingTop: '0.75rem', paddingBottom: '0.75rem', backgroundColor: 'rgba(255, 255, 255, 0.05)', border: '1px solid rgba(192, 253, 18, 0.2)', borderRadius: '0.75rem', fontSize: '0.875rem', color: '#ffffff', outline: 'none' }}
              />
            </div>

            <div className="relative">
              <div className="absolute inset-y-0 left-0 pl-3 flex items-center pointer-events-none" style={{ position: 'absolute', top: 0, bottom: 0, left: 0, paddingLeft: '0.75rem', display: 'flex', alignItems: 'center', pointerEvents: 'none' }}>
                <User size={18} style={{ color: '#64748b' }} />
              </div>
              <input
                type="text"
                value={fullName}
                onChange={(e) => setFullName(e.target.value)}
                className="w-full pl-10 pr-4 py-3 rounded-xl transition-all outline-none text-sm"
                placeholder="Full Name (Optional)"
                style={{ width: '100%', paddingLeft: '2.5rem', paddingRight: '1rem', paddingTop: '0.75rem', paddingBottom: '0.75rem', backgroundColor: 'rgba(255, 255, 255, 0.05)', border: '1px solid rgba(192, 253, 18, 0.2)', borderRadius: '0.75rem', fontSize: '0.875rem', color: '#ffffff', outline: 'none' }}
              />
            </div>

            <div className="relative">
              <div className="absolute inset-y-0 left-0 pl-3 flex items-center pointer-events-none" style={{ position: 'absolute', top: 0, bottom: 0, left: 0, paddingLeft: '0.75rem', display: 'flex', alignItems: 'center', pointerEvents: 'none' }}>
                <Mail size={18} style={{ color: '#64748b' }} />
              </div>
              <input
                type="email"
                required
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                className="w-full pl-10 pr-4 py-3 rounded-xl transition-all outline-none text-sm"
                placeholder="Email address"
                style={{ width: '100%', paddingLeft: '2.5rem', paddingRight: '1rem', paddingTop: '0.75rem', paddingBottom: '0.75rem', backgroundColor: 'rgba(255, 255, 255, 0.05)', border: '1px solid rgba(192, 253, 18, 0.2)', borderRadius: '0.75rem', fontSize: '0.875rem', color: '#ffffff', outline: 'none' }}
              />
            </div>

            <div className="relative">
              <div className="absolute inset-y-0 left-0 pl-3 flex items-center pointer-events-none" style={{ position: 'absolute', top: 0, bottom: 0, left: 0, paddingLeft: '0.75rem', display: 'flex', alignItems: 'center', pointerEvents: 'none' }}>
                <Lock size={18} style={{ color: '#64748b' }} />
              </div>
              <input
                type="password"
                required
                minLength={8}
                maxLength={72}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                className="w-full pl-10 pr-4 py-3 rounded-xl transition-all outline-none text-sm"
                placeholder="Password (min. 8 chars, letters & numbers)"
                style={{ width: '100%', paddingLeft: '2.5rem', paddingRight: '1rem', paddingTop: '0.75rem', paddingBottom: '0.75rem', backgroundColor: 'rgba(255, 255, 255, 0.05)', border: '1px solid rgba(192, 253, 18, 0.2)', borderRadius: '0.75rem', fontSize: '0.875rem', color: '#ffffff', outline: 'none' }}
              />
            </div>
          </div>

          <label
            htmlFor="register-consent-checkbox"
            style={{
              display: 'flex',
              alignItems: 'flex-start',
              gap: '0.6rem',
              padding: '0.65rem 0.75rem',
              borderRadius: '0.75rem',
              backgroundColor: 'rgba(255, 255, 255, 0.03)',
              border: '1px solid rgba(192, 253, 18, 0.2)',
              cursor: 'pointer',
            }}
          >
            <input
              id="register-consent-checkbox"
              type="checkbox"
              checked={consentAccepted}
              onChange={(e) => updateConsentAccepted(e.target.checked)}
              required
              style={{
                marginTop: '0.15rem',
                accentColor: '#c0fd12',
                width: '1rem',
                height: '1rem',
                flexShrink: 0,
                cursor: 'pointer',
              }}
            />
            <span style={{ fontSize: '0.78rem', color: '#cbd5e1', lineHeight: 1.45 }}>
              I confirm that I am at least <strong>18 years old</strong> and agree to the{' '}
              <Link to="/terms-of-service" target="_blank" rel="noopener noreferrer" style={{ color: '#c0fd12', textDecoration: 'underline' }}>
                Terms of Service
              </Link>{' '}
              and{' '}
              <Link to="/privacy-policy" target="_blank" rel="noopener noreferrer" style={{ color: '#c0fd12', textDecoration: 'underline' }}>
                Privacy Policy
              </Link>
              .
            </span>
          </label>

          <div className="flex items-start gap-2 px-1" style={{ display: 'flex', alignItems: 'flex-start', gap: '0.5rem', paddingLeft: '0.25rem' }}>
            <ShieldCheck size={16} style={{ color: '#c0fd12', marginTop: '0.125rem' }} />
            <p style={{ fontSize: '10px', color: '#94a3b8', textTransform: 'uppercase', letterSpacing: '0.1em', margin: 0 }}>
              Your identity will be protected by Nefertiti's advanced security layer.
            </p>
          </div>

          <button
            type="submit"
            disabled={loading || !consentAccepted}
            className="w-full py-4 rounded-xl font-bold shadow-lg transition-all flex items-center justify-center gap-2 disabled:opacity-50 disabled:cursor-not-allowed"
            style={{ width: '100%', padding: '1rem 0', backgroundColor: '#c0fd12', color: '#000000', border: 'none', borderRadius: '0.75rem', fontWeight: 700, boxShadow: '0 0 25px rgba(192, 253, 18, 0.3)', display: 'flex', alignItems: 'center', justifyContent: 'center', gap: '0.5rem', cursor: loading || !consentAccepted ? 'not-allowed' : 'pointer', opacity: loading || !consentAccepted ? 0.5 : 1 }}
          >
            {loading ? <Loader2 className="animate-spin" /> : <UserPlus size={20} />}
            <span>{loading ? 'Creating Identity...' : 'Create Account'}</span>
          </button>
        </form>

        {/* Divider & Google SSO */}
        <div style={{ display: 'flex', alignItems: 'center', margin: '1.5rem 0', gap: '0.5rem' }}>
          <div style={{ flex: 1, height: '1px', backgroundColor: 'rgba(212, 175, 55, 0.2)' }} />
          <span style={{ fontSize: '0.75rem', color: '#94a3b8', textTransform: 'uppercase', letterSpacing: '0.05em' }}>OR</span>
          <div style={{ flex: 1, height: '1px', backgroundColor: 'rgba(212, 175, 55, 0.2)' }} />
        </div>

        {/* Google SSO Container */}
        <div id="googleRegisterBtn" style={{ display: 'flex', justifyContent: 'center', width: '100%', minHeight: '44px' }}>
          <button
            type="button"
            onClick={() => {
              setError('Google Sign-Up is still loading or blocked by your browser. Please retry or register with email and password.');
            }}
            style={{ width: '100%', padding: '0.75rem', borderRadius: '0.75rem', border: '1px solid rgba(212, 175, 55, 0.3)', backgroundColor: '#ffffff', color: '#334155', fontWeight: 600, fontSize: '0.875rem', cursor: 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center', gap: '0.75rem', boxShadow: '0 2px 8px rgba(0,0,0,0.05)' }}
          >
            <svg width="18" height="18" viewBox="0 0 24 24">
              <path fill="#4285F4" d="M22.56 12.25c0-.78-.07-1.53-.2-2.25H12v4.26h5.92c-.26 1.37-1.04 2.53-2.21 3.31v2.77h3.57c2.08-1.92 3.28-4.74 3.28-8.09z"/>
              <path fill="#34A853" d="M12 23c2.97 0 5.46-.98 7.28-2.66l-3.57-2.77c-.98.66-2.23 1.06-3.71 1.06-2.86 0-5.29-1.93-6.16-4.53H2.18v2.84C3.99 20.53 7.7 23 12 23z"/>
              <path fill="#FBBC05" d="M5.84 14.09c-.22-.66-.35-1.36-.35-2.09s.13-1.43.35-2.09V7.06H2.18C1.43 8.55 1 10.22 1 12s.43 3.45 1.18 4.94l2.85-2.22.81-.63z"/>
              <path fill="#EA4335" d="M12 5.38c1.62 0 3.06.56 4.21 1.64l3.15-3.15C17.45 2.09 14.97 1 12 1 7.7 1 3.99 3.47 2.18 7.06l3.66 2.84c.87-2.6 3.3-4.52 6.16-4.52z"/>
            </svg>
            <span>Sign up with Google</span>
          </button>
        </div>

        <div className="text-center pt-4" style={{ textAlign: 'center', paddingTop: '1rem' }}>
          <p className="text-sm text-slate-500" style={{ color: '#64748b', fontSize: '0.875rem', textAlign: 'center' }}>
            Already have an account?{' '}
            <Link to="/login" className="text-gold-dark font-semibold hover:underline" style={{ color: 'var(--gold-dark)', fontWeight: 600, textDecoration: 'none' }}>
              Sign in
            </Link>
          </p>
        </div>
        </>
        )}
      </motion.div>

      {/* Google SSO Completion Modal (Invitation Code & 18+/Policy Consent) */}
      {showGoogleInviteModal && (
        <div
          style={{
            position: 'fixed',
            inset: 0,
            backgroundColor: 'rgba(4, 6, 12, 0.8)',
            backdropFilter: 'blur(8px)',
            WebkitBackdropFilter: 'blur(8px)',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            zIndex: 50,
            padding: '1rem',
          }}
        >
          <motion.div
            initial={{ opacity: 0, scale: 0.94, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            style={{
              width: '100%',
              maxWidth: '26rem',
              background: 'linear-gradient(180deg, rgba(20, 23, 34, 0.98) 0%, rgba(12, 14, 22, 0.99) 100%)',
              borderRadius: '1.5rem',
              padding: '1.75rem',
              boxShadow: '0 24px 64px rgba(0, 0, 0, 0.72), 0 0 36px rgba(192, 253, 18, 0.08)',
              border: '1px solid rgba(192, 253, 18, 0.3)',
              color: '#f8fafc',
            }}
          >
            <div style={{ textAlign: 'center', marginBottom: '1.35rem' }}>
              <div
                style={{
                  width: '3.5rem',
                  height: '3.5rem',
                  margin: '0 auto 0.9rem',
                  backgroundColor: 'rgba(192, 253, 18, 0.12)',
                  border: '1px solid rgba(192, 253, 18, 0.35)',
                  borderRadius: '1rem',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  boxShadow: '0 0 24px rgba(192, 253, 18, 0.14)',
                }}
              >
                <Key size={26} style={{ color: '#c0fd12' }} />
              </div>
              <h3 style={{ fontSize: '1.3rem', fontWeight: 800, color: '#ffffff', margin: '0 0 0.4rem 0', letterSpacing: '-0.02em' }}>
                {googleNeedsInvite ? 'Complete Beta Registration' : 'Confirm Age & Policies'}
              </h3>
              <p style={{ fontSize: '0.84rem', color: '#94a3b8', margin: 0, lineHeight: 1.55 }}>
                {googleNeedsInvite
                  ? 'Enter your beta invitation code and confirm your age and policy acceptance to finish signing up with Google.'
                  : 'Confirm that you are 18 or older and accept our policies to finish signing up with Google.'}
              </p>
            </div>

            {error && (
              <div
                style={{
                  padding: '0.75rem 0.9rem',
                  backgroundColor: 'rgba(239, 68, 68, 0.14)',
                  border: '1px solid rgba(248, 113, 113, 0.4)',
                  borderRadius: '0.75rem',
                  color: '#fecaca',
                  fontSize: '0.82rem',
                  lineHeight: 1.45,
                  marginBottom: '1rem',
                }}
              >
                {error}
              </div>
            )}

            {googleNeedsInvite && (
              <div style={{ marginBottom: '1.1rem' }}>
                <label
                  htmlFor="register-beta-code-input"
                  style={{
                    display: 'block',
                    fontSize: '0.72rem',
                    fontWeight: 700,
                    letterSpacing: '0.08em',
                    textTransform: 'uppercase',
                    color: '#94a3b8',
                    marginBottom: '0.45rem',
                  }}
                >
                  Beta Invitation Code
                </label>
                <div style={{ position: 'relative' }}>
                  <Key
                    size={16}
                    style={{
                      position: 'absolute',
                      left: '0.9rem',
                      top: '50%',
                      transform: 'translateY(-50%)',
                      color: '#c0fd12',
                      pointerEvents: 'none',
                    }}
                  />
                  <input
                    id="register-beta-code-input"
                    type="text"
                    value={invitationCode}
                    onChange={(e) => updateInvitationCode(e.target.value)}
                    placeholder="e.g. NEF-BETA-YYW4Z"
                    style={{
                      width: '100%',
                      padding: '0.8rem 1rem 0.8rem 2.55rem',
                      backgroundColor: '#080b13',
                      border: '1px solid rgba(192, 253, 18, 0.3)',
                      borderRadius: '0.85rem',
                      fontSize: '0.9rem',
                      fontFamily: 'var(--mono)',
                      letterSpacing: '0.04em',
                      color: '#ffffff',
                      outline: 'none',
                      boxSizing: 'border-box',
                    }}
                  />
                </div>
              </div>
            )}

            <label
              htmlFor="register-google-consent-checkbox"
              style={{
                display: 'flex',
                alignItems: 'flex-start',
                gap: '0.65rem',
                marginBottom: '1.35rem',
                padding: '0.8rem 0.9rem',
                borderRadius: '0.85rem',
                backgroundColor: 'rgba(255, 255, 255, 0.03)',
                border: '1px solid rgba(255, 255, 255, 0.09)',
                cursor: 'pointer',
              }}
            >
              <input
                id="register-google-consent-checkbox"
                type="checkbox"
                checked={consentAccepted}
                onChange={(e) => updateConsentAccepted(e.target.checked)}
                style={{ marginTop: '0.15rem', width: '1rem', height: '1rem', flexShrink: 0, cursor: 'pointer', accentColor: '#c0fd12' }}
              />
              <span style={{ fontSize: '0.8rem', color: '#cbd5e1', lineHeight: 1.5 }}>
                I confirm that I am at least <strong style={{ color: '#ffffff' }}>18 years old</strong> and agree to the{' '}
                <Link to="/terms-of-service" target="_blank" rel="noopener noreferrer" style={{ color: '#c0fd12', textDecoration: 'underline', fontWeight: 600 }}>
                  Terms of Service
                </Link>{' '}
                and{' '}
                <Link to="/privacy-policy" target="_blank" rel="noopener noreferrer" style={{ color: '#c0fd12', textDecoration: 'underline', fontWeight: 600 }}>
                  Privacy Policy
                </Link>
                .
              </span>
            </label>

            <div style={{ display: 'flex', gap: '0.75rem' }}>
              <button
                type="button"
                onClick={() => setShowGoogleInviteModal(false)}
                style={{
                  flex: 1,
                  padding: '0.8rem 1rem',
                  border: '1px solid rgba(255, 255, 255, 0.14)',
                  backgroundColor: 'rgba(255, 255, 255, 0.05)',
                  borderRadius: '0.85rem',
                  color: '#cbd5e1',
                  fontWeight: 600,
                  fontSize: '0.875rem',
                  cursor: 'pointer',
                }}
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={loading || !consentAccepted || (googleNeedsInvite && !invitationCode.trim())}
                onClick={() => handleGoogleLogin(null, invitationCode, consentAccepted)}
                style={{
                  flex: 1.35,
                  padding: '0.8rem 1rem',
                  border: 'none',
                  backgroundColor: '#c0fd12',
                  borderRadius: '0.85rem',
                  color: '#08090d',
                  fontWeight: 800,
                  fontSize: '0.875rem',
                  boxShadow: '0 6px 22px rgba(192, 253, 18, 0.25)',
                  cursor: loading || !consentAccepted || (googleNeedsInvite && !invitationCode.trim()) ? 'not-allowed' : 'pointer',
                  opacity: loading || !consentAccepted || (googleNeedsInvite && !invitationCode.trim()) ? 0.45 : 1,
                }}
              >
                {loading ? 'Submitting...' : 'Complete Sign Up'}
              </button>
            </div>
          </motion.div>
        </div>
      )}
    </div>
  );
};
