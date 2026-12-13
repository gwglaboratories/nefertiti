import { useEffect, useState } from 'react';
import { motion } from 'framer-motion';
import type { Message, AgentRole } from '../types/hive.types';
import { Bot, Search, User, ShieldCheck, Zap, ChevronDown, Check, Tag, RefreshCw } from 'lucide-react';
import { MlkemService } from '../services/mlkem.service';
import { sanitizeExternalUrl } from '../utils/security';
import { ResearchMarkdown } from './ResearchMarkdown';

interface Props {
  message: Message;
  userPrompt?: string;
  onConfirm?: () => void;
}

const sanitizeUrl = (url: string | undefined) => sanitizeExternalUrl(url, true);

export function MessageBubble({ message, userPrompt, onConfirm }: Props) {
  const isUser = message.role === 'user';
  const currentTier = (message.tier || 'T1').trim().toUpperCase();
  const [selectedTier, setSelectedTier] = useState<string>(currentTier);
  const [feedbackStatus, setFeedbackStatus] = useState<'idle' | 'submitting' | 'confirmed' | 'corrected'>('idle');

  useEffect(() => {
    if (feedbackStatus === 'idle') {
      setSelectedTier(currentTier);
    }
  }, [currentTier, feedbackStatus]);

  const getIcon = (role: AgentRole) => {
    switch (role) {
      case 'user': return <User size={16} />;
      case 'assistant': return <Bot size={16} />;
      case 'research': return <Search size={16} />;
      case 'pending': return <Zap size={16} className="animate-pulse" />;
      default: return <ShieldCheck size={16} />;
    }
  };

  const submitTierClassification = async (chosenTier: string, forcedRating?: number) => {
    const isCorrection = chosenTier !== currentTier;
    const rating = forcedRating !== undefined ? forcedRating : (isCorrection ? -1 : 1);
    setFeedbackStatus('submitting');
    setSelectedTier(chosenTier);

    try {
      const targetPrompt = userPrompt || message.originalContent || message.content.slice(0, 150);
      const feedbackPayload = {
        query: targetPrompt,
        predicted_tier: currentTier,
        confidence: 0.85,
        rating: rating,
        corrected_tier: chosenTier,
        feedback_notes: isCorrection
          ? `User reclassified tier from ${currentTier} to ${chosenTier}`
          : `User confirmed ${currentTier} classification`
      };

      // Submit via Post-Quantum ML-KEM Encrypted Exchange
      try {
        await MlkemService.sendEncryptedApiRequest('/api/laya/feedback', feedbackPayload);
      } catch (mlkemErr) {
        console.warn('ML-KEM API request failed, attempting ML-KEM WebSocket fallback:', mlkemErr);
        await MlkemService.sendEncryptedWsVaultSync({
          event: 'laya_feedback',
          ...feedbackPayload
        });
      }

      setFeedbackStatus(isCorrection ? 'corrected' : 'confirmed');
    } catch (err) {
      console.warn('Tier classification feedback error:', err);
      setFeedbackStatus('idle');
    }
  };

  const containerVariants = {
    hidden: { opacity: 0, y: 10, scale: 0.98 },
    visible: { opacity: 1, y: 0, scale: 1 },
  };

  return (
    <motion.div
      initial="hidden"
      animate="visible"
      variants={containerVariants}
      className={`flex w-full mb-6 ${isUser ? 'justify-end' : 'justify-start'}`}
      style={{ display: 'flex', width: '100%', minWidth: 0, maxWidth: '100%', marginBottom: '1.25rem', justifyContent: isUser ? 'flex-end' : 'flex-start' }}
    >
      <div 
        className={`glass message-bubble-card ${isUser ? 'message-bubble-user rounded-tr-none' : 'message-bubble-assistant rounded-tl-none'}`}
        style={{ 
          minWidth: 0,
          position: 'relative',
          borderTopRightRadius: isUser ? '0' : '1.25rem',
          borderTopLeftRadius: isUser ? '1.25rem' : '0',
          border: isUser ? '1px solid var(--gold)' : '1px solid var(--border)',
          backgroundColor: isUser ? 'var(--gold-muted)' : 'var(--surface)',
        }}
      >
        {/* Tier / Role Header */}
        <div className="flex items-center gap-2 mb-2 text-[10px] font-semibold tracking-widest uppercase opacity-60"
             style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', marginBottom: '0.5rem', fontSize: '10px', fontWeight: 600, letterSpacing: '0.1em', textTransform: 'uppercase', opacity: 0.6 }}>
          {getIcon(message.role)}
          <span>{message.tier || message.role}</span>
          {message.researchId && <span className="text-[8px] opacity-40">#{message.researchId.slice(0,6)}</span>}
        </div>

        {/* Content */}
        <div 
          className="text-sm leading-relaxed prose prose-invert selection:bg-gold-muted selection:text-gold-dark"
          style={{ fontSize: '0.9rem', lineHeight: '1.6', color: '#f8fafc', maxWidth: '100%', minWidth: 0 }}
        >
          <ResearchMarkdown content={message.content} scopeId={message.id} />
        </div>

        {/* Artifacts (e.g. ZIP files) */}
        {message.artifacts && message.artifacts.length > 0 && (
          <div className="mt-4 flex flex-wrap gap-3" style={{ marginTop: '1rem', display: 'flex', flexWrap: 'wrap', gap: '0.75rem' }}>
            {message.artifacts.map((art, idx) => (
              <a
                key={idx}
                href={sanitizeUrl(art.url)}
                target="_blank"
                rel="noopener noreferrer"
                download={art.name}
                className="flex items-center gap-2 px-3 py-2 bg-gold/10 hover:bg-gold/20 border border-gold/30 rounded-lg text-xs font-medium text-gold transition-colors no-underline"
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: '0.5rem',
                  padding: '0.5rem 0.75rem',
                  backgroundColor: 'rgba(212, 175, 55, 0.1)',
                  border: '1px solid rgba(212, 175, 55, 0.3)',
                  borderRadius: '0.5rem',
                  fontSize: '0.75rem',
                  fontWeight: 500,
                  color: 'var(--gold)',
                  textDecoration: 'none',
                  transition: 'background-color 0.2s'
                }}
              >
                <Zap size={14} />
                <span>Download {art.name}</span>
              </a>
            ))}
          </div>
        )}

        {message.isConfirmation && (
          <div className="mt-4 flex gap-3" style={{ marginTop: '1rem', display: 'flex', gap: '0.75rem' }}>
            <button
              onClick={onConfirm}
              className="px-4 py-2 bg-gold-dark text-white rounded-lg text-sm font-semibold hover:shadow-lg hover:scale-105 transition-all border-none cursor-pointer"
              style={{
                padding: '0.5rem 1rem',
                backgroundColor: 'var(--gold-dark)',
                color: '#fff',
                borderRadius: '0.5rem',
                fontSize: '0.875rem',
                fontWeight: 600,
                border: 'none',
                cursor: 'pointer',
                boxShadow: '0 4px 6px -1px rgba(153, 101, 21, 0.2)'
              }}
            >
              Proceed
            </button>
          </div>
        )}

        {/* Tier Classification & Training Feedback Dropdown */}
        {!isUser && message.role !== 'pending' && (
          <div 
            style={{
              marginTop: '0.75rem',
              paddingTop: '0.5rem',
              borderTop: '1px solid rgba(255, 255, 255, 0.08)',
              display: 'flex',
              flexWrap: 'wrap',
              alignItems: 'center',
              justifyContent: 'space-between',
              gap: '0.5rem',
              fontSize: '0.75rem'
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', flexWrap: 'wrap' }}>
              <span style={{ opacity: 0.65, fontSize: '0.72rem', display: 'flex', alignItems: 'center', gap: '0.3rem', color: '#94a3b8' }}>
                <Tag size={12} style={{ color: 'var(--neon, #c0fd12)' }} />
                <span>Tier:</span>
              </span>

              {/* Tier Selection Dropdown */}
              <div style={{ position: 'relative', display: 'inline-flex', alignItems: 'center', maxWidth: '100%' }}>
                <select
                  value={selectedTier}
                  onChange={(e) => submitTierClassification(e.target.value)}
                  disabled={feedbackStatus === 'submitting'}
                  title="Verify or correct the Tier classification to train the model"
                  style={{
                    appearance: 'none',
                    WebkitAppearance: 'none',
                    MozAppearance: 'none',
                    maxWidth: '100%',
                    background: 'rgba(18, 20, 29, 0.95)',
                    border: '1px solid ' + (
                      feedbackStatus === 'corrected' 
                        ? 'rgba(192, 253, 18, 0.6)' 
                        : feedbackStatus === 'confirmed'
                          ? 'rgba(34, 197, 94, 0.5)'
                          : 'rgba(255, 255, 255, 0.18)'
                    ),
                    color: '#f8fafc',
                    padding: '0.22rem 1.6rem 0.22rem 0.55rem',
                    borderRadius: '0.375rem',
                    fontSize: '0.72rem',
                    fontWeight: 600,
                    cursor: feedbackStatus === 'submitting' ? 'wait' : 'pointer',
                    outline: 'none',
                    transition: 'all 0.2s',
                    boxShadow: feedbackStatus === 'corrected' ? '0 0 8px rgba(192, 253, 18, 0.2)' : 'none'
                  }}
                >
                  {[
                    { id: 'T0', label: 'T0 • Greeting / Pleasantry' },
                    { id: 'T1', label: 'T1 • Quick Chat' },
                    { id: 'T1.5', label: 'T1.5 • Clarification' },
                    { id: 'T2', label: 'T2 • Concise Fact / Summary' },
                    { id: 'T2.5', label: 'T2.5 • Deep Research' },
                    { id: 'T3', label: 'T3 • Multi-Agent / Code Task' }
                  ].map((t) => (
                    <option key={t.id} value={t.id} style={{ background: '#12141d', color: '#f8fafc' }}>
                      {t.id === currentTier ? `${t.label} (Current)` : t.label}
                    </option>
                  ))}
                </select>
                <ChevronDown 
                  size={12} 
                  style={{ 
                    position: 'absolute', 
                    right: '0.45rem', 
                    pointerEvents: 'none', 
                    color: feedbackStatus === 'corrected' ? 'var(--neon, #c0fd12)' : '#94a3b8' 
                  }} 
                />
              </div>

              {/* Confirm Current Classification button (when not yet confirmed/corrected) */}
              {feedbackStatus === 'idle' && (
                <button
                  onClick={() => submitTierClassification(currentTier, 1)}
                  title="Confirm that the predicted tier classification is correct"
                  style={{
                    background: 'rgba(255, 255, 255, 0.05)',
                    border: '1px solid rgba(255, 255, 255, 0.15)',
                    color: '#94a3b8',
                    borderRadius: '0.375rem',
                    padding: '0.2rem 0.5rem',
                    cursor: 'pointer',
                    display: 'flex',
                    alignItems: 'center',
                    gap: '0.25rem',
                    fontSize: '0.7rem',
                    transition: 'all 0.2s'
                  }}
                  onMouseEnter={(e) => {
                    e.currentTarget.style.color = '#4ade80';
                    e.currentTarget.style.borderColor = 'rgba(34, 197, 94, 0.4)';
                    e.currentTarget.style.backgroundColor = 'rgba(34, 197, 94, 0.1)';
                  }}
                  onMouseLeave={(e) => {
                    e.currentTarget.style.color = '#94a3b8';
                    e.currentTarget.style.borderColor = 'rgba(255, 255, 255, 0.15)';
                    e.currentTarget.style.backgroundColor = 'rgba(255, 255, 255, 0.05)';
                  }}
                >
                  <Check size={11} />
                  <span>Confirm Tier</span>
                </button>
              )}

              {/* Feedback Status Badges */}
              {feedbackStatus === 'submitting' && (
                <span style={{ fontSize: '0.7rem', color: '#94a3b8', opacity: 0.8, display: 'flex', alignItems: 'center', gap: '0.25rem' }}>
                  <RefreshCw size={11} className="animate-spin" /> Saving...
                </span>
              )}

              {feedbackStatus === 'confirmed' && (
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: '0.25rem', fontSize: '0.7rem', color: '#4ade80', fontWeight: 500 }}>
                  <Check size={12} /> Confirmed as {currentTier}
                </span>
              )}

              {feedbackStatus === 'corrected' && (
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: '0.25rem', fontSize: '0.7rem', color: 'var(--neon, #c0fd12)', fontWeight: 500 }}>
                  <Check size={12} /> Reclassified to {selectedTier} (Logged for training)
                </span>
              )}
            </div>
          </div>
        )}
      </div>
    </motion.div>
  );
}

