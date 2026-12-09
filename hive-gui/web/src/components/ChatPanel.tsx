import React, { useEffect, useRef, useState } from 'react';
import {
  CheckCircle2,
  KeyRound,
  Kanban,
  MessageSquare,
  Send,
  Sparkles,
  Trash2,
} from 'lucide-react';
import { isTauriRuntime, SecurityBridge } from '../services/tauri';
import type {
  AppSettings,
  AppTab,
  ChatMessage,
  GoalConfirmationRequest,
  HiveConnectionStatus,
} from '../types/security';

interface Props {
  settings: AppSettings;
  hiveStatus: HiveConnectionStatus;
  onGoalCommitted: (count: number) => void;
  onNavigate: (tab: AppTab) => void;
}

export const ChatPanel: React.FC<Props> = ({
  settings,
  hiveStatus,
  onGoalCommitted,
  onNavigate,
}) => {
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [input, setInput] = useState('');
  const [sending, setSending] = useState(false);
  const [committingId, setCommittingId] = useState<string | null>(null);
  const [committedGoals, setCommittedGoals] = useState<Record<string, number>>({});
  const [error, setError] = useState<string | null>(null);
  const endRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    SecurityBridge.chatGetHistory()
      .then(setMessages)
      .catch(() => {});
  }, []);

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [messages.length]);

  const send = async (forceHiveGoal: boolean) => {
    const text = input.trim();
    if (!text || sending) return;
    setSending(true);
    setError(null);
    setInput('');
    try {
      if (!isTauriRuntime()) {
        throw new Error('Launch via the native Nefertiti Hive GUI binary to chat.');
      }
      await SecurityBridge.chatSendMessage(text, forceHiveGoal);
      const updated = await SecurityBridge.chatGetHistory();
      setMessages(updated);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
      setInput(text);
    } finally {
      setSending(false);
    }
  };

  const handleConfirmGoal = async (proposal: GoalConfirmationRequest) => {
    setCommittingId(proposal.goal_id);
    setError(null);
    try {
      const cards = await SecurityBridge.kanbanCommitGoal(proposal);
      setCommittedGoals((prev) => ({ ...prev, [proposal.goal_id]: cards.length }));
      onGoalCommitted(cards.length);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setCommittingId(null);
    }
  };

  const handleClear = async () => {
    if (isTauriRuntime()) {
      await SecurityBridge.chatClearHistory();
    }
    setMessages([]);
  };

  const isPaid = hiveStatus.connected && hiveStatus.paid_plan_enabled && !hiveStatus.local_only_mode;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '0.85rem', height: 'calc(100vh - 3.2rem)' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.75rem' }}>
        <div>
          <h1 style={{ margin: 0, fontSize: '1.35rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <MessageSquare size={21} color="#c0fd12" />
            <span>Nefertiti Chat &amp; Goal Router</span>
            <span
              className="pill"
              style={{
                background: isPaid ? 'rgba(56,189,248,0.16)' : 'rgba(52,211,153,0.16)',
                border: `1px solid ${isPaid ? 'rgba(56,189,248,0.45)' : 'rgba(52,211,153,0.45)'}`,
                color: isPaid ? '#38bdf8' : '#6ee7b7',
              }}
            >
              {isPaid
                ? `● PAID NO-LOGS API (${settings.hosted_llm_model})`
                : `● OFFLINE LOCAL LLM (${settings.local_llm_model})`}
            </span>
          </h1>
          <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.82rem' }}>
            {isPaid
              ? 'Routing chat to Hosted No-Logs LLM API · Multi-step goals decompose into your local Routa Kanban Backlog'
              : `100% offline default (${settings.local_llm_url}) · Multi-step goals trigger Queen Goal Confirmation -> Local Vault -> Routa Kanban`}
          </p>
        </div>

        <button className="btn" onClick={handleClear} disabled={messages.length === 0}>
          <Trash2 size={14} />
          <span>Clear Chat</span>
        </button>
      </div>

      {error && (
        <div
          style={{
            padding: '0.65rem 0.9rem',
            borderRadius: '0.65rem',
            background: 'rgba(239,68,68,0.14)',
            border: '1px solid rgba(239,68,68,0.4)',
            color: '#fca5a5',
            fontSize: '0.82rem',
          }}
        >
          {error}
        </div>
      )}

      {/* Conversation History */}
      <div
        className="card packet-scroll"
        style={{
          flex: 1,
          display: 'flex',
          flexDirection: 'column',
          gap: '0.85rem',
          padding: '1rem',
          background: '#0a0e18',
        }}
      >
        {messages.length === 0 ? (
          <div style={{ margin: 'auto', textAlign: 'center', maxWidth: '520px', color: '#94a3b8' }}>
            <Sparkles size={28} color="#c0fd12" style={{ marginBottom: '0.5rem' }} />
            <div style={{ fontWeight: 700, fontSize: '1rem', color: '#f8fafc', marginBottom: '0.35rem' }}>
              Offline-First AI Chat &amp; Hive Goal Planner
            </div>
            <p style={{ fontSize: '0.84rem', lineHeight: 1.5, margin: 0 }}>
              Ask everyday questions directly against your local LLM, or describe a multi-step goal
              (or click <strong>Plan as Hive Goal</strong>) to confirm steps with Queen, verify
              credentials in your Local Vault, and create cards on your local Routa Kanban board.
            </p>
          </div>
        ) : (
          messages.map((m) => {
            const isUser = m.role === 'user';
            const proposal = m.goal_proposal;
            const committedCount = proposal ? committedGoals[proposal.goal_id] : undefined;

            return (
              <div
                key={m.id}
                style={{
                  alignSelf: isUser ? 'flex-end' : 'flex-start',
                  maxWidth: '84%',
                  padding: '0.8rem 1rem',
                  borderRadius: '0.85rem',
                  background: isUser ? 'rgba(192,253,18,0.12)' : '#121826',
                  border: `1px solid ${isUser ? 'rgba(192,253,18,0.35)' : 'rgba(148,163,184,0.18)'}`,
                }}
              >
                <div
                  style={{
                    display: 'flex',
                    justifyContent: 'space-between',
                    gap: '1rem',
                    fontSize: '0.72rem',
                    color: '#94a3b8',
                    marginBottom: '0.35rem',
                  }}
                >
                  <strong style={{ color: isUser ? '#c0fd12' : '#38bdf8' }}>
                    {isUser ? 'You' : 'NefertitiAI'}
                  </strong>
                  <span>{new Date(m.timestamp).toLocaleTimeString()}</span>
                </div>

                <div style={{ whiteSpace: 'pre-wrap', fontSize: '0.86rem', lineHeight: 1.52, color: '#f1f5f9' }}>
                  {m.content}
                </div>

                {/* Queen Goal Confirmation Card */}
                {proposal && (
                  <div
                    style={{
                      marginTop: '0.8rem',
                      padding: '0.85rem',
                      borderRadius: '0.7rem',
                      background: '#0b101b',
                      border: '1px solid rgba(168,85,247,0.42)',
                    }}
                  >
                    <div style={{ fontWeight: 700, fontSize: '0.84rem', color: '#d8b4fe', marginBottom: '0.45rem' }}>
                      Queen Goal Confirmation — Proposed Routa Backlog Cards
                    </div>

                    <ol style={{ margin: '0 0 0.65rem 1.2rem', padding: 0, fontSize: '0.8rem', color: '#cbd5e1', display: 'flex', flexDirection: 'column', gap: '0.35rem' }}>
                      {proposal.suggested_steps.map((step, i) => (
                        <li key={i}>
                          <strong>{step.title}</strong>
                          <div style={{ color: '#94a3b8', fontSize: '0.76rem' }}>{step.description}</div>
                        </li>
                      ))}
                    </ol>

                    {proposal.required_credentials.length > 0 && (
                      <div
                        style={{
                          display: 'flex',
                          alignItems: 'center',
                          justifyContent: 'space-between',
                          gap: '0.5rem',
                          flexWrap: 'wrap',
                          padding: '0.5rem 0.65rem',
                          borderRadius: '0.5rem',
                          background: 'rgba(251,191,36,0.1)',
                          border: '1px solid rgba(251,191,36,0.35)',
                          fontSize: '0.76rem',
                          color: '#fde68a',
                          marginBottom: '0.65rem',
                        }}
                      >
                        <span>
                          Credentials needed: <strong>{proposal.required_credentials.join(', ')}</strong>
                        </span>
                        <button
                          className="btn"
                          style={{ padding: '0.28rem 0.6rem', fontSize: '0.73rem' }}
                          onClick={() => onNavigate('vault')}
                        >
                          <KeyRound size={12} />
                          <span>Open Local Vault</span>
                        </button>
                      </div>
                    )}

                    {committedCount !== undefined ? (
                      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '0.5rem', flexWrap: 'wrap' }}>
                        <span style={{ color: '#6ee7b7', fontSize: '0.8rem', display: 'flex', alignItems: 'center', gap: '0.35rem' }}>
                          <CheckCircle2 size={15} />
                          Added {committedCount} cards to local Routa Kanban Backlog.
                        </span>
                        <button className="btn btn-lime" style={{ padding: '0.35rem 0.7rem', fontSize: '0.76rem' }} onClick={() => onNavigate('kanban')}>
                          <Kanban size={13} />
                          <span>View Kanban Board</span>
                        </button>
                      </div>
                    ) : (
                      <button
                        className="btn btn-lime"
                        disabled={committingId === proposal.goal_id}
                        onClick={() => handleConfirmGoal(proposal)}
                      >
                        <Kanban size={14} />
                        <span>
                          {committingId === proposal.goal_id
                            ? 'Creating Routa Backlog Cards...'
                            : 'Confirm Goal & Add to Kanban Backlog'}
                        </span>
                      </button>
                    )}
                  </div>
                )}
              </div>
            );
          })
        )}
        <div ref={endRef} />
      </div>

      {/* Input Composer */}
      <div className="card" style={{ padding: '0.75rem', display: 'flex', gap: '0.55rem', alignItems: 'center', flexWrap: 'wrap' }}>
        <input
          type="text"
          value={input}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault();
              send(false);
            }
          }}
          placeholder="Ask Nefertiti locally, or type a multi-step goal to delegate to Routa Kanban..."
          style={{ flex: '1 1 320px' }}
          disabled={sending}
        />
        <button className="btn" onClick={() => send(true)} disabled={sending || !input.trim()} title="Decompose into Queen Goal Confirmation & Routa Kanban cards">
          <Sparkles size={14} color="#c0fd12" />
          <span>Plan as Hive Goal</span>
        </button>
        <button className="btn btn-lime" onClick={() => send(false)} disabled={sending || !input.trim()}>
          <Send size={14} />
          <span>{sending ? 'Thinking...' : 'Send'}</span>
        </button>
      </div>
    </div>
  );
};
