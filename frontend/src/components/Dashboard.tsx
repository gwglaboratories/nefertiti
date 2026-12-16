import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { motion, AnimatePresence } from 'framer-motion';
import { useHive } from '../hooks/useHive';
import { useVisualViewport } from '../hooks/useVisualViewport';
import { MessageBubble } from './MessageBubble';
import type { Message, Agent, ConversationSession } from '../types/hive.types';
import { 
  Send, Trash2, Cpu, Activity, Mic, MicOff, Volume2, VolumeX, User, LogOut, Settings, Key, CreditCard,
  History, Plus, MessageSquare, PanelLeftClose, PanelLeftOpen, ShieldAlert, Eye, Bug, ArrowDown, X
} from 'lucide-react';

import { AuthService } from '../services/auth.service';
import { sanitizeImageUrl } from '../utils/security';
import { useNavigate } from 'react-router-dom';
import { SessionProjectSelector } from './SessionProjectSelector';
import { LiveKitVoiceSession, type LiveKitVoiceState } from './LiveKitVoiceSession';

const DRAFT_STORAGE_PREFIX = 'hive_draft_';
const SCROLL_STORAGE_PREFIX = 'hive_scroll_';

function readStoredDraft(sessionId: string): string {
  if (!sessionId) return '';
  try {
    return sessionStorage.getItem(DRAFT_STORAGE_PREFIX + sessionId) || '';
  } catch {
    return '';
  }
}

function writeStoredDraft(sessionId: string, value: string): void {
  if (!sessionId) return;
  try {
    if (value) {
      sessionStorage.setItem(DRAFT_STORAGE_PREFIX + sessionId, value);
    } else {
      sessionStorage.removeItem(DRAFT_STORAGE_PREFIX + sessionId);
    }
  } catch {
    // Ignore storage quota errors
  }
}

function readStoredScroll(sessionId: string): number | null {
  if (!sessionId) return null;
  try {
    const raw = sessionStorage.getItem(SCROLL_STORAGE_PREFIX + sessionId);
    if (raw === null) return null;
    const n = Number(raw);
    return Number.isFinite(n) && n >= 0 ? n : null;
  } catch {
    return null;
  }
}

function writeStoredScroll(sessionId: string, scrollTop: number): void {
  if (!sessionId) return;
  try {
    sessionStorage.setItem(SCROLL_STORAGE_PREFIX + sessionId, String(Math.max(0, Math.round(scrollTop))));
  } catch {
    // Ignore storage quota errors
  }
}

interface UserMenuProps {
  isMobile?: boolean;
  kanbanMode?: 'live' | 'debug';
  onToggleKanbanMode?: () => void;
}

