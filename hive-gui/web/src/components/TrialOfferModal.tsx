import React from 'react';
import { Cpu, ShieldCheck, Sparkles, X } from 'lucide-react';
import type { SystemResourceMetrics } from '../types/security';

interface Props {
  metrics: SystemResourceMetrics;
  onActivateTrial: () => void;
  onSnooze: () => void;
  onDismissForever: () => void;
}

export const TrialOfferModal: React.FC<Props> = ({
  metrics,
  onActivateTrial,
  onSnooze,
  onDismissForever,
}) => {
  const highCpu = metrics.cpu_percent >= metrics.threshold_percent;
  const highRam = metrics.ram_percent >= metrics.threshold_percent;
  const triggerLabel =
    highCpu && highRam
      ? `CPU ${metrics.cpu_percent.toFixed(1)}% & RAM ${metrics.ram_percent.toFixed(1)}%`
      : highCpu
      ? `CPU ${metrics.cpu_percent.toFixed(1)}%`
      : `RAM ${metrics.ram_percent.toFixed(1)}%`;

  return (
    <div
      style={{
        position: 'fixed',
        inset: 0,
        zIndex: 999,
        background: 'rgba(4, 6, 12, 0.78)',
        backdropFilter: 'blur(4px)',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        padding: '1.25rem',
      }}
    >
      <div
        className="card"
        style={{
          maxWidth: '520px',
          width: '100%',
          borderColor: 'rgba(192, 253, 18, 0.5)',
          background: '#0f1422',
          boxShadow: '0 24px 60px rgba(0, 0, 0, 0.65)',
          display: 'flex',
          flexDirection: 'column',
          gap: '0.9rem',
        }}
      >
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: '0.75rem' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.6rem' }}>
            <div
              style={{
                width: '36px',
                height: '36px',
                borderRadius: '0.7rem',
                background: 'rgba(251, 191, 36, 0.16)',
                border: '1px solid rgba(251, 191, 36, 0.45)',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
              }}
            >
              <Cpu size={19} color="#fbbf24" />
            </div>
            <div>
              <div style={{ fontWeight: 800, fontSize: '1.02rem', color: '#f8fafc' }}>
                High Local Load Detected ({triggerLabel})
              </div>
              <div style={{ fontSize: '0.78rem', color: '#fbbf24' }}>
                Try a Free 14-Day Paid Plan Trial — No Credit Card, No Personal Info
              </div>
            </div>
          </div>
          <button
            className="btn"
            style={{ padding: '0.3rem 0.45rem' }}
            onClick={onSnooze}
            aria-label="Close trial offer"
          >
            <X size={14} />
          </button>
        </div>

        <p style={{ margin: 0, fontSize: '0.84rem', lineHeight: 1.55, color: '#cbd5e1' }}>
          Your PC reached <strong>{triggerLabel}</strong> utilization running local workloads. You can
          offload heavy Hive Mind processing ephemerally to Nefertiti servers over our{' '}
          <strong>Post-Quantum ML-KEM-768 Encrypted Bridge</strong> for <strong>14 days free</strong>:
        </p>

        <div
          style={{
            padding: '0.75rem 0.9rem',
            borderRadius: '0.65rem',
            background: '#0a0e18',
            border: '1px solid rgba(52, 211, 153, 0.3)',
            fontSize: '0.79rem',
            color: '#a7f3d0',
            display: 'flex',
            flexDirection: 'column',
            gap: '0.35rem',
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.4rem' }}>
            <ShieldCheck size={14} color="#34d399" />
            <span><strong>Zero credit card &amp; zero personal info</strong> — authenticated only via a local Vault product key</span>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.4rem' }}>
            <ShieldCheck size={14} color="#34d399" />
            <span><strong>ML-KEM-768 Post-Quantum Encryption</strong> between your PC and Nefertiti servers</span>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.4rem' }}>
            <ShieldCheck size={14} color="#34d399" />
            <span><strong>Ephemeral execution</strong> — 100% of user data is purged immediately post-processing</span>
          </div>
        </div>

        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.5rem' }}>
          <button
            className="btn"
            style={{ fontSize: '0.76rem', color: '#94a3b8' }}
            onClick={onDismissForever}
          >
            Stay Offline (Don&apos;t Ask Again)
          </button>
          <div style={{ display: 'flex', gap: '0.45rem' }}>
            <button className="btn" onClick={onSnooze}>
              Remind Later
            </button>
            <button className="btn btn-lime" onClick={onActivateTrial}>
              <Sparkles size={14} />
              <span>Start Free 14-Day Trial</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
