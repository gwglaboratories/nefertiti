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
import { SafeMarkdown } from './SafeMarkdown';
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
    let active = true;
    let unlisten: (() => void) | null = null;

    const refreshHistory = () => {
      SecurityBridge.chatGetHistory()
        .then((hist) => {
          if (active) setMessages(hist);
        })
        .catch(() => {});
    };

    refreshHistory();

    SecurityBridge.onCloudJobUpdated((upd) => {
      if (active && upd.is_final_job_result) refreshHistory();
    })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    try {
      endRef.current?.scrollIntoView({ behavior: 'smooth' });
    } catch {
      endRef.current?.scrollIntoView();
    }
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
      const reply = await SecurityBridge.chatSendMessage(text, forceHiveGoal);
      const updated = await SecurityBridge.chatGetHistory();
      setMessages(updated);
      if (reply.message.route === 'cloud_goal_auto_started') {
        onGoalCommitted(1);
      }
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
      const updated = await SecurityBridge.chatGetHistory();
      setMessages(updated);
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
            <span>Chat</span>
            <span
              className="pill"
              style={{
                background: isPaid ? 'rgba(56,189,248,0.16)' : 'rgba(52,211,153,0.16)',
                border: `1px solid ${isPaid ? 'rgba(56,189,248,0.45)' : 'rgba(52,211,153,0.45)'}`,
                color: isPaid ? '#38bdf8' : '#6ee7b7',
              }}
            >
              {isPaid
                ? '● PRIVATE CLOUD AI'
                : `● OFFLINE AI (${settings.local_llm_model})`}
            </span>
          </h1>
          <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.82rem' }}>
            {isPaid
              ? 'Encrypted private cloud AI — your messages are deleted right after answering'
              : 'Runs privately on your computer with zero internet connection'}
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
              Private AI Chat &amp; Task Planner
            </div>
            <p style={{ fontSize: '0.84rem', lineHeight: 1.5, margin: 0 }}>
              Ask everyday questions directly, or describe a larger project (or click{' '}
              <strong>Plan as Tasks</strong>) to break it down into clear steps on your Task Board.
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
                  <strong style={{ color: isUser ? '#c0fd12' : '#38bdf8', display: 'flex', alignItems: 'center', gap: '0.45rem' }}>
                    <span>{isUser ? 'You' : 'NefertitiAI'}</span>
                    {(m.route === 'cloud_final_result' || m.route === 'cloud_task_result') && (
                      <span
                        className="pill"
                        style={{
                          fontSize: '0.64rem',
                          background: 'rgba(52,211,153,0.16)',
                          border: '1px solid rgba(52,211,153,0.4)',
                          color: '#6ee7b7',
                        }}
                      >
                        Final Result
                      </span>
                    )}
                    {m.route === 'cloud_goal_auto_started' && (
                      <span
                        className="pill"
                        style={{
                          fontSize: '0.64rem',
                          background: 'rgba(56,189,248,0.16)',
                          border: '1px solid rgba(56,189,248,0.42)',
                          color: '#38bdf8',
                        }}
                      >
                        Auto-Running in Cloud
                      </span>
                    )}
                    {m.route === 'cloud_task_error' && (
                      <span
                        className="pill"
                        style={{
                          fontSize: '0.64rem',
                          background: 'rgba(251,191,36,0.16)',
                          border: '1px solid rgba(251,191,36,0.4)',
                          color: '#fde68a',
                        }}
                      >
                        Cloud Task Update
                      </span>
                    )}
                  </strong>
                  <span>{new Date(m.timestamp).toLocaleTimeString()}</span>
                </div>

                {isUser ? (
                  <div style={{ whiteSpace: 'pre-wrap', fontSize: '0.86rem', lineHeight: 1.52, color: '#f1f5f9' }}>
                    {m.content}
                  </div>
                ) : (
                  <>
                    <SafeMarkdown content={m.content} />
                    {m.route === 'cloud_goal_auto_started' && (
                      <div style={{ marginTop: '0.65rem', display: 'flex', gap: '0.5rem', flexWrap: 'wrap' }}>
                        <button
                          className="btn btn-lime"
                          style={{ padding: '0.32rem 0.68rem', fontSize: '0.75rem' }}
                          onClick={() => onNavigate('kanban')}
                        >
                          <Kanban size={13} />
                          <span>Track Progress on Task Board</span>
                        </button>
                      </div>
                    )}
                  </>
                )}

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
                      Confirm Your Task Plan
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
                          <span>Open Password Vault</span>
                        </button>
                      </div>
                    )}

                    {committedCount !== undefined ? (
                      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '0.5rem', flexWrap: 'wrap' }}>
                        <span style={{ color: '#6ee7b7', fontSize: '0.8rem', display: 'flex', alignItems: 'center', gap: '0.35rem' }}>
                          <CheckCircle2 size={15} />
                          Added {committedCount} tasks to your Task Board.
                        </span>
                        <button className="btn btn-lime" style={{ padding: '0.35rem 0.7rem', fontSize: '0.76rem' }} onClick={() => onNavigate('kanban')}>
                          <Kanban size={13} />
                          <span>Open Task Board</span>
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
                            ? isPaid
                              ? 'Adding & Starting in Cloud...'
                              : 'Adding Tasks...'
                            : isPaid
                              ? 'Add Steps & Run in Cloud'
                              : 'Add Steps to Task Board'}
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
          placeholder="Type a message, or describe a project to turn into tasks..."
          style={{ flex: '1 1 320px' }}
          disabled={sending}
        />
        <button
          className="btn"
          onClick={() => send(true)}
          disabled={sending || !input.trim()}
          title={
            isPaid
              ? 'Break this request into tasks and automatically run them in Nefertiti Cloud'
              : 'Break this request into tasks on your Task Board'
          }
        >
          <Sparkles size={14} color="#c0fd12" />
          <span>{isPaid ? 'Plan & Run in Cloud' : 'Plan as Tasks'}</span>
        </button>
        <button className="btn btn-lime" onClick={() => send(false)} disabled={sending || !input.trim()}>
          <Send size={14} />
          <span>{sending ? 'Thinking...' : 'Send'}</span>
        </button>
      </div>
    </div>
  );
};