const UserMenu: React.FC<UserMenuProps> = ({ isMobile = false, kanbanMode = 'live', onToggleKanbanMode }) => {
  const [isOpen, setIsOpen] = useState(false);
  const navigate = useNavigate();
  const user = AuthService.getUser();

  const handleLogout = () => {
    AuthService.logout();
    setIsOpen(false);
    navigate('/login');
  };

  return (
    <div className="relative" style={{ position: 'relative', flexShrink: 0 }}>
      <button 
        onClick={() => setIsOpen(!isOpen)}
        aria-label="User menu"
        className="w-10 h-10 rounded-full flex items-center justify-center transition-all hover:scale-105 cursor-pointer border-none"
        style={{ 
          width: isMobile ? '2.25rem' : '2.5rem', 
          height: isMobile ? '2.25rem' : '2.5rem', 
          borderRadius: '50%', 
          backgroundColor: 'rgba(192, 253, 18, 0.15)', 
          border: '1px solid rgba(192, 253, 18, 0.4)', 
          display: 'flex', 
          alignItems: 'center', 
          justifyContent: 'center', 
          color: '#c0fd12', 
          cursor: 'pointer',
          boxShadow: isOpen ? '0 0 20px rgba(192, 253, 18, 0.35)' : 'none',
          transition: 'all 0.2s ease'
        }}
      >
        {sanitizeImageUrl(user?.avatar_url) ? (
          <img src={sanitizeImageUrl(user?.avatar_url)!} alt="Avatar" className="w-full h-full rounded-full object-cover" style={{ width: '100%', height: '100%', borderRadius: '50%', objectFit: 'cover' }} />
        ) : (
          <User size={isMobile ? 18 : 20} />
        )}
      </button>

      <AnimatePresence>
        {isOpen && (
          <>
            <div 
              className="fixed inset-0 z-10" 
              onClick={() => setIsOpen(false)}
              style={{ position: 'fixed', top: 0, right: 0, bottom: 0, left: 0, zIndex: 10 }}
            ></div>
            <motion.div 
              initial={{ opacity: 0, scale: 0.95, y: 10 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95, y: 10 }}
              className="absolute right-0 mt-2 w-60 rounded-2xl p-2 z-50 shadow-2xl"
              style={{ 
                position: 'absolute', 
                right: 0, 
                marginTop: '0.75rem', 
                width: 'min(15rem, calc(100vw - 1.5rem))', 
                backgroundColor: 'rgba(18, 20, 29, 0.96)', 
                backdropFilter: 'blur(16px)', 
                borderRadius: '1.25rem', 
                border: '1px solid rgba(192, 253, 18, 0.3)', 
                padding: '0.75rem', 
                zIndex: 70, 
                boxShadow: '0 20px 30px rgba(0, 0, 0, 0.85), 0 0 25px rgba(192, 253, 18, 0.12)' 
              }}
            >
              <div style={{ padding: '0.5rem 0.75rem', borderBottom: '1px solid rgba(255, 255, 255, 0.1)', marginBottom: '0.5rem' }}>
                <p style={{ fontSize: '10px', color: '#94a3b8', textTransform: 'uppercase', letterSpacing: '0.05em', margin: 0, fontWeight: 700 }}>Nefertiti ID</p>
                <p style={{ fontSize: '14px', color: '#c0fd12', fontWeight: 700, margin: '2px 0 0 0', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                  {user?.full_name || user?.username || 'Nefertiti Explorer'}
                </p>
              </div>
              
              <Link 
                to="/profile" 
                onClick={() => setIsOpen(false)} 
                style={{ 
                  display: 'flex', 
                  alignItems: 'center', 
                  gap: '0.75rem', 
                  padding: '0.65rem 0.75rem', 
                  borderRadius: '0.75rem', 
                  color: '#f8fafc', 
                  textDecoration: 'none',
                  fontSize: '0.875rem',
                  fontWeight: 600,
                  transition: 'all 0.15s ease'
                }}
                onMouseEnter={(e) => {
                  e.currentTarget.style.backgroundColor = 'rgba(192, 253, 18, 0.12)';
                  e.currentTarget.style.color = '#c0fd12';
                }}
                onMouseLeave={(e) => {
                  e.currentTarget.style.backgroundColor = 'transparent';
                  e.currentTarget.style.color = '#f8fafc';
                }}
              >
                <Settings size={17} style={{ color: '#c0fd12' }} />
                <span>Profile Settings</span>
              </Link>

              <Link 
                to="/credentials" 
                onClick={() => setIsOpen(false)} 
                style={{ 
                  display: 'flex', 
                  alignItems: 'center', 
                  gap: '0.75rem', 
                  padding: '0.65rem 0.75rem', 
                  borderRadius: '0.75rem', 
                  color: '#f8fafc', 
                  textDecoration: 'none',
                  fontSize: '0.875rem',
                  fontWeight: 600,
                  transition: 'all 0.15s ease'
                }}
                onMouseEnter={(e) => {
                  e.currentTarget.style.backgroundColor = 'rgba(192, 253, 18, 0.12)';
                  e.currentTarget.style.color = '#c0fd12';
                }}
                onMouseLeave={(e) => {
                  e.currentTarget.style.backgroundColor = 'transparent';
                  e.currentTarget.style.color = '#f8fafc';
                }}
              >
                <Key size={17} style={{ color: '#c0fd12' }} />
                <span>Vault Credentials</span>
              </Link>

              <Link 
                to="/billing" 
                onClick={() => setIsOpen(false)} 
                style={{ 
                  display: 'flex', 
                  alignItems: 'center', 
                  gap: '0.75rem', 
                  padding: '0.65rem 0.75rem', 
                  borderRadius: '0.75rem', 
                  color: '#f8fafc', 
                  textDecoration: 'none',
                  fontSize: '0.875rem',
                  fontWeight: 600,
                  transition: 'all 0.15s ease'
                }}
                onMouseEnter={(e) => {
                  e.currentTarget.style.backgroundColor = 'rgba(192, 253, 18, 0.12)';
                  e.currentTarget.style.color = '#c0fd12';
                }}
                onMouseLeave={(e) => {
                  e.currentTarget.style.backgroundColor = 'transparent';
                  e.currentTarget.style.color = '#f8fafc';
                }}
              >
                <CreditCard size={17} style={{ color: '#c0fd12' }} />
                <span>Cloud Plan &amp; Billing</span>
              </Link>

              {(user?.is_admin || user?.role === 'admin') && (
                <>
                  {isMobile && onToggleKanbanMode && (
                    <button
                      type="button"
                      onClick={() => {
                        onToggleKanbanMode();
                        setIsOpen(false);
                      }}
                      style={{
                        width: '100%',
                        display: 'flex',
                        alignItems: 'center',
                        gap: '0.75rem',
                        padding: '0.65rem 0.75rem',
                        borderRadius: '0.75rem',
                        color: kanbanMode === 'debug' ? '#fbbf24' : '#34d399',
                        fontSize: '0.875rem',
                        fontWeight: 700,
                        backgroundColor: kanbanMode === 'debug' ? 'rgba(245, 158, 11, 0.14)' : 'rgba(16, 185, 129, 0.12)',
                        border: kanbanMode === 'debug' ? '1px solid rgba(245, 158, 11, 0.45)' : '1px solid rgba(16, 185, 129, 0.35)',
                        marginTop: '0.35rem',
                        cursor: 'pointer',
                      }}
                    >
                      {kanbanMode === 'debug' ? <Bug size={17} /> : <Eye size={17} />}
                      <span>{kanbanMode === 'debug' ? 'Kanban: Debug' : 'Kanban: Live'}</span>
                    </button>
                  )}
                  <Link
                    to="/security"
                    onClick={() => setIsOpen(false)}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      gap: '0.75rem',
                      padding: '0.65rem 0.75rem',
                      borderRadius: '0.75rem',
                      color: '#fca5a5',
                      textDecoration: 'none',
                      fontSize: '0.875rem',
                      fontWeight: 700,
                      backgroundColor: 'rgba(239, 68, 68, 0.1)',
                      border: '1px solid rgba(239, 68, 68, 0.3)',
                      marginTop: '0.35rem',
                      transition: 'all 0.15s ease'
                    }}
                  >
                    <ShieldAlert size={17} style={{ color: '#f87171' }} />
                    <span>Security Monitor</span>
                  </Link>
                  <Link 
                    to="/admin" 
                    onClick={() => setIsOpen(false)} 
                    style={{ 
                      display: 'flex', 
                      alignItems: 'center', 
                      gap: '0.75rem', 
                      padding: '0.65rem 0.75rem', 
                      borderRadius: '0.75rem', 
                      color: '#c0fd12', 
                      textDecoration: 'none',
                      fontSize: '0.875rem',
                      fontWeight: 700,
                      backgroundColor: 'rgba(192, 253, 18, 0.08)',
                      border: '1px solid rgba(192, 253, 18, 0.25)',
                      marginTop: '0.35rem',
                      transition: 'all 0.15s ease'
                    }}
                    onMouseEnter={(e) => {
                      e.currentTarget.style.backgroundColor = 'rgba(192, 253, 18, 0.18)';
                    }}
                    onMouseLeave={(e) => {
                      e.currentTarget.style.backgroundColor = 'rgba(192, 253, 18, 0.08)';
                    }}
                  >
                    <ShieldAlert size={17} style={{ color: '#c0fd12' }} />
                    <span>Admin Console</span>
                  </Link>
                </>
              )}

              <div style={{ height: '1px', backgroundColor: 'rgba(255, 255, 255, 0.1)', margin: '0.5rem 0' }}></div>

              <button 
                onClick={handleLogout} 
                style={{ 
                  width: '100%', 
                  display: 'flex', 
                  alignItems: 'center', 
                  gap: '0.75rem', 
                  padding: '0.65rem 0.75rem', 
                  borderRadius: '0.75rem', 
                  color: '#f87171', 
                  textDecoration: 'none', 
                  border: 'none', 
                  background: 'transparent', 
                  cursor: 'pointer',
                  fontSize: '0.875rem',
                  fontWeight: 600,
                  transition: 'all 0.15s ease'
                }}
                onMouseEnter={(e) => {
                  e.currentTarget.style.backgroundColor = 'rgba(239, 68, 68, 0.15)';
                  e.currentTarget.style.color = '#ef4444';
                }}
                onMouseLeave={(e) => {
                  e.currentTarget.style.backgroundColor = 'transparent';
                  e.currentTarget.style.color = '#f87171';
                }}
              >
                <LogOut size={17} />
                <span>Sign out</span>
              </button>
            </motion.div>
          </>
        )}
      </AnimatePresence>
    </div>
  );
};

