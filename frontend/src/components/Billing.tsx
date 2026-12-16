import React, { useCallback, useEffect, useState } from 'react';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { motion } from 'framer-motion';
import {
  AlertCircle,
  ArrowLeft,
  Check,
  CheckCircle2,
  Copy,
  CreditCard,
  ExternalLink,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Zap,
} from 'lucide-react';
import { BillingService } from '../services/billing.service';
import { AuthService } from '../services/auth.service';
import type { EntitlementStatus } from '../types/auth.types';

function formatUnixDate(ts?: number | null): string {
  if (!ts) return '—';
  return new Date(ts * 1000).toLocaleDateString(undefined, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
  });
}

export const Billing: React.FC = () => {
  const navigate = useNavigate();
  const [searchParams, setSearchParams] = useSearchParams();
  const [entitlement, setEntitlement] = useState<EntitlementStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [showKey, setShowKey] = useState(false);
  const [copied, setCopied] = useState(false);
  const [confirmEarlyUpgrade, setConfirmEarlyUpgrade] = useState(false);

  const currentUser = AuthService.getUser();

  const fetchStatus = useCallback(async () => {
    setLoading(true);
    setError('');
    try {
      const checkoutId = searchParams.get('checkout_id');
      if (checkoutId) {
        const synced = await BillingService.syncPolarCheckout(checkoutId);
        setEntitlement(synced);
        setNotice(
          synced.entitlement_state === 'active_paid'
            ? 'Payment confirmed! Your Beta subscription is active and commercial use is unlocked.'
            : 'Checkout completed! Your 14-day card-on-file trial is active. Your Product Key is ready below.'
        );
        // Clean query param so page refresh doesn't re-sync unnecessarily
        setSearchParams({}, { replace: true });
      } else {
        const status = await BillingService.getEntitlementStatus();
        setEntitlement(status);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to load subscription status');
    } finally {
      setLoading(false);
    }
  }, [searchParams, setSearchParams]);

  useEffect(() => {
    if (!AuthService.getUser()) {
      navigate('/login');
      return;
    }
    fetchStatus();
  }, [navigate, fetchStatus]);

  const handleActivateStage1 = async () => {
    setBusyAction('stage1');
    setError('');
    setNotice('');
    try {
      const updated = await BillingService.activateNoCardTrial();
      setEntitlement(updated);
      setShowKey(true);
      setNotice(
        'Stage 1 activated! Your 14-day free trial (no card required) is live and your personal Product Key has been saved to your Vault.'
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to activate Stage 1 trial');
    } finally {
      setBusyAction(null);
    }
  };

  const handlePolarCheckout = async (allowTrial: boolean) => {
    setBusyAction(allowTrial ? 'stage2' : 'upgrade_checkout');
    setError('');
    setNotice('');
    try {
      const res = await BillingService.createPolarCheckout(allowTrial);
      window.location.href = res.checkout_url;
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to launch Polar checkout');
      setBusyAction(null);
    }
  };

  const handleUpgradeTrialEarly = async () => {
    setBusyAction('upgrade_early');
    setError('');
    setNotice('');
    try {
      const updated = await BillingService.upgradeTrialEarly();
      setEntitlement(updated);
      setConfirmEarlyUpgrade(false);
      setNotice(
        'Early upgrade initiated! Polar is billing your card on file now. Commercial use unlocks automatically as soon as payment clears.'
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to end trial early');
    } finally {
      setBusyAction(null);
    }
  };

  const handleOpenPortal = async () => {
    setBusyAction('portal');
    setError('');
    try {
      const res = await BillingService.createPolarPortal();
      window.open(res.portal_url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to open Polar Customer Portal');
    } finally {
      setBusyAction(null);
    }
  };

  const handleRotateKey = async () => {
    setBusyAction('rotate');
    setError('');
    setNotice('');
    try {
      const updated = await BillingService.rotateProductKey();
      setEntitlement(updated);
      setShowKey(true);
      setNotice('Product Key rotated and updated in your Vault. Paste the new key into hive-gui.');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to rotate Product Key');
    } finally {
      setBusyAction(null);
    }
  };

  const handleCopyKey = async () => {
    if (!entitlement?.product_key) return;
    try {
      await navigator.clipboard.writeText(entitlement.product_key);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      setError('Could not access clipboard. Reveal and copy your Product Key manually.');
    }
  };

  if (loading) {
    return (
      <div className="min-h-screen flex items-center justify-center bg-[#fdfdfd]">
        <div className="text-center space-y-4">
          <Loader2 className="w-12 h-12 text-gold animate-spin mx-auto" />
          <p className="text-slate-500 font-medium font-serif italic">Loading your Nefertiti Cloud Plan...</p>
        </div>
      </div>
    );
  }

  const state = entitlement?.entitlement_state ?? 'none';
  const isStage1 = state === 'trial_nocard';
  const isStage2 = state === 'trial_card';
  const isPaid = state === 'active_paid';
  const isExpiredOrRevoked = state === 'expired' || state === 'revoked' || state === 'past_due';

  const stageLabel =
    isPaid
      ? 'Stage 3 — Active Paid Beta ($19/mo)'
      : isStage2
      ? 'Stage 2 — 14-Day Card Trial'
      : isStage1
      ? 'Stage 1 — 14-Day Free Trial (No Card)'
      : state === 'past_due'
      ? 'Payment Past Due'
      : isExpiredOrRevoked
      ? 'Trial / Subscription Ended'
      : 'No Active Cloud Plan';

  return (
    <div className="min-h-screen bg-[#fdfdfd] py-12 px-4 md:px-8">
      <div className="max-w-5xl mx-auto space-y-8">
        {/* Header */}
        <div className="flex flex-col md:flex-row md:items-center justify-between gap-6">
          <div className="space-y-2">
            <button
              type="button"
              onClick={() => navigate('/dashboard')}
              className="flex items-center gap-2 text-slate-500 hover:text-gold-dark transition-colors mb-4"
              style={{ background: 'none', border: 'none', cursor: 'pointer' }}
            >
              <ArrowLeft size={18} />
              <span className="font-medium">Back to My Hive</span>
            </button>
            <div className="flex items-center gap-3">
              <CreditCard size={32} className="text-gold" />
              <h1 className="text-4xl font-serif font-bold text-gold-dark m-0" style={{ fontFamily: 'var(--serif)' }}>
                Cloud Plan &amp; Billing
              </h1>
            </div>
            <p className="text-slate-500 max-w-xl">
              Manage your Nefertiti Beta monthly subscription ({currentUser?.email}) and your personal Product Key for{' '}
              <strong>hive-gui</strong>.
            </p>
          </div>

          <div
            className="glass p-5 rounded-3xl flex flex-col gap-2 min-w-[260px]"
            style={{ background: 'var(--surface)', border: '1px solid var(--border)' }}
          >
            <span className="text-[10px] text-slate-400 uppercase tracking-widest font-bold">Current Status</span>
            <div className="text-lg font-bold text-slate-800">{stageLabel}</div>
            <div className="flex items-center gap-2 text-xs font-semibold">
              {entitlement?.commercial_use_allowed ? (
                <span className="inline-flex items-center gap-1.5 text-emerald-700 bg-emerald-50 border border-emerald-200 px-2.5 py-1 rounded-full">
                  <ShieldCheck size={14} /> Commercial Use Permitted
                </span>
              ) : (
                <span className="inline-flex items-center gap-1.5 text-amber-800 bg-amber-50 border border-amber-200 px-2.5 py-1 rounded-full">
                  <ShieldAlert size={14} /> Non-Commercial Trial / Inactive
                </span>
              )}
            </div>
            {(isStage1 || isStage2) && entitlement?.trial_ends_at && (
              <p className="text-xs text-slate-500 m-0">
                Trial ends <strong>{formatUnixDate(entitlement.trial_ends_at)}</strong>
                {typeof entitlement.days_remaining === 'number' ? ` (${entitlement.days_remaining}d left)` : ''}
              </p>
            )}
            {isPaid && entitlement?.current_period_end && (
              <p className="text-xs text-slate-500 m-0">
                Renews <strong>{formatUnixDate(entitlement.current_period_end)}</strong>
              </p>
            )}
          </div>
        </div>

        {/* Alerts */}
        {notice && (
          <div className="p-4 rounded-2xl bg-emerald-50 border border-emerald-200 text-emerald-900 text-sm flex items-start gap-3">
            <CheckCircle2 size={18} className="text-emerald-600 mt-0.5 flex-shrink-0" />
            <span>{notice}</span>
          </div>
        )}
        {error && (
          <div className="p-4 rounded-2xl bg-red-50 border border-red-200 text-red-900 text-sm flex items-start gap-3">
            <AlertCircle size={18} className="text-red-600 mt-0.5 flex-shrink-0" />
            <span>{error}</span>
          </div>
        )}

        {/* Personal Product Key Card */}
        {entitlement?.has_product_key && (
          <motion.div
            initial={{ opacity: 0, y: 12 }}
            animate={{ opacity: 1, y: 0 }}
            className="glass rounded-3xl p-6 md:p-8 space-y-4"
            style={{ background: 'var(--surface)', border: '1px solid var(--border)' }}
          >
            <div className="flex flex-col md:flex-row md:items-center justify-between gap-4">
              <div className="flex items-center gap-3">
                <div className="w-11 h-11 rounded-2xl bg-gold-muted flex items-center justify-center border border-gold/20">
                  <KeyRound size={22} className="text-gold-dark" />
                </div>
                <div>
                  <h2 className="text-lg font-bold text-slate-800 m-0">Personal Product Key (Saved in Your Vault)</h2>
                  <p className="text-xs text-slate-500 m-0">
                    Paste this key once in <strong>hive-gui → Cloud Plan</strong>. It automatically stays valid as you move through Stage 1 → Stage 2 → Paid Beta.
                  </p>
                </div>
              </div>
              <button
                type="button"
                disabled={busyAction !== null || !entitlement.hosted_access_allowed}
                onClick={handleRotateKey}
                className="inline-flex items-center gap-2 px-4 py-2 rounded-xl text-xs font-bold text-slate-700 bg-slate-100 hover:bg-slate-200 transition-colors disabled:opacity-50"
                style={{ border: 'none', cursor: 'pointer' }}
              >
                <RefreshCw size={14} className={busyAction === 'rotate' ? 'animate-spin' : ''} />
                Rotate Key
              </button>
            </div>

            <div className="flex flex-col sm:flex-row items-stretch sm:items-center gap-3 p-4 rounded-2xl bg-slate-900 text-slate-100 font-mono text-sm">
              <div className="flex-1 truncate">
                {showKey && entitlement.product_key
                  ? entitlement.product_key
                  : entitlement.product_key_prefix || 'NFRT-KEY-••••••••••••'}
              </div>
              <div className="flex items-center gap-2">
                {entitlement.product_key && (
                  <>
                    <button
                      type="button"
                      onClick={() => setShowKey((v) => !v)}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 text-xs font-sans font-semibold"
                      style={{ border: 'none', cursor: 'pointer' }}
                    >
                      {showKey ? <EyeOff size={14} /> : <Eye size={14} />}
                      {showKey ? 'Hide' : 'Reveal'}
                    </button>
                    <button
                      type="button"
                      onClick={handleCopyKey}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-gold-dark hover:opacity-90 text-white text-xs font-sans font-semibold"
                      style={{ border: 'none', cursor: 'pointer' }}
                    >
                      {copied ? <Check size={14} /> : <Copy size={14} />}
                      {copied ? 'Copied' : 'Copy Key'}
                    </button>
                  </>
                )}
              </div>
            </div>
          </motion.div>
        )}

        {/* 3-Stage Plan Cards */}
        <div className="grid grid-cols-1 md:grid-cols-3 gap-6">
          {/* Stage 1 Card */}
          <div
            className="glass rounded-3xl p-7 flex flex-col justify-between gap-6"
            style={{
              background: 'var(--surface)',
              border: isStage1 ? '2px solid var(--gold)' : '1px solid var(--border)',
            }}
          >
            <div className="space-y-4">
              <div className="flex items-center justify-between">
                <span className="text-xs font-bold uppercase tracking-widest text-slate-400">Stage 1</span>
                {isStage1 && (
                  <span className="text-[10px] font-bold uppercase tracking-widest px-2.5 py-1 rounded-full bg-gold text-white">
                    Active
                  </span>
                )}
              </div>
              <div>
                <h3 className="text-2xl font-serif font-bold text-slate-800 m-0">14-Day Free Trial</h3>
                <p className="text-xs text-slate-500 mt-1">No credit card required · Non-commercial evaluation</p>
              </div>
              <div className="text-3xl font-bold text-slate-900">
                $0 <span className="text-sm font-normal text-slate-400">/ 14 days</span>
              </div>
              <ul className="space-y-2.5 p-0 list-none text-sm text-slate-600">
                <li className="flex items-start gap-2">
                  <CheckCircle2 size={16} className="text-gold mt-0.5 flex-shrink-0" />
                  <span>1-click activation, no payment processor required</span>
                </li>
                <li className="flex items-start gap-2">
                  <CheckCircle2 size={16} className="text-gold mt-0.5 flex-shrink-0" />
                  <span>Personal Product Key saved straight to your Vault</span>
                </li>
                <li className="flex items-start gap-2">
                  <CheckCircle2 size={16} className="text-gold mt-0.5 flex-shrink-0" />
                  <span>Full hosted PQ-encrypted access for personal testing</span>
                </li>
              </ul>
            </div>

            {state === 'none' && entitlement?.stage1_eligible ? (
              <button
                type="button"
                disabled={busyAction !== null}
                onClick={handleActivateStage1}
                className="w-full py-3.5 rounded-2xl bg-gold-dark text-white font-bold text-xs uppercase tracking-widest flex items-center justify-center gap-2 disabled:opacity-50"
                style={{ border: 'none', cursor: 'pointer' }}
              >
                {busyAction === 'stage1' ? <Loader2 size={16} className="animate-spin" /> : <Sparkles size={16} />}
                Start 14-Day Free Trial
              </button>
            ) : (
              <div className="text-center text-xs font-semibold text-slate-400 py-3 rounded-2xl bg-slate-50">
                {isStage1 ? 'Currently on Stage 1 Trial' : 'Stage 1 Completed / Not Eligible'}
              </div>
            )}
          </div>

          {/* Stage 2 Card */}
          <div
            className="glass rounded-3xl p-7 flex flex-col justify-between gap-6"
            style={{
              background: 'var(--surface)',
              border: isStage2 || isStage1 || isExpiredOrRevoked ? '2px solid var(--gold)' : '1px solid var(--border)',
            }}
          >
            <div className="space-y-4">
              <div className="flex items-center justify-between">
                <span className="text-xs font-bold uppercase tracking-widest text-slate-400">Stage 2</span>
                {isStage2 && (
                  <span className="text-[10px] font-bold uppercase tracking-widest px-2.5 py-1 rounded-full bg-gold text-white">
                    Active
                  </span>
                )}
              </div>
              <div>
                <h3 className="text-2xl font-serif font-bold text-slate-800 m-0">14-Day Card Trial</h3>
                <p className="text-xs text-slate-500 mt-1">Card on file via Polar · Auto-bills $19/mo after 14 days</p>
              </div>
              <div className="text-3xl font-bold text-slate-900">
                $0 <span className="text-sm font-normal text-slate-400">today → $19/mo</span>
              </div>
              <ul className="space-y-2.5 p-0 list-none text-sm text-slate-600">
                <li className="flex items-start gap-2">
                  <CheckCircle2 size={16} className="text-gold mt-0.5 flex-shrink-0" />
                  <span>14 additional free days with seamless auto-billing</span>
                </li>
                <li className="flex items-start gap-2">
                  <CheckCircle2 size={16} className="text-gold mt-0.5 flex-shrink-0" />
                  <span>Same Product Key keeps working with zero downtime</span>
                </li>
                <li className="flex items-start gap-2">
                  <CheckCircle2 size={16} className="text-gold mt-0.5 flex-shrink-0" />
                  <span>Cancel anytime or upgrade early to unlock commercial use</span>
                </li>
              </ul>
            </div>

            {isStage2 ? (
              <div className="space-y-2">
                <button
                  type="button"
                  disabled={busyAction !== null}
                  onClick={handleOpenPortal}
                  className="w-full py-3 rounded-2xl bg-slate-100 hover:bg-slate-200 text-slate-800 font-bold text-xs uppercase tracking-widest flex items-center justify-center gap-2"
                  style={{ border: 'none', cursor: 'pointer' }}
                >
                  Manage Card / Cancel <ExternalLink size={14} />
                </button>
              </div>
            ) : !isPaid ? (
              <button
                type="button"
                disabled={busyAction !== null || !entitlement?.polar_configured}
                onClick={() => handlePolarCheckout(true)}
                className="w-full py-3.5 rounded-2xl bg-gold-dark text-white font-bold text-xs uppercase tracking-widest flex items-center justify-center gap-2 disabled:opacity-50"
                style={{ border: 'none', cursor: 'pointer' }}
              >
                {busyAction === 'stage2' ? <Loader2 size={16} className="animate-spin" /> : <CreditCard size={16} />}
                Start 14-Day Card Trial
              </button>
            ) : (
              <div className="text-center text-xs font-semibold text-slate-400 py-3 rounded-2xl bg-slate-50">
                Converted to Active Paid
              </div>
            )}
          </div>

          {/* Stage 3 Card (Paid Beta + Early Upgrade) */}
          <div
            className="glass rounded-3xl p-7 flex flex-col justify-between gap-6"
            style={{
              background: 'var(--surface)',
              border: isPaid ? '2px solid #059669' : '1px solid var(--border)',
            }}
          >
            <div className="space-y-4">
              <div className="flex items-center justify-between">
                <span className="text-xs font-bold uppercase tracking-widest text-slate-400">Stage 3 · Paid</span>
                {isPaid && (
                  <span className="text-[10px] font-bold uppercase tracking-widest px-2.5 py-1 rounded-full bg-emerald-600 text-white">
                    Commercial
                  </span>
                )}
              </div>
              <div>
                <h3 className="text-2xl font-serif font-bold text-slate-800 m-0">Beta Monthly</h3>
                <p className="text-xs text-slate-500 mt-1">Active paid subscription · Commercial use permitted</p>
              </div>
              <div className="text-3xl font-bold text-slate-900">
                ${entitlement?.plan_price_usd ?? 19} <span className="text-sm font-normal text-slate-400">/ month</span>
              </div>
              <ul className="space-y-2.5 p-0 list-none text-sm text-slate-600">
                <li className="flex items-start gap-2">
                  <CheckCircle2 size={16} className="text-emerald-600 mt-0.5 flex-shrink-0" />
                  <span>
                    <strong>Commercial use of hosted servers permitted</strong>
                  </span>
                </li>
                <li className="flex items-start gap-2">
                  <CheckCircle2 size={16} className="text-emerald-600 mt-0.5 flex-shrink-0" />
                  <span>Skip remaining trial anytime via Early Upgrade</span>
                </li>
                <li className="flex items-start gap-2">
                  <CheckCircle2 size={16} className="text-emerald-600 mt-0.5 flex-shrink-0" />
                  <span>Tax-compliant invoices &amp; self-service billing via Polar</span>
                </li>
              </ul>
            </div>

            {isPaid ? (
              <button
                type="button"
                disabled={busyAction !== null}
                onClick={handleOpenPortal}
                className="w-full py-3.5 rounded-2xl bg-emerald-700 text-white font-bold text-xs uppercase tracking-widest flex items-center justify-center gap-2 disabled:opacity-50"
                style={{ border: 'none', cursor: 'pointer' }}
              >
                {busyAction === 'portal' ? <Loader2 size={16} className="animate-spin" /> : <ExternalLink size={16} />}
                Manage Subscription &amp; Invoices
              </button>
            ) : isStage2 ? (
              confirmEarlyUpgrade ? (
                <div className="space-y-2 p-3 rounded-2xl bg-amber-50 border border-amber-200">
                  <p className="text-xs text-amber-900 m-0 font-medium">
                    End your 14-day trial now and bill <strong>$19.00</strong> to your card on file immediately?
                  </p>
                  <div className="flex gap-2">
                    <button
                      type="button"
                      disabled={busyAction !== null}
                      onClick={handleUpgradeTrialEarly}
                      className="flex-1 py-2 rounded-xl bg-emerald-700 text-white text-xs font-bold"
                      style={{ border: 'none', cursor: 'pointer' }}
                    >
                      {busyAction === 'upgrade_early' ? 'Billing...' : 'Confirm $19 Now'}
                    </button>
                    <button
                      type="button"
                      disabled={busyAction !== null}
                      onClick={() => setConfirmEarlyUpgrade(false)}
                      className="px-3 py-2 rounded-xl bg-white text-slate-600 text-xs font-bold border border-slate-200"
                      style={{ cursor: 'pointer' }}
                    >
                      Cancel
                    </button>
                  </div>
                </div>
              ) : (
                <button
                  type="button"
                  disabled={busyAction !== null}
                  onClick={() => setConfirmEarlyUpgrade(true)}
                  className="w-full py-3.5 rounded-2xl bg-emerald-700 text-white font-bold text-xs uppercase tracking-widest flex items-center justify-center gap-2 disabled:opacity-50"
                  style={{ border: 'none', cursor: 'pointer' }}
                >
                  <Zap size={16} />
                  End Trial &amp; Upgrade Now ($19)
                </button>
              )
            ) : (
              <button
                type="button"
                disabled={busyAction !== null || !entitlement?.polar_configured}
                onClick={() => handlePolarCheckout(false)}
                className="w-full py-3.5 rounded-2xl bg-slate-900 text-white font-bold text-xs uppercase tracking-widest flex items-center justify-center gap-2 disabled:opacity-50"
                style={{ border: 'none', cursor: 'pointer' }}
              >
                {busyAction === 'upgrade_checkout' ? <Loader2 size={16} className="animate-spin" /> : <Zap size={16} />}
                Upgrade Early ($19/mo Now)
              </button>
            )}
          </div>
        </div>

        {/* Policy Note */}
        <div className="p-5 rounded-2xl bg-slate-50 border border-slate-200 text-xs text-slate-600 leading-relaxed">
          <strong>Commercial Usage Policy:</strong> Free trials (both Stage 1 no-card trials and Stage 2 card-on-file trials) are strictly for non-commercial evaluation. Commercial use of Nefertiti hosted servers is permitted only on an active paid subscription (Stage 3). You may upgrade early at any time to unlock commercial use immediately.
        </div>
      </div>
    </div>
  );
};
