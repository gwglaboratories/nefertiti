import React, { useCallback, useEffect, useState } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import {
  ArrowLeft,
  ArrowRight,
  CloudUpload,
  FileText,
  Kanban,
  Loader2,
  Plus,
  RefreshCw,
  Trash2,
  X,
} from 'lucide-react';
import { isTauriRuntime, SecurityBridge } from '../services/tauri';
import type {
  AppTab,
  HiveConnectionStatus,
  KanbanBoardSnapshot,
  KanbanCard,
} from '../types/security';

interface Props {
  hiveStatus: HiveConnectionStatus;
  onNavigate: (tab: AppTab) => void;
}

export const KanbanPanel: React.FC<Props> = ({ hiveStatus, onNavigate }) => {
  const [board, setBoard] = useState<KanbanBoardSnapshot | null>(null);
  const [viewMode, setViewMode] = useState<'native' | 'routa_ui'>('native');
  const [loading, setLoading] = useState(false);
  const [dispatching, setDispatching] = useState(false);
  const [newTitle, setNewTitle] = useState('');
  const [newDesc, setNewDesc] = useState('');
  const [newCol, setNewCol] = useState('backlog');
  const [notice, setNotice] = useState<string | null>(null);
  const [noticeHasFinalChat, setNoticeHasFinalChat] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [viewingCard, setViewingCard] = useState<KanbanCard | null>(null);

  const loadBoard = useCallback(async (alsoPollCloud = false) => {
    if (!isTauriRuntime()) return;
    setLoading(true);
    try {
      if (alsoPollCloud) {
        const updates = await SecurityBridge.kanbanPollCloudJobs().catch(() => []);
        const finalDone = updates.find((u) => u.status === 'completed' && u.is_final_job_result);
        const stepDone = updates.find((u) => u.status === 'completed' && !u.is_final_job_result);
        if (finalDone) {
          setNotice(
            `All tasks completed for "${finalDone.card_title}" — final results posted to Chat${finalDone.email_sent ? ' and emailed' : ''}.`
          );
          setNoticeHasFinalChat(true);
        } else if (stepDone) {
          setNotice(
            `Step completed: "${stepDone.card_title}" (moved to Done). Final results will post to Chat once all tasks finish.`
          );
          setNoticeHasFinalChat(false);
        }
      }
      const snap = await SecurityBridge.kanbanGetBoard();
      setBoard(snap);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    loadBoard(true);
  }, [loadBoard]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    SecurityBridge.onCloudJobUpdated((upd) => {
      if (!active) return;
      if (upd.status === 'completed') {
        if (upd.is_final_job_result) {
          setNotice(
            `All tasks completed for "${upd.card_title}" — final results posted to Chat${upd.email_sent ? ' and emailed' : ''}.`
          );
          setNoticeHasFinalChat(true);
        } else {
          setNotice(
            `Step completed: "${upd.card_title}" (moved to Done). Final results will post to Chat once all tasks finish.`
          );
          setNoticeHasFinalChat(false);
        }
      } else if (upd.status === 'failed' || upd.status === 'paused') {
        setError(`Cloud task needs attention ("${upd.card_title}"): ${upd.error ?? 'Stopped before completion.'}`);
      }
      loadBoard(false);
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
  }, [loadBoard]);

  const handleCreateCard = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!newTitle.trim()) return;
    setError(null);
    try {
      await SecurityBridge.kanbanCreateCard(newTitle.trim(), newDesc.trim(), newCol, ['desktop']);
      setNewTitle('');
      setNewDesc('');
      await loadBoard();
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleMove = async (card: KanbanCard, delta: number) => {
    if (!board) return;
    const cols = board.columns;
    const idx = cols.findIndex((c) => c.id === card.column_id);
    const nextIdx = idx + delta;
    if (idx < 0 || nextIdx < 0 || nextIdx >= cols.length) return;
    setError(null);
    try {
      await SecurityBridge.kanbanMoveCard(card.id, cols[nextIdx].id);
      await loadBoard();
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDelete = async (cardId: string) => {
    setError(null);
    try {
      await SecurityBridge.kanbanDeleteCard(cardId);
      await loadBoard();
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDelegateNextFifo = async () => {
    setDispatching(true);
    setError(null);
    setNotice(null);
    try {
      const res = await SecurityBridge.kanbanDelegateNextBacklogFifo();
      setNotice(
        `${res.summary}${res.fifo_job_id ? ` (Job ${res.fifo_job_id})` : ''}`
      );
      await loadBoard();
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setDispatching(false);
    }
  };

  const columns = board?.columns ?? [
    { id: 'backlog', name: 'Backlog', position: 0 },
    { id: 'todo', name: 'To Do', position: 1 },
    { id: 'dev', name: 'In Progress', position: 2 },
    { id: 'review', name: 'Review', position: 3 },
    { id: 'done', name: 'Done', position: 4 },
  ];
  const cards = board?.cards ?? [];
  const backlogCards = cards
    .filter((c) => c.column_id.toLowerCase() === 'backlog')
    .sort((a, b) => a.created_at.localeCompare(b.created_at));
  const nextFifoCard = backlogCards[0] ?? null;

  const isPaid = hiveStatus.connected && hiveStatus.paid_plan_enabled && !hiveStatus.local_only_mode;
  const routaMode = board?.status.mode ?? 'local_offline_store';
  const routaLive = routaMode === 'routa_sidecar' || routaMode === 'routa_existing';

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '0.9rem' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.75rem' }}>
        <div>
          <h1 style={{ margin: 0, fontSize: '1.35rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <Kanban size={21} color="#c0fd12" />
            <span>Task Board</span>
            <span
              className="pill"
              style={{
                background: routaLive ? 'rgba(52,211,153,0.16)' : 'rgba(148,163,184,0.16)',
                border: `1px solid ${routaLive ? 'rgba(52,211,153,0.45)' : 'rgba(148,163,184,0.35)'}`,
                color: routaLive ? '#6ee7b7' : '#cbd5e1',
              }}
            >
              {routaLive ? '● TASK ENGINE READY' : '● OFFLINE MODE'}
            </span>
          </h1>
          <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.82rem' }}>
            Organize your tasks privately on this computer · With a Cloud Plan, send your next Backlog task to run in Nefertiti Cloud
          </p>
        </div>

        <div style={{ display: 'flex', gap: '0.45rem', flexWrap: 'wrap' }}>
          {routaLive && (
            <button
              className={`btn ${viewMode === 'routa_ui' ? 'btn-lime' : ''}`}
              onClick={() => setViewMode((v) => (v === 'native' ? 'routa_ui' : 'native'))}
            >
              <span>{viewMode === 'routa_ui' ? 'Simple Board View' : 'Advanced Board View'}</span>
            </button>
          )}
          <button className="btn" onClick={() => loadBoard(true)} disabled={loading}>
            <RefreshCw size={14} />
            <span>Refresh</span>
          </button>
        </div>
      </div>

      {/* Cloud Task Queue Bar */}
      <div
        className="card"
        style={{
          padding: '0.8rem 1rem',
          borderColor: isPaid ? 'rgba(56,189,248,0.42)' : 'rgba(148,163,184,0.2)',
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: '0.75rem',
        }}
      >
        <div style={{ fontSize: '0.82rem' }}>
          <div style={{ fontWeight: 700, color: isPaid ? '#38bdf8' : '#f8fafc' }}>
            Cloud Task Runner
          </div>
          <div style={{ color: '#94a3b8', marginTop: '0.15rem' }}>
            {nextFifoCard
              ? `Next up in Backlog: "${nextFifoCard.title}" (${backlogCards.length} waiting)`
              : 'Your Backlog is empty — add a task below or plan one in Chat.'}
            {isPaid
              ? ` · Cloud features ${hiveStatus.mcp_connected ? 'ready' : 'connecting'}`
              : ' · Offline Mode active'}
          </div>
        </div>

        {isPaid ? (
          <button
            className="btn btn-lime"
            disabled={!nextFifoCard || dispatching}
            onClick={handleDelegateNextFifo}
          >
            <CloudUpload size={14} />
            <span>{dispatching ? 'Sending to Cloud...' : 'Run Next Task in Cloud'}</span>
          </button>
        ) : (
          <button className="btn" onClick={() => onNavigate('hive')}>
            <CloudUpload size={14} />
            <span>Connect Cloud Plan</span>
          </button>
        )}
      </div>

      {error && (
        <div style={{ padding: '0.6rem 0.85rem', borderRadius: '0.6rem', background: 'rgba(239,68,68,0.14)', border: '1px solid rgba(239,68,68,0.4)', color: '#fca5a5', fontSize: '0.8rem' }}>
          {error}
        </div>
      )}
      {notice && (
        <div
          style={{
            padding: '0.6rem 0.85rem',
            borderRadius: '0.6rem',
            background: 'rgba(16,185,129,0.14)',
            border: '1px solid rgba(16,185,129,0.4)',
            color: '#6ee7b7',
            fontSize: '0.8rem',
            display: 'flex',
            justifyContent: 'space-between',
            alignItems: 'center',
            gap: '0.75rem',
            flexWrap: 'wrap',
          }}
        >
          <span>{notice}</span>
          {noticeHasFinalChat && (
            <button
              className="btn btn-lime"
              style={{ padding: '0.28rem 0.65rem', fontSize: '0.74rem' }}
              onClick={() => onNavigate('chat')}
            >
              <span>View Final Results in Chat</span>
            </button>
          )}
        </div>
      )}

      {viewMode === 'routa_ui' && routaLive && board ? (
        <div
          style={{
            border: '1px solid var(--border-subtle)',
            borderRadius: '0.75rem',
            overflow: 'hidden',
            height: 'calc(100vh - 280px)',
            minHeight: '460px',
            background: '#090c14',
          }}
        >
          <iframe
            src={board.status.api_url}
            title="Bundled Local Routa UI"
            style={{ width: '100%', height: '100%', border: 'none' }}
          />
        </div>
      ) : (
        <>
          {/* Quick Add Card Form */}
          <form className="card" onSubmit={handleCreateCard} style={{ padding: '0.75rem 0.95rem', display: 'flex', gap: '0.55rem', flexWrap: 'wrap', alignItems: 'center' }}>
        <input
          type="text"
          value={newTitle}
          onChange={(e) => setNewTitle(e.target.value)}
          placeholder="New task card title..."
          style={{ flex: '1 1 200px' }}
        />
        <input
          type="text"
          value={newDesc}
          onChange={(e) => setNewDesc(e.target.value)}
          placeholder="Objective / details (optional)..."
          style={{ flex: '2 1 260px' }}
        />
        <select
          value={newCol}
          onChange={(e) => setNewCol(e.target.value)}
          style={{
            background: '#090c14',
            border: '1px solid var(--border-subtle)',
            borderRadius: '0.55rem',
            color: '#f8fafc',
            padding: '0.55rem 0.7rem',
            fontSize: '0.83rem',
          }}
        >
          {columns.map((c) => (
            <option key={c.id} value={c.id}>
              {c.name}
            </option>
          ))}
        </select>
        <button type="submit" className="btn btn-lime" disabled={!newTitle.trim()}>
          <Plus size={14} />
          <span>Add Card</span>
        </button>
      </form>

      {/* Columns Board */}
      <div
        style={{
          display: 'grid',
          gridTemplateColumns: `repeat(${Math.min(columns.length, 5)}, minmax(220px, 1fr))`,
          gap: '0.75rem',
          overflowX: 'auto',
          alignItems: 'start',
        }}
      >
        {columns.map((col, colIdx) => {
          const colCards = cards.filter((c) => c.column_id === col.id);
          return (
            <div
              key={col.id}
              className="card"
              style={{
                padding: '0.75rem',
                background: '#0d111b',
                minHeight: '340px',
                display: 'flex',
                flexDirection: 'column',
                gap: '0.6rem',
              }}
            >
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', paddingBottom: '0.45rem', borderBottom: '1px solid rgba(148,163,184,0.16)' }}>
                <span style={{ fontWeight: 700, fontSize: '0.84rem', color: col.id === 'backlog' ? '#c0fd12' : '#f8fafc' }}>
                  {col.name}
                </span>
                <span className="pill" style={{ background: 'rgba(148,163,184,0.16)', color: '#cbd5e1' }}>
                  {colCards.length}
                </span>
              </div>

              {colCards.length === 0 ? (
                <div style={{ fontSize: '0.76rem', color: '#64748b', textAlign: 'center', padding: '1.2rem 0.4rem' }}>
                  No cards
                </div>
              ) : (
                colCards.map((card) => (
                  <div
                    key={card.id}
                    style={{
                      padding: '0.7rem',
                      borderRadius: '0.65rem',
                      background: '#131927',
                      border:
                        nextFifoCard?.id === card.id
                          ? '1px solid rgba(192,253,18,0.45)'
                          : '1px solid rgba(148,163,184,0.16)',
                      display: 'flex',
                      flexDirection: 'column',
                      gap: '0.35rem',
                    }}
                  >
                    <div style={{ fontWeight: 700, fontSize: '0.82rem', color: '#f8fafc' }}>
                      {card.title}
                    </div>
                    {card.description && (
                      <div style={{ fontSize: '0.75rem', color: '#94a3b8', lineHeight: 1.4 }}>
                        {card.description.slice(0, 140)}
                        {card.description.length > 140 ? '...' : ''}
                      </div>
                    )}
                    {card.fifo_job_id && card.column_id === 'dev' && (
                      <div
                        className="pill"
                        style={{
                          alignSelf: 'flex-start',
                          background: 'rgba(56,189,248,0.16)',
                          border: '1px solid rgba(56,189,248,0.4)',
                          color: '#38bdf8',
                          fontSize: '0.68rem',
                        }}
                      >
                        <Loader2 size={11} style={{ animation: 'spin 1.2s linear infinite' }} />
                        <span>Running in Cloud...</span>
                      </div>
                    )}
                    {card.comment && (
                      <div style={{ display: 'flex', flexDirection: 'column', gap: '0.35rem' }}>
                        <div style={{ fontSize: '0.73rem', color: '#93c5fd', lineHeight: 1.4 }}>
                          {card.comment.slice(0, 140)}
                          {card.comment.length > 140 ? '...' : ''}
                        </div>
                        {!(card.fifo_job_id && card.column_id === 'dev') &&
                          (card.column_id === 'done' || card.column_id === 'review') && (
                          <button
                            className="btn"
                            style={{
                              alignSelf: 'flex-start',
                              padding: '0.24rem 0.55rem',
                              fontSize: '0.72rem',
                              borderColor: 'rgba(56,189,248,0.4)',
                              color: '#38bdf8',
                            }}
                            onClick={() => setViewingCard(card)}
                          >
                            <FileText size={12} />
                            <span>View Cloud Result</span>
                          </button>
                        )}
                      </div>
                    )}
                    {card.labels.length > 0 && (
                      <div style={{ display: 'flex', gap: '0.3rem', flexWrap: 'wrap' }}>
                        {card.labels.map((l) => (
                          <span
                            key={l}
                            className="pill"
                            style={{ fontSize: '0.64rem', background: 'rgba(168,85,247,0.15)', color: '#d8b4fe' }}
                          >
                            {l}
                          </span>
                        ))}
                      </div>
                    )}
                    <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginTop: '0.25rem' }}>
                      <div style={{ display: 'flex', gap: '0.25rem' }}>
                        <button
                          className="btn"
                          style={{ padding: '0.2rem 0.4rem' }}
                          disabled={colIdx === 0}
                          onClick={() => handleMove(card, -1)}
                          title="Move left"
                        >
                          <ArrowLeft size={12} />
                        </button>
                        <button
                          className="btn"
                          style={{ padding: '0.2rem 0.4rem' }}
                          disabled={colIdx === columns.length - 1}
                          onClick={() => handleMove(card, 1)}
                          title="Move right"
                        >
                          <ArrowRight size={12} />
                        </button>
                      </div>
                      <button
                        className="btn btn-danger"
                        style={{ padding: '0.2rem 0.4rem' }}
                        onClick={() => handleDelete(card.id)}
                        title="Delete card"
                      >
                        <Trash2 size={12} />
                      </button>
                    </div>
                  </div>
                ))
              )}
            </div>
          );
        })}
      </div>
        </>
      )}

      {/* Cloud Task Result Modal (Markdown Rendered) */}
      {viewingCard && (
        <div
          onClick={() => setViewingCard(null)}
          style={{
            position: 'fixed',
            inset: 0,
            zIndex: 60,
            background: 'rgba(3, 6, 14, 0.78)',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            padding: '1.25rem',
          }}
        >
          <div
            className="card"
            onClick={(e) => e.stopPropagation()}
            style={{
              width: '100%',
              maxWidth: '760px',
              maxHeight: '82vh',
              display: 'flex',
              flexDirection: 'column',
              gap: '0.75rem',
              background: '#0f1422',
              border: '1px solid rgba(56,189,248,0.42)',
            }}
          >
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: '0.75rem' }}>
              <div>
                <div style={{ fontSize: '0.72rem', color: '#38bdf8', fontWeight: 700, textTransform: 'uppercase', letterSpacing: '0.04em' }}>
                  Cloud Task Result
                </div>
                <h2 style={{ margin: '0.15rem 0 0', fontSize: '1.05rem', color: '#f8fafc' }}>
                  {viewingCard.title}
                </h2>
              </div>
              <button className="btn" style={{ padding: '0.35rem 0.5rem' }} onClick={() => setViewingCard(null)}>
                <X size={15} />
              </button>
            </div>
            <div
              className="packet-scroll chat-markdown"
              style={{
                flex: 1,
                padding: '0.9rem 1rem',
                borderRadius: '0.65rem',
                background: '#080b13',
                border: '1px solid rgba(148,163,184,0.16)',
              }}
            >
              <ReactMarkdown
                remarkPlugins={[remarkGfm]}
                components={{
                  a: ({ ...props }) => (
                    <a {...props} target="_blank" rel="noopener noreferrer" />
                  ),
                }}
              >
                {viewingCard.comment ?? ''}
              </ReactMarkdown>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