// Sparkle SVG Component for empty state
const Sparkles = ({ size, className }: { size: number, className: string }) => (
  <svg 
    width={size} 
    height={size} 
    viewBox="0 0 24 24" 
    fill="none" 
    stroke="currentColor" 
    strokeWidth="2" 
    strokeLinecap="round" 
    strokeLinejoin="round" 
    className={className}
    style={{ color: '#c0fd12' }}
  >
    <path d="M12 3v1m0 16v1m9-9h-1M4 9H3m15.364 6.364l-.707-.707M6.343 6.343l-.707-.707m12.728 0l-.707.707M6.343 17.657l-.707.707M16 12a4 4 0 11-8 0 4 4 0 018 0z" />
  </svg>
);

export const Dashboard: React.FC = () => {
  const [isLiveKitActive, setIsLiveKitActive] = useState(false);
  const [livekitVoiceState, setLivekitVoiceState] = useState<LiveKitVoiceState>('disconnected');
  const currentUser = AuthService.getUser();
  const isAdmin = currentUser?.is_admin || currentUser?.role === 'admin';
  const { width: viewportWidth, height: viewportHeight, offsetTop, isMobile, isCompactMobile, isKeyboardOpen } = useVisualViewport();

  const { 
    messages, status, agents, conversations, currentSessionId, isStreaming, sendMessage, addMessage, handleVoiceStreamEvent, clearMessages, 
    selectSession, createNewChat, deleteSession,
    kanbanMode, setKanbanMode,
    ttsEnabled, setTtsEnabled
  } = useHive(isLiveKitActive);

  // Per-session draft preservation across reloads, session switches, and tab restores
  const [inputText, setInputText] = useState(() => readStoredDraft(currentSessionId));
  const [isHistoryOpen, setIsHistoryOpen] = useState(() => (typeof window !== 'undefined' ? window.innerWidth >= 768 : true));
  const [showScrollToBottom, setShowScrollToBottom] = useState(false);

  const mainRef = useRef<HTMLElement | null>(null);
  const composerRef = useRef<HTMLTextAreaElement | null>(null);
  const isNearBottomRef = useRef<boolean>(true);
  const restoredSessionRef = useRef<string | null>(null);
  const prevMobileRef = useRef<boolean>(isMobile);

  // Auto-collapse drawer when entering mobile breakpoint so chat is never crushed
  useEffect(() => {
    if (isMobile && !prevMobileRef.current) {
      setIsHistoryOpen(false);
    }
    prevMobileRef.current = isMobile;
  }, [isMobile]);

  // Restore saved draft when switching sessions
  useEffect(() => {
    setInputText(readStoredDraft(currentSessionId));
    restoredSessionRef.current = null;
  }, [currentSessionId]);

  // Persist draft for the active session
  useEffect(() => {
    writeStoredDraft(currentSessionId, inputText);
  }, [currentSessionId, inputText]);

  // Auto-size textarea cleanly without obscuring chat on mobile
  useLayoutEffect(() => {
    const el = composerRef.current;
    if (!el) return;
    el.style.height = 'auto';
    const maxH = isKeyboardOpen ? 84 : 112;
    el.style.height = `${Math.min(el.scrollHeight, maxH)}px`;
  }, [inputText, isKeyboardOpen]);

  // Persist scroll offset per session and track whether user is pinned near bottom
  const handleMainScroll = useCallback(() => {
    const el = mainRef.current;
    if (!el) return;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    isNearBottomRef.current = distanceFromBottom < 80;
    setShowScrollToBottom(distanceFromBottom > 160);
    writeStoredScroll(currentSessionId, el.scrollTop);
  }, [currentSessionId]);

  // Restore saved scroll position once messages for the session are rendered;
  // otherwise only auto-scroll when user is already near the bottom.
  useEffect(() => {
    const el = mainRef.current;
    if (!el) return;

    if (restoredSessionRef.current !== currentSessionId) {
      if (messages.length === 0) return;
      const savedScroll = readStoredScroll(currentSessionId);
      const raf = window.requestAnimationFrame(() => {
        if (!mainRef.current) return;
        if (savedScroll !== null) {
          const maxScroll = Math.max(0, mainRef.current.scrollHeight - mainRef.current.clientHeight);
          const clamped = Math.min(savedScroll, maxScroll);
          mainRef.current.scrollTop = clamped;
          const dist = mainRef.current.scrollHeight - clamped - mainRef.current.clientHeight;
          isNearBottomRef.current = dist < 80;
          setShowScrollToBottom(dist > 160);
        } else {
          mainRef.current.scrollTop = mainRef.current.scrollHeight;
          isNearBottomRef.current = true;
          setShowScrollToBottom(false);
        }
        restoredSessionRef.current = currentSessionId;
      });
      return () => window.cancelAnimationFrame(raf);
    }

    if (isNearBottomRef.current) {
      const raf = window.requestAnimationFrame(() => {
        if (mainRef.current && isNearBottomRef.current) {
          mainRef.current.scrollTop = mainRef.current.scrollHeight;
        }
      });
      return () => window.cancelAnimationFrame(raf);
    }
  }, [messages, currentSessionId, isStreaming]);

  const scrollToLatest = useCallback(() => {
    const el = mainRef.current;
    if (!el) return;
    el.scrollTo({ top: el.scrollHeight, behavior: 'smooth' });
    isNearBottomRef.current = true;
    setShowScrollToBottom(false);
  }, []);

  const handleSelectSession = useCallback(async (sid: string) => {
    if (mainRef.current) {
      writeStoredScroll(currentSessionId, mainRef.current.scrollTop);
    }
    writeStoredDraft(currentSessionId, inputText);
    if (isMobile) setIsHistoryOpen(false);
    await selectSession(sid);
  }, [currentSessionId, inputText, isMobile, selectSession]);

  const handleCreateNewChat = useCallback(() => {
    if (mainRef.current) {
      writeStoredScroll(currentSessionId, mainRef.current.scrollTop);
    }
    writeStoredDraft(currentSessionId, inputText);
    if (isMobile) setIsHistoryOpen(false);
    createNewChat();
  }, [currentSessionId, inputText, isMobile, createNewChat]);

  const handleSend = () => {
    if (!inputText.trim()) return;
    isNearBottomRef.current = true;
    sendMessage(inputText);
    setInputText('');
    writeStoredDraft(currentSessionId, '');
  };

  const getStatusColor = () => {
    switch (status) {
      case 'connected': return '#10b981';
      case 'connecting': return '#f59e0b';
      case 'error': return '#ef4444';
      default: return '#6b7280';
    }
  };

  const formatSessionTime = (updatedAt: number) => {
    if (!updatedAt) return '';
    const date = new Date(updatedAt > 1e11 ? updatedAt : updatedAt * 1000);
    const now = new Date();
    const isToday = date.toDateString() === now.toDateString();
    if (isToday) {
      return date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    }
    return date.toLocaleDateString([], { month: 'short', day: 'numeric' });
  };

  const isCompactHeader = viewportWidth < 1180;
  const showAgentDiscovery = viewportWidth >= 1280;
  const shellHeight = viewportHeight > 0 ? `${viewportHeight}px` : '100dvh';

  return (
    <div 
      className="flex flex-col overflow-hidden" 
      style={{
        display: 'flex',
        flexDirection: 'column',
        position: isMobile ? 'fixed' : 'relative',
        top: isMobile ? `${offsetTop}px` : 0,
        left: 0,
        right: 0,
        width: '100%',
        height: shellHeight,
        maxHeight: shellHeight,
        overflow: 'hidden',
        backgroundColor: '#08090d',
        color: '#ffffff',
      }}
    >
      
      {/* 1. Nefertiti Header & Agent Discovery Bar */}
      <header 
        style={{ 
          display: 'flex', 
          alignItems: 'center', 
          justifyContent: 'space-between', 
          gap: isMobile ? '0.5rem' : '1rem',
          padding: isMobile ? (isKeyboardOpen ? '0.4rem 0.65rem' : '0.6rem 0.75rem') : '1rem 1.5rem', 
          borderBottom: '1px solid rgba(192, 253, 18, 0.2)', 
          background: 'rgba(18, 20, 29, 0.95)', 
          backdropFilter: 'blur(12px)', 
          zIndex: 20,
          width: '100%',
          maxWidth: '100%',
          minWidth: 0,
          flexShrink: 0,
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: isMobile ? '0.5rem' : '0.75rem', minWidth: 0, flexShrink: 0 }}>
          
          {/* History Sidebar Toggle */}
          <button 
            onClick={() => setIsHistoryOpen(!isHistoryOpen)}
            aria-label={isHistoryOpen ? 'Hide Chat History' : 'Show Chat History'}
            style={{ 
              display: 'flex', 
              alignItems: 'center', 
              justifyContent: 'center', 
              minWidth: '38px',
              minHeight: '38px',
              padding: '0.45rem', 
              borderRadius: '0.75rem', 
              border: '1px solid rgba(192, 253, 18, 0.2)', 
              background: 'rgba(255, 255, 255, 0.04)', 
              cursor: 'pointer', 
              color: isHistoryOpen ? '#c0fd12' : '#94a3b8',
              flexShrink: 0,
            }}
            title={isHistoryOpen ? "Hide Chat History" : "Show Chat History"}
          >
            {isHistoryOpen ? <PanelLeftClose size={19} /> : <PanelLeftOpen size={19} />}
          </button>

          <Link 
            to="/" 
            aria-label="Nefertiti Home"
            style={{ 
              width: isMobile ? '2.15rem' : '2.5rem', 
              height: isMobile ? '2.15rem' : '2.5rem', 
              borderRadius: '50%', 
              backgroundColor: 'rgba(192, 253, 18, 0.15)', 
              display: 'flex', 
              alignItems: 'center', 
              justifyContent: 'center', 
              border: '1px solid #c0fd12', 
              boxShadow: '0 0 15px rgba(192, 253, 18, 0.2)',
              textDecoration: 'none',
              flexShrink: 0,
            }}
          >
            <Cpu size={isMobile ? 17 : 20} style={{ color: '#c0fd12' }} />
          </Link>
          {!isMobile && (
            <div>
              <h1 style={{ fontSize: '1.25rem', margin: 0, lineHeight: 1, fontWeight: 700, color: '#c0fd12', fontFamily: "'Outfit', sans-serif" }}>NEFERTITI</h1>
              <p style={{ fontSize: '10px', textTransform: 'uppercase', letterSpacing: '0.2em', opacity: 0.6, margin: '3px 0 0 0', color: '#94a3b8' }}>Queen of the Hive</p>
            </div>
          )}
        </div>

        {/* Agent Discovery (Wide desktop >= 1280px only) */}
        {showAgentDiscovery && (
          <div style={{ display: 'flex', alignItems: 'center', gap: '1.5rem', minWidth: 0, overflow: 'hidden' }}>
            {agents
              .filter((a: Agent) => !['Cleo', 'Nefertiti Coordinator'].includes(a.name))
              .length > 0 ? (
                agents
                  .filter((a: Agent) => !['Cleo', 'Nefertiti Coordinator'].includes(a.name))
                  .map((a: Agent) => (
                    <div key={a.name} style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', whiteSpace: 'nowrap' }}>
                      <Activity size={12} style={{ color: '#c0fd12' }} />
                      <span style={{ fontSize: '12px', opacity: 0.8, color: '#cbd5e1', fontWeight: 600 }}>{a.name}</span>
                    </div>
                  ))
              ) : null}
          </div>
        )}

        <div style={{ display: 'flex', alignItems: 'center', gap: isMobile ? '0.45rem' : '0.75rem', minWidth: 0, flexShrink: 0 }}>
          {/* Project & Preapproved Credentials Selector */}
          <SessionProjectSelector sessionId={currentSessionId} compact={isCompactHeader} />

          {/* Admin Kanban Execution Mode Toggle & Quick Links (Wide desktop >= 1180px; available inside UserMenu on mobile/tablet/1024px) */}
          {isAdmin && !isCompactHeader && (
            <>
              <button
                onClick={() => setKanbanMode(kanbanMode === 'debug' ? 'live' : 'debug')}
                title={
                  kanbanMode === 'debug'
                    ? 'Kanban Debug Mode active (full card details visible in Routa). Click to switch to Live Mode.'
                    : 'Kanban Live Mode active (obfuscated cards). Click to switch to Debug Mode.'
                }
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: '0.4rem',
                  padding: '0.4rem 0.75rem',
                  borderRadius: '0.75rem',
                  backgroundColor:
                    kanbanMode === 'debug'
                      ? 'rgba(245, 158, 11, 0.16)'
                      : 'rgba(16, 185, 129, 0.12)',
                  border:
                    kanbanMode === 'debug'
                      ? '1px solid rgba(245, 158, 11, 0.5)'
                      : '1px solid rgba(16, 185, 129, 0.35)',
                  color: kanbanMode === 'debug' ? '#fbbf24' : '#34d399',
                  fontSize: '0.75rem',
                  fontWeight: 700,
                  cursor: 'pointer',
                  transition: 'all 0.2s ease',
                }}
              >
                {kanbanMode === 'debug' ? <Bug size={14} /> : <Eye size={14} />}
                <span>{kanbanMode === 'debug' ? 'Kanban: Debug' : 'Kanban: Live'}</span>
              </button>

              <Link
                to="/security"
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: '0.4rem',
                  padding: '0.4rem 0.75rem',
                  borderRadius: '0.75rem',
                  backgroundColor: 'rgba(239, 68, 68, 0.12)',
                  border: '1px solid rgba(239, 68, 68, 0.4)',
                  color: '#fca5a5',
                  fontSize: '0.8rem',
                  fontWeight: 700,
                  textDecoration: 'none',
                  transition: 'all 0.2s ease',
                }}
              >
                <ShieldAlert size={14} />
                <span>Security</span>
              </Link>
              <Link
                to="/admin"
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: '0.45rem',
                  padding: '0.4rem 0.85rem',
                  borderRadius: '0.75rem',
                  backgroundColor: 'rgba(192, 253, 18, 0.12)',
                  border: '1px solid rgba(192, 253, 18, 0.4)',
                  color: '#c0fd12',
                  fontSize: '0.8rem',
                  fontWeight: 700,
                  textDecoration: 'none',
                  boxShadow: '0 0 15px rgba(192, 253, 18, 0.15)',
                  transition: 'all 0.2s ease',
                }}
                onMouseEnter={(e) => (e.currentTarget.style.backgroundColor = 'rgba(192, 253, 18, 0.25)')}
                onMouseLeave={(e) => (e.currentTarget.style.backgroundColor = 'rgba(192, 253, 18, 0.12)')}
              >
                <ShieldAlert size={14} />
                <span>Admin Console</span>
              </Link>
            </>
          )}

          <div 
            title={`Connection: ${status}`}
            aria-label={`Connection status: ${status}`}
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: '0.4rem',
              padding: isMobile ? '0.35rem 0.45rem' : '0.35rem 0.75rem',
              borderRadius: '9999px',
              border: '1px solid rgba(192, 253, 18, 0.25)',
              backgroundColor: 'rgba(255, 255, 255, 0.04)',
              fontSize: '10px',
              fontWeight: 700,
              flexShrink: 0,
            }}
          >
            <div style={{ width: '7px', height: '7px', borderRadius: '50%', backgroundColor: getStatusColor() }}></div>
            {!isCompactMobile && (
              <span style={{ textTransform: 'uppercase', letterSpacing: '0.08em', color: '#cbd5e1' }}>{status}</span>
            )}
          </div>
          
          {/* User Profile Menu */}
          <UserMenu
            isMobile={isCompactHeader}
            kanbanMode={kanbanMode}
            onToggleKanbanMode={() => setKanbanMode(kanbanMode === 'debug' ? 'live' : 'debug')}
          />
        </div>
      </header>

      {/* Main Container with Sidebar + Chat Area */}
      <div style={{ flex: 1, display: 'flex', overflow: 'hidden', position: 'relative', minHeight: 0, minWidth: 0, width: '100%' }}>
        
        {/* Mobile Drawer Backdrop */}
        <AnimatePresence>
          {isMobile && isHistoryOpen && (
            <motion.div
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              onClick={() => setIsHistoryOpen(false)}
              style={{
                position: 'fixed',
                inset: 0,
                backgroundColor: 'rgba(4, 6, 12, 0.72)',
                backdropFilter: 'blur(4px)',
                zIndex: 55,
              }}
            />
          )}
        </AnimatePresence>

        {/* 2. Chat Log History Sidebar Drawer (Overlay on mobile, side-by-side on desktop) */}
        <AnimatePresence initial={false}>
          {isHistoryOpen && (
            <motion.aside 
              initial={{ x: -320, opacity: 0 }}
              animate={{ x: 0, opacity: 1 }}
              exit={{ x: -320, opacity: 0 }}
              transition={{ type: 'spring', damping: 25, stiffness: 220 }}
              style={{
                position: isMobile ? 'fixed' : 'relative',
                top: isMobile ? `${offsetTop}px` : undefined,
                left: isMobile ? 0 : undefined,
                bottom: isMobile ? 0 : undefined,
                height: isMobile ? shellHeight : '100%',
                width: isMobile ? 'min(82vw, 18rem)' : '18rem',
                borderRight: '1px solid rgba(192, 253, 18, 0.2)',
                backgroundColor: 'rgba(12, 14, 21, 0.98)',
                backdropFilter: 'blur(16px)',
                display: 'flex',
                flexDirection: 'column',
                zIndex: isMobile ? 60 : 20,
                flexShrink: 0,
              }}
            >
              {/* New Chat Action Button */}
              <div style={{ padding: '0.85rem 1rem', borderBottom: '1px solid rgba(255, 255, 255, 0.08)', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
                <button 
                  onClick={handleCreateNewChat}
                  style={{ 
                    flex: 1, 
                    display: 'flex', 
                    alignItems: 'center', 
                    justifyContent: 'center', 
                    gap: '0.5rem', 
                    padding: '0.7rem 1rem', 
                    borderRadius: '9999px', 
                    backgroundColor: '#c0fd12', 
                    color: '#000000', 
                    fontWeight: 700, 
                    fontSize: '0.875rem', 
                    border: 'none', 
                    cursor: 'pointer', 
                    boxShadow: '0 0 20px rgba(192, 253, 18, 0.25)',
                    transition: 'all 0.15s ease'
                  }}
                >
                  <Plus size={18} />
                  <span>New Chat</span>
                </button>
                {isMobile && (
                  <button
                    onClick={() => setIsHistoryOpen(false)}
                    aria-label="Close chat history"
                    style={{
                      minWidth: '38px',
                      minHeight: '38px',
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'center',
                      borderRadius: '0.75rem',
                      border: '1px solid rgba(255, 255, 255, 0.15)',
                      backgroundColor: 'rgba(255, 255, 255, 0.05)',
                      color: '#cbd5e1',
                      cursor: 'pointer',
                    }}
                  >
                    <X size={18} />
                  </button>
                )}
              </div>

              {/* Chat Sessions List Header */}
              <div style={{ padding: '1rem 1rem 0.5rem', display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
                <span style={{ fontSize: '11px', fontWeight: 700, textTransform: 'uppercase', letterSpacing: '0.05em', color: '#94a3b8' }}>
                  Chat History ({conversations.length})
                </span>
                <History size={14} style={{ color: '#94a3b8' }} />
              </div>

              {/* Chat Sessions Scrollable List */}
              <div style={{ flex: 1, overflowY: 'auto', padding: '0.5rem' }}>
                {conversations.length === 0 ? (
                  <div style={{ textAlign: 'center', padding: '2rem 1rem', fontSize: '0.75rem', color: '#94a3b8', fontStyle: 'italic' }}>
                    No prior conversations found. Start a new chat above!
                  </div>
                ) : (
                  conversations.map((c: ConversationSession) => {
                    const isActive = c.id === currentSessionId;
                    return (
                      <div 
                        key={c.id} 
                        onClick={() => handleSelectSession(c.id)}
                        className="group"
                        style={{
                          display: 'flex',
                          alignItems: 'center',
                          justifyContent: 'space-between',
                          padding: '0.65rem 0.75rem',
                          borderRadius: '0.75rem',
                          cursor: 'pointer',
                          marginBottom: '0.35rem',
                          backgroundColor: isActive ? 'rgba(192, 253, 18, 0.12)' : 'transparent',
                          border: isActive ? '1px solid rgba(192, 253, 18, 0.35)' : '1px solid transparent',
                          color: isActive ? '#c0fd12' : '#e2e8f0',
                          transition: 'all 0.15s ease'
                        }}
                      >
                        <div style={{ display: 'flex', alignItems: 'center', gap: '0.625rem', minWidth: 0, flex: 1 }}>
                          <MessageSquare size={16} style={{ color: isActive ? '#c0fd12' : '#94a3b8', flexShrink: 0 }} />
                          <div style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                            <p style={{ fontSize: '0.8125rem', margin: 0, fontWeight: isActive ? 700 : 500, overflow: 'hidden', textOverflow: 'ellipsis' }}>
                              {c.title || 'Conversation'}
                            </p>
                            {c.updatedAt ? (
                              <span style={{ fontSize: '10px', color: '#94a3b8', display: 'block', marginTop: '2px' }}>
                                {formatSessionTime(c.updatedAt)}
                              </span>
                            ) : null}
                          </div>
                        </div>

                        <button 
                          onClick={(e) => {
                            e.stopPropagation();
                            deleteSession(c.id);
                          }}
                          style={{ border: 'none', background: 'transparent', cursor: 'pointer', padding: '0.35rem', color: '#94a3b8', opacity: 0.7, flexShrink: 0 }}
                          title="Delete conversation"
                        >
                          <Trash2 size={14} />
                        </button>
                      </div>
                    );
                  })
                )}
              </div>
            </motion.aside>
          )}
        </AnimatePresence>

        {/* Main Chat Panel */}
        <div style={{ flex: 1, display: 'flex', flexDirection: 'column', overflow: 'hidden', minWidth: 0, minHeight: 0, width: '100%', position: 'relative' }}>
          
          {/* 3. Message Area */}
          <main
            ref={mainRef}
            onScroll={handleMainScroll}
            style={{
              flex: 1,
              minHeight: 0,
              minWidth: 0,
              width: '100%',
              overflowY: 'auto',
              overflowX: 'hidden',
              WebkitOverflowScrolling: 'touch',
              padding: isMobile ? '0.85rem 0.65rem 1.25rem' : '2rem 1rem',
            }}
          >
            <div style={{ maxWidth: '48rem', width: '100%', minWidth: 0, margin: '0 auto' }}>
              <AnimatePresence initial={false}>
                {messages.length === 0 ? (
                  <motion.div 
                    initial={{ opacity: 0, scale: 0.95 }}
                    animate={{ opacity: 1, scale: 1 }}
                    style={{ textAlign: 'center', marginTop: isMobile ? '2.5rem' : '6rem', padding: '0 0.5rem' }}
                  >
                    <div 
                      style={{ width: isMobile ? '4.5rem' : '6rem', height: isMobile ? '4.5rem' : '6rem', borderRadius: '50%', background: 'rgba(18, 20, 29, 0.8)', margin: '0 auto 1.25rem', border: '1px solid rgba(192, 253, 18, 0.3)', display: 'flex', alignItems: 'center', justifyContent: 'center', boxShadow: '0 0 30px rgba(192, 253, 18, 0.15)' }}
                    >
                      <Sparkles size={isMobile ? 30 : 40} className="" />
                    </div>
                    <h3 style={{ fontSize: isMobile ? '1.25rem' : '1.5rem', color: '#c0fd12', fontWeight: 700, margin: '0 0 0.5rem 0' }}>Ready to serve the Hive</h3>
                    <p style={{ opacity: 0.7, maxWidth: '24rem', margin: '0 auto', fontSize: '0.875rem', color: '#cbd5e1' }}>
                      Awaiting instructions. You are currently connected to the sovereign AI agent network with encrypted memory.
                    </p>
                  </motion.div>
                ) : (
                  messages
                    .filter((m: Message) => !(m.role === 'assistant' && !m.content && !m.isConfirmation && (!m.artifacts || m.artifacts.length === 0)))
                    .map((m: Message, idx: number, arr: Message[]) => {
                      const prevMsg = idx > 0 ? arr[idx - 1] : null;
                      const userPrompt = prevMsg && prevMsg.role === 'user' ? prevMsg.content : undefined;
                      return (
                        <MessageBubble 
                          key={m.id} 
                          message={m} 
                          userPrompt={userPrompt}
                          onConfirm={() => sendMessage(m.originalContent || '', true)} 
                        />
                      );
                    })
                )}
                {isStreaming && messages.length > 0 && messages[messages.length - 1].role === 'user' && (
                  <motion.div
                    initial={{ opacity: 0, y: 5 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0 }}
                    style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', padding: '0.75rem 1rem', fontSize: '0.8rem', color: '#c0fd12', opacity: 0.9 }}
                  >
                    <Sparkles size={14} className="animate-pulse" />
                    <span style={{ fontWeight: 600 }}>Evaluating query &amp; generating response...</span>
                  </motion.div>
                )}
              </AnimatePresence>
            </div>
          </main>

          {/* Floating Jump-to-Latest Button (preserves scrolled reading position) */}
          <AnimatePresence>
            {showScrollToBottom && (
              <motion.button
                type="button"
                initial={{ opacity: 0, y: 8 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: 8 }}
                onClick={scrollToLatest}
                aria-label="Scroll to latest message"
                style={{
                  position: 'absolute',
                  right: isMobile ? '0.85rem' : '1.5rem',
                  bottom: isMobile ? '4.75rem' : '6rem',
                  zIndex: 25,
                  display: 'inline-flex',
                  alignItems: 'center',
                  gap: '0.35rem',
                  padding: '0.45rem 0.8rem',
                  borderRadius: '9999px',
                  backgroundColor: 'rgba(18, 20, 29, 0.94)',
                  border: '1px solid rgba(192, 253, 18, 0.5)',
                  color: '#c0fd12',
                  fontSize: '0.75rem',
                  fontWeight: 700,
                  cursor: 'pointer',
                  boxShadow: '0 8px 24px rgba(0, 0, 0, 0.65)',
                }}
              >
                <ArrowDown size={14} />
                <span>Latest</span>
              </motion.button>
            )}
          </AnimatePresence>

          {/* 4. Chat Input Section (Keyboard-Safe & Safe-Area Aware) */}
          <footer
            style={{
              padding: isMobile
                ? (isKeyboardOpen
                    ? '0.45rem 0.55rem'
                    : '0.55rem 0.65rem calc(0.6rem + env(safe-area-inset-bottom, 0px))')
                : '1.15rem 1rem',
              width: '100%',
              maxWidth: '100%',
              minWidth: 0,
              flexShrink: 0,
              background: 'rgba(8, 9, 13, 0.96)',
              borderTop: '1px solid rgba(255, 255, 255, 0.06)',
              zIndex: 15,
            }}
          >
            <LiveKitVoiceSession 
              active={isLiveKitActive} 
              sessionId={currentSessionId}
              ttsEnabled={ttsEnabled}
              onDisconnected={() => setIsLiveKitActive(false)} 
              onStateChange={setLivekitVoiceState}
              onMessageReceived={addMessage}
              onStreamDelta={handleVoiceStreamEvent}
            />

            <div 
              style={{ 
                maxWidth: '48rem', 
                width: '100%',
                minWidth: 0,
                margin: '0 auto', 
                display: 'flex', 
                alignItems: 'flex-end', 
                gap: isMobile ? '0.25rem' : '0.4rem',
                padding: isMobile ? '0.35rem 0.4rem' : '0.5rem 0.75rem', 
                borderRadius: isMobile ? '1rem' : '1.25rem', 
                background: 'rgba(18, 20, 29, 0.95)', 
                border: '1px solid rgba(192, 253, 18, 0.3)', 
                boxShadow: '0 12px 24px rgba(0, 0, 0, 0.7), 0 0 18px rgba(192, 253, 18, 0.08)',
                position: 'relative',
              }}
            >
              
              {/* Clear active session history (hidden while keyboard open on compact mobile to maximize input width) */}
              {!(isCompactMobile && isKeyboardOpen) && (
                <button 
                  type="button"
                  onClick={clearMessages} 
                  title="Clear active chat messages" 
                  aria-label="Clear active chat messages"
                  style={{
                    background: 'none',
                    border: 'none',
                    color: '#94a3b8',
                    cursor: 'pointer',
                    padding: isMobile ? '0.45rem' : '0.5rem',
                    minWidth: '34px',
                    minHeight: '36px',
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'center',
                    flexShrink: 0,
                  }}
                >
                  <Trash2 size={isMobile ? 16 : 18} />
                </button>
              )}

              <textarea 
                ref={composerRef}
                rows={1}
                value={inputText}
                onChange={(e) => setInputText(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !e.shiftKey) {
                    e.preventDefault();
                    handleSend();
                  }
                }}
                placeholder="Instruct the Hive mind..."
                aria-label="Chat message input"
                style={{
                  flex: 1,
                  minWidth: 0,
                  width: '100%',
                  background: 'transparent',
                  border: 'none',
                  color: '#ffffff',
                  padding: isMobile ? '0.45rem 0.35rem' : '0.5rem 0.75rem',
                  fontSize: '16px',
                  lineHeight: 1.4,
                  outline: 'none',
                  resize: 'none',
                  overflowY: 'auto',
                  fontFamily: 'inherit',
                }}
              />
              
              <div style={{ display: 'flex', alignItems: 'center', gap: isMobile ? '0.15rem' : '0.35rem', flexShrink: 0 }}>
                <button
                  type="button"
                  onClick={() => setTtsEnabled(!ttsEnabled)}
                  title={ttsEnabled ? 'Disable spoken replies' : 'Enable spoken replies'}
                  aria-label={ttsEnabled ? 'Disable spoken replies' : 'Enable spoken replies'}
                  style={{
                    background: 'none',
                    border: 'none',
                    cursor: 'pointer',
                    padding: isMobile ? '0.4rem' : '0.5rem',
                    minWidth: '34px',
                    minHeight: '36px',
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'center',
                    color: ttsEnabled ? '#c0fd12' : '#64748b',
                    flexShrink: 0,
                  }}
                >
                  {ttsEnabled ? <Volume2 size={isMobile ? 16 : 18} /> : <VolumeX size={isMobile ? 16 : 18} />}
                </button>

                <button
                  type="button"
                  onClick={() => setIsLiveKitActive(!isLiveKitActive)}
                  style={{
                    background: livekitVoiceState === 'connecting'
                      ? 'rgba(239, 68, 68, 0.15)'
                      : isLiveKitActive
                      ? 'rgba(192, 253, 18, 0.15)'
                      : 'transparent',
                    border: 'none',
                    borderRadius: '0.75rem',
                    cursor: 'pointer',
                    padding: isMobile ? '0.4rem' : '0.5rem',
                    minWidth: '34px',
                    minHeight: '36px',
                    color: livekitVoiceState === 'connecting'
                      ? '#ef4444'
                      : isLiveKitActive
                      ? '#c0fd12'
                      : '#64748b',
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'center',
                    flexShrink: 0,
                  }}
                  title={
                    livekitVoiceState === 'connecting'
                      ? 'Connecting to LiveKit Voice Engine...'
                      : isLiveKitActive
                      ? 'Disable Microphone'
                      : 'Enable Microphone'
                  }
                  aria-label={isLiveKitActive ? 'Disable Microphone' : 'Enable Microphone'}
                >
                  {isLiveKitActive ? <Mic size={isMobile ? 16 : 18} /> : <MicOff size={isMobile ? 16 : 18} />}
                </button>

                <button 
                  type="button"
                  data-testid="send-btn"
                  onClick={handleSend}
                  aria-label="Send message"
                  style={{
                    padding: isMobile ? '0.55rem 0.75rem' : '0.65rem 1.25rem',
                    minWidth: '40px',
                    minHeight: '38px',
                    borderRadius: '0.75rem',
                    border: 'none',
                    backgroundColor: '#c0fd12',
                    color: '#000000',
                    fontWeight: 700,
                    cursor: 'pointer',
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'center',
                    gap: '0.4rem',
                    boxShadow: '0 0 15px rgba(192, 253, 18, 0.3)',
                    flexShrink: 0,
                  }}
                >
                  <Send size={16} />
                </button>
              </div>
            </div>
          </footer>

        </div>
      </div>
    </div>
  );
};

