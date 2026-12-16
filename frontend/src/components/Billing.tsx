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
  Mail,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Zap,
} from 'lucide-react';
import { BillingService } from '../services/billing.service';
import { AuthService } from '../services/auth.service';
import type { EntitlementStatus } from '../types/auth.types';
import '../styles/billing.css';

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
        setShowKey(true);
        setNotice(
          synced.entitlement_state === 'active_paid'
            ? 'Payment confirmed! Your Beta subscription is active, commercial use is unlocked, and your personal Product Key is saved in your Vault.'
            : 'Checkout completed! Your 7-day free trial is active and your personal Product Key has been saved to your Vault.'
        );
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

  const handlePolarCheckout = async (allowTrial: boolean) => {
    setBusyAction(allowTrial ? 'card_trial' : 'upgrade_checkout');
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
      <div className="billing-loading">
        <Loader2 size={40} color="#c0fd12" className="animate-spin" />
        <span>Loading your Nefertiti Cloud Plan...</span>
      </div>
    );
  }

  const state = entitlement?.entitlement_state ?? 'none';
  const isCardTrial = state === 'trial_card';
  const isPaid = state === 'active_paid';
  const isExpiredOrRevoked = state === 'expired' || state === 'revoked' || state === 'past_due';
  const planPrice = entitlement?.plan_price_usd ?? 19;

  const statusLabel = isPaid
    ? `Active Paid Beta ($${planPrice}/mo)`
    : isCardTrial
    ? '7-Day Free Trial (Card on File)'
    : state === 'past_due'
    ? 'Payment Past Due'
    : isExpiredOrRevoked
    ? 'Subscription Ended'
    : 'No Active Cloud Plan';

  return (
    <div className="billing-page">
      <div className="billing-container">
        {/* Top Bar */}
        <div className="billing-topbar">
          <button
            type="button"
            className="billing-back-btn"
            onClick={() => navigate('/dashboard')}
          >
            <ArrowLeft size={16} />
            <span>Back to My Hive</span>
          </button>

          {currentUser?.email && (
            <div className="billing-user-pill">
              <Mail size={14} color="#c0fd12" />
              <span>{currentUser.email}</span>
            </div>
          )}
        </div>

        {/* Hero + Status Card */}
        <div className="billing-hero">
          <div className="billing-hero-copy">
            <span className="billing-eyebrow">
              <Sparkles size={13} />
              Nefertiti Cloud · Beta
            </span>
            <h1 className="billing-title">Cloud Plan &amp; Billing</h1>
            <p className="billing-subtitle">
              Start with a 7-day card-on-file trial or subscribe directly to unlock commercial server access and your personal quantum-safe Product Key for <strong style={{ color: '#e2e8f0' }}>hive-gui</strong>.
            </p>
          </div>

          <div className="billing-status-card">
            <div>
              <div className="billing-status-label">Current Subscription</div>
              <div className="billing-status-title">{statusLabel}</div>
            </div>

            {entitlement?.commercial_use_allowed ? (
              <span className="billing-badge billing-badge-commercial">
                <ShieldCheck size={14} />
                Commercial Use Permitted
              </span>
            ) : (
              <span className="billing-badge billing-badge-trial">
                <ShieldAlert size={14} />
                {isCardTrial ? 'Non-Commercial Trial Only' : 'Commercial Use Locked'}
              </span>
            )}

            <div className="billing-status-meta">
              {isCardTrial && entitlement?.trial_ends_at ? (
                <>
                  Auto-bills <strong>${planPrice}/mo</strong> on{' '}
                  <strong>{formatUnixDate(entitlement.trial_ends_at)}</strong>
                  {typeof entitlement.days_remaining === 'number'
                    ? ` · ${entitlement.days_remaining}d left`
                    : ''}
                </>
              ) : isPaid && entitlement?.current_period_end ? (
                <>
                  Next billing date: <strong>{formatUnixDate(entitlement.current_period_end)}</strong>
                </>
              ) : (
                <>Select a plan below to activate hosted cloud access &amp; generate your Product Key.</>
              )}
            </div>
          </div>
        </div>

        {/* Alerts */}
        {notice && (
          <div className="billing-alert billing-alert-success">
            <CheckCircle2 size={18} color="#34d399" style={{ flexShrink: 0, marginTop: '2px' }} />
            <span>{notice}</span>
          </div>
        )}
        {error && (
          <div className="billing-alert billing-alert-error">
            <AlertCircle size={18} color="#f87171" style={{ flexShrink: 0, marginTop: '2px' }} />
            <span>{error}</span>
          </div>
        )}

        {/* Personal Product Key Panel */}
        {entitlement?.has_product_key && (
          <motion.div
            initial={{ opacity: 0, y: 12 }}
            animate={{ opacity: 1, y: 0 }}
            className="billing-key-card"
          >
            <div className="billing-key-header">
              <div className="billing-key-title-wrap">
                <div className="billing-key-icon">
                  <KeyRound size={21} />
                </div>
                <div>
                  <h2 className="billing-key-title">Personal Product Key · Saved in Vault</h2>
                  <p className="billing-key-desc">
                    Paste this key once into <strong style={{ color: '#e2e8f0' }}>hive-gui → Cloud Plan</strong>. It continues seamlessly when your trial converts to paid Beta.
                  </p>
                </div>
              </div>

              <button
                type="button"
                className="billing-mini-btn"
                disabled={busyAction !== null || !entitlement.hosted_access_allowed}
                onClick={handleRotateKey}
              >
                <RefreshCw size={14} className={busyAction === 'rotate' ? 'animate-spin' : ''} />
                <span>Rotate Key</span>
              </button>
            </div>

            <div className="billing-key-strip">
              <div className="billing-key-value">
                {showKey && entitlement.product_key
                  ? entitlement.product_key
                  : entitlement.product_key_prefix || 'NFRT-KEY-••••••••••••'}
              </div>

              {entitlement.product_key && (
                <div className="billing-key-actions">
                  <button
                    type="button"
                    className="billing-mini-btn"
                    onClick={() => setShowKey((v) => !v)}
                  >
                    {showKey ? <EyeOff size={14} /> : <Eye size={14} />}
                    <span>{showKey ? 'Hide' : 'Reveal'}</span>
                  </button>
                  <button
                    type="button"
                    className="billing-mini-btn billing-mini-btn-accent"
                    onClick={handleCopyKey}
                  >
                    {copied ? <Check size={14} /> : <Copy size={14} />}
                    <span>{copied ? 'Copied' : 'Copy Key'}</span>
                  </button>
                </div>
              )}
            </div>
          </motion.div>
        )}

        {/* 2-Card Plan Grid */}
        <div className="billing-plans-grid">
          {/* Card 1: 7-Day Free Trial (Card on File) */}
          <motion.div
            initial={{ opacity: 0, y: 14 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ delay: 0.05 }}
            className={`billing-plan-card ${isCardTrial || (!isPaid && state === 'none') ? 'billing-plan-card-featured' : ''}`}
          >
            <div className="billing-plan-top">
              <div className="billing-plan-meta">
                <span className="billing-plan-kicker">Try Free First</span>
                <span className="billing-plan-tag billing-plan-tag-lime">
                  {isCardTrial ? 'Active Trial' : '7 Days Free'}
                </span>
              </div>

              <div>
                <h3 className="billing-plan-name">7-Day Free Trial</h3>
                <p className="billing-plan-sub">
                  Card on file via Polar · Auto-bills ${planPrice}/mo on day 7
                </p>
              </div>

              <div className="billing-price-row">
                <span className="billing-price-amount">$0</span>
                <span className="billing-price-unit">today · then ${planPrice}/mo</span>
              </div>

              <ul className="billing-feature-list">
                <li className="billing-feature-item">
                  <CheckCircle2 size={17} color="#c0fd12" style={{ flexShrink: 0, marginTop: '2px' }} />
                  <span>Full hosted PQ-encrypted access for 7 days free</span>
                </li>
                <li className="billing-feature-item">
                  <CheckCircle2 size={17} color="#c0fd12" style={{ flexShrink: 0, marginTop: '2px' }} />
                  <span>Personal Product Key generated &amp; saved automatically to your Vault</span>
                </li>
                <li className="billing-feature-item">
                  <CheckCircle2 size={17} color="#c0fd12" style={{ flexShrink: 0, marginTop: '2px' }} />
                  <span>Cancel anytime before day 7, or upgrade early whenever you&apos;re ready</span>
                </li>
              </ul>
            </div>

            {isCardTrial ? (
              <button
                type="button"
                className="billing-btn billing-btn-outline"
                disabled={busyAction !== null}
                onClick={handleOpenPortal}
              >
                {busyAction === 'portal' ? <Loader2 size={16} className="animate-spin" /> : <ExternalLink size={16} />}
                <span>Manage Card / Cancel</span>
              </button>
            ) : !isPaid ? (
              <button
                type="button"
                className="billing-btn billing-btn-lime"
                disabled={busyAction !== null || !entitlement?.polar_configured}
                onClick={() => handlePolarCheckout(true)}
              >
                {busyAction === 'card_trial' ? <Loader2 size={16} className="animate-spin" /> : <CreditCard size={16} />}
                <span>Start 7-Day Free Trial</span>
              </button>
            ) : (
              <div className="billing-btn-muted">Converted to Active Paid Beta</div>
            )}
          </motion.div>

          {/* Card 2: Paid Beta Monthly / Early Upgrade */}
          <motion.div
            initial={{ opacity: 0, y: 14 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ delay: 0.12 }}
            className={`billing-plan-card ${isPaid ? 'billing-plan-card-paid' : ''}`}
          >
            <div className="billing-plan-top">
              <div className="billing-plan-meta">
                <span className="billing-plan-kicker">Commercial License</span>
                <span className="billing-plan-tag billing-plan-tag-emerald">
                  {isPaid ? 'Active Paid' : 'Instant Unlock'}
                </span>
              </div>

              <div>
                <h3 className="billing-plan-name">Beta Monthly</h3>
                <p className="billing-plan-sub">
                  Active paid subscription · Commercial server use permitted
                </p>
              </div>

              <div className="billing-price-row">
                <span className="billing-price-amount">${planPrice}</span>
                <span className="billing-price-unit">/ month · billed via Polar</span>
              </div>

              <ul className="billing-feature-list">
                <li className="billing-feature-item">
                  <CheckCircle2 size={17} color="#34d399" style={{ flexShrink: 0, marginTop: '2px' }} />
                  <span>
                    <strong>Commercial use of hosted servers permitted immediately</strong>
                  </span>
                </li>
                <li className="billing-feature-item">
                  <CheckCircle2 size={17} color="#34d399" style={{ flexShrink: 0, marginTop: '2px' }} />
                  <span>Skip or end your 7-day trial early with zero Product Key downtime</span>
                </li>
                <li className="billing-feature-item">
                  <CheckCircle2 size={17} color="#34d399" style={{ flexShrink: 0, marginTop: '2px' }} />
                  <span>Tax-compliant invoices &amp; self-service billing portal powered by Polar</span>
                </li>
              </ul>
            </div>

            {isPaid ? (
              <button
                type="button"
                className="billing-btn billing-btn-emerald"
                disabled={busyAction !== null}
                onClick={handleOpenPortal}
              >
                {busyAction === 'portal' ? <Loader2 size={16} className="animate-spin" /> : <ExternalLink size={16} />}
                <span>Manage Subscription &amp; Invoices</span>
              </button>
            ) : isCardTrial ? (
              confirmEarlyUpgrade ? (
                <div className="billing-confirm-box">
                  <p>
                    End your 7-day trial now and charge <strong>${planPrice}.00</strong> to your card on file immediately to unlock commercial use?
                  </p>
                  <div className="billing-confirm-actions">
                    <button
                      type="button"
                      className="billing-btn billing-btn-emerald"
                      style={{ padding: '0.65rem 1rem', fontSize: '0.78rem' }}
                      disabled={busyAction !== null}
                      onClick={handleUpgradeTrialEarly}
                    >
                      {busyAction === 'upgrade_early' ? 'Billing...' : `Confirm $${planPrice} Now`}
                    </button>
                    <button
                      type="button"
                      className="billing-mini-btn"
                      disabled={busyAction !== null}
                      onClick={() => setConfirmEarlyUpgrade(false)}
                    >
                      Cancel
                    </button>
                  </div>
                </div>
              ) : (
                <button
                  type="button"
                  className="billing-btn billing-btn-emerald"
                  disabled={busyAction !== null}
                  onClick={() => setConfirmEarlyUpgrade(true)}
                >
                  <Zap size={16} />
                  <span>End Trial &amp; Upgrade Now (${planPrice})</span>
                </button>
              )
            ) : (
              <button
                type="button"
                className="billing-btn billing-btn-outline"
                disabled={busyAction !== null || !entitlement?.polar_configured}
                onClick={() => handlePolarCheckout(false)}
              >
                {busyAction === 'upgrade_checkout' ? <Loader2 size={16} className="animate-spin" /> : <Zap size={16} />}
                <span>Subscribe Now (${planPrice}/mo · Skip Trial)</span>
              </button>
            )}
          </motion.div>
        </div>

        {/* Policy Footer */}
        <div className="billing-policy-card">
          <ShieldCheck size={18} color="#c0fd12" style={{ flexShrink: 0, marginTop: '2px' }} />
          <div>
            <strong>Commercial Usage Policy:</strong> The 7-day free trial is strictly for non-commercial evaluation. Commercial use of Nefertiti hosted servers is permitted only on an active paid Beta subscription. You may skip or end your trial early at any time to unlock commercial use immediately.
          </div>
        </div>
      </div>
    </div>
  );
};
