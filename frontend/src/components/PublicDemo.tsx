import { useCallback, useEffect, useRef, useState } from 'react';
import { Send, Sparkles, Bot, User, ExternalLink, RefreshCw, Zap, ArrowDown } from 'lucide-react';
import { useVisualViewport } from '../hooks/useVisualViewport';
import { ResearchMarkdown } from './ResearchMarkdown';

const DEMO_DRAFT_KEY = 'nefertiti_demo_draft';
const DEMO_SCROLL_KEY = 'nefertiti_demo_scroll';
const DEMO_MESSAGES_KEY = 'nefertiti_demo_messages';

interface DemoMessage {
  id: string;
  role: 'user' | 'assistant';
  content: string;
  tier?: string;
  timestamp: number;
}

const DEFAULT_WELCOME_MESSAGE: DemoMessage = {
  id: 'welcome-1',
  role: 'assistant',
  content: `### 👋 Welcome to Nefertiti AI (Public Demo)

You are interacting live with **Nefertiti AI**. Ask any question, request code, or explore what our AI assistant can do!

* ⚡ **Instant Intelligence**: High-speed AI responses tailored to your query.
* 🛡️ **Built-in Security**: Advanced privacy controls and data protection.
* 🚀 **No Account Needed**: Try the live interactive chat preview right away.`,
  tier: 'T1',
  timestamp: Date.now(),
};

export function PublicDemo() {
  const { height: viewportHeight, offsetTop, isMobile, isCompactMobile, isKeyboardOpen } = useVisualViewport();

  const [messages, setMessages] = useState<DemoMessage[]>(() => {
    try {
      const saved = sessionStorage.getItem(DEMO_MESSAGES_KEY);
      if (saved) {
        const parsed = JSON.parse(saved);
        if (Array.isArray(parsed) && parsed.length > 0) return parsed;
      }
    } catch {
      // ignore
    }
    return [DEFAULT_WELCOME_MESSAGE];
  });
  const [input, setInput] = useState(() => {
    try {
      return sessionStorage.getItem(DEMO_DRAFT_KEY) || '';
    } catch {
      return '';
    }
  });
  const [loading, setLoading] = useState(false);
  const [sessionId, setSessionId] = useState('');
  const [showScrollToBottom, setShowScrollToBottom] = useState(false);
  const mainRef = useRef<HTMLElement | null>(null);
  const isNearBottomRef = useRef<boolean>(true);
  const restoredScrollRef = useRef<boolean>(false);

  useEffect(() => {
    let existingSession = sessionStorage.getItem('nefertiti_demo_session');
    if (!existingSession) {
      existingSession = `demo-${Date.now()}-${Math.random().toString(36).substring(2, 7)}`;
      sessionStorage.setItem('nefertiti_demo_session', existingSession);
    }
    setSessionId(existingSession);
  }, []);

  useEffect(() => {
    try {
      sessionStorage.setItem(DEMO_MESSAGES_KEY, JSON.stringify(messages));
    } catch {
      // ignore
    }
  }, [messages]);

  useEffect(() => {
    try {
      if (input) sessionStorage.setItem(DEMO_DRAFT_KEY, input);
      else sessionStorage.removeItem(DEMO_DRAFT_KEY);
    } catch {
      // ignore
    }
  }, [input]);

  const handleMainScroll = useCallback(() => {
    const el = mainRef.current;
    if (!el) return;
    const dist = el.scrollHeight - el.scrollTop - el.clientHeight;
    isNearBottomRef.current = dist < 80;
    setShowScrollToBottom(dist > 160);
    try {
      sessionStorage.setItem(DEMO_SCROLL_KEY, String(Math.max(0, Math.round(el.scrollTop))));
    } catch {
      // ignore
    }
  }, []);

  useEffect(() => {
    const el = mainRef.current;
    if (!el) return;
    if (!restoredScrollRef.current) {
      restoredScrollRef.current = true;
      const raw = sessionStorage.getItem(DEMO_SCROLL_KEY);
      if (raw !== null && Number.isFinite(Number(raw))) {
        const saved = Number(raw);
        window.requestAnimationFrame(() => {
          if (!mainRef.current) return;
          const maxScroll = Math.max(0, mainRef.current.scrollHeight - mainRef.current.clientHeight);
          mainRef.current.scrollTop = Math.min(saved, maxScroll);
          const dist = mainRef.current.scrollHeight - mainRef.current.scrollTop - mainRef.current.clientHeight;
          isNearBottomRef.current = dist < 80;
          setShowScrollToBottom(dist > 160);
        });
        return;
      }
    }
    if (isNearBottomRef.current) {
      window.requestAnimationFrame(() => {
        if (mainRef.current && isNearBottomRef.current) {
          mainRef.current.scrollTop = mainRef.current.scrollHeight;
        }
      });
    }
  }, [messages, loading]);

  const handleSend = async (customPrompt?: string) => {
    const promptToSend = (customPrompt || input).trim();
    if (!promptToSend || loading) return;

    if (!customPrompt) {
      setInput('');
      sessionStorage.removeItem(DEMO_DRAFT_KEY);
    }
    isNearBottomRef.current = true;

    const userMsg: DemoMessage = {
      id: `user-${Date.now()}`,
      role: 'user',
      content: promptToSend,
      timestamp: Date.now(),
    };

    setMessages((prev) => [...prev, userMsg]);
    setLoading(true);

    try {
      const response = await fetch('/api/chat', {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
        },
        body: JSON.stringify({
          message: promptToSend,
          session_id: sessionId || `demo-${Date.now()}`,
          token: 'guest_demo_user',
        }),
      });

      if (!response.ok) {
        throw new Error(`Server status ${response.status}`);
      }

      const data = await response.json();
      const assistantReply = data.response || 'Thank you for testing Nefertiti Demo.';

      const botMsg: DemoMessage = {
        id: `bot-${Date.now()}`,
        role: 'assistant',
        content: assistantReply,
        tier: data.tier || 'T1',
        timestamp: Date.now(),
      };

      setMessages((prev) => [...prev, botMsg]);
    } catch (err) {
      console.error('Demo chat error:', err);
      const errorMsg: DemoMessage = {
        id: `err-${Date.now()}`,
        role: 'assistant',
        content: '⚠️ **Demo Node Notice**: Unable to reach backend server. Please verify network connectivity.',
        timestamp: Date.now(),
      };
      setMessages((prev) => [...prev, errorMsg]);
    } finally {
      setLoading(false);
    }
  };

  const clearChat = () => {
    const newSession = `demo-${Date.now()}-${Math.random().toString(36).substring(2, 7)}`;
    sessionStorage.setItem('nefertiti_demo_session', newSession);
    sessionStorage.removeItem(DEMO_SCROLL_KEY);
    setSessionId(newSession);
    setMessages([
      {
        id: 'welcome-reset',
        role: 'assistant',
        content: 'Conversation reset. Ask another question or select a prompt below!',
        timestamp: Date.now(),
      },
    ]);
  };

  const shellHeight = viewportHeight > 0 ? `${viewportHeight}px` : '100dvh';

  return (
    <div
      style={{
        display: 'flex',
        flexDirection: 'column',
        position: isMobile ? 'fixed' : 'relative',
        top: isMobile ? `${offsetTop}px` : 0,
        left: 0,
        right: 0,
        height: shellHeight,
        maxHeight: shellHeight,
        width: '100%',
        backgroundColor: '#08090d',
        color: '#f8fafc',
        fontFamily: 'system-ui, -apple-system, sans-serif',
        overflow: 'hidden',
      }}
    >
      {/* Top Header Bar */}
      <header
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: '0.5rem',
          padding: isMobile ? '0.6rem 0.75rem' : '0.75rem 1.25rem',
          borderBottom: '1px solid rgba(255, 255, 255, 0.1)',
          backgroundColor: 'rgba(18, 20, 29, 0.95)',
          backdropFilter: 'blur(12px)',
          width: '100%',
          maxWidth: '100%',
          minWidth: 0,
          flexShrink: 0,
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: isMobile ? '0.5rem' : '0.75rem', minWidth: 0, flex: 1 }}>
          <div
            style={{
              width: '32px',
              height: '32px',
              borderRadius: '8px',
              backgroundColor: 'rgba(192, 253, 18, 0.15)',
              border: '1px solid rgba(192, 253, 18, 0.4)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              color: '#c0fd12',
              flexShrink: 0,
            }}
          >
            <Sparkles size={18} />
          </div>
          <div style={{ minWidth: 0 }}>
            <h1 style={{ fontSize: isCompactMobile ? '0.9rem' : '1rem', fontWeight: 700, margin: 0, color: '#f8fafc', display: 'flex', alignItems: 'center', gap: '0.4rem', flexWrap: 'wrap' }}>
              <span>Nefertiti AI</span>
              <span style={{ fontSize: '0.6rem', padding: '0.1rem 0.35rem', borderRadius: '4px', backgroundColor: 'rgba(192, 253, 18, 0.2)', color: '#c0fd12', border: '1px solid rgba(192, 253, 18, 0.3)', textTransform: 'uppercase' }}>Demo</span>
            </h1>
            {!isCompactMobile && (
              <p style={{ fontSize: '0.7rem', color: '#94a3b8', margin: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>Sovereign AI Node • No Account Required</p>
            )}
          </div>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: '0.4rem', flexShrink: 0 }}>
          <button
            onClick={clearChat}
            title="Reset Chat"
            aria-label="Reset Chat"
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: '0.35rem',
              padding: isCompactMobile ? '0.45rem' : '0.4rem 0.75rem',
              borderRadius: '0.5rem',
              backgroundColor: 'rgba(255, 255, 255, 0.05)',
              border: '1px solid rgba(255, 255, 255, 0.1)',
              color: '#94a3b8',
              fontSize: '0.75rem',
              cursor: 'pointer',
              transition: 'all 0.2s',
              flexShrink: 0,
            }}
            onMouseEnter={(e) => (e.currentTarget.style.color = '#f8fafc')}
            onMouseLeave={(e) => (e.currentTarget.style.color = '#94a3b8')}
          >
            <RefreshCw size={13} />
            {!isCompactMobile && <span>Reset</span>}
          </button>

          <a
            href="/register"
            target="_blank"
            rel="noopener noreferrer"
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: '0.35rem',
              padding: isCompactMobile ? '0.4rem 0.65rem' : '0.4rem 0.85rem',
              borderRadius: '0.5rem',
              backgroundColor: '#c0fd12',
              color: '#08090d',
              fontWeight: 700,
              fontSize: '0.75rem',
              textDecoration: 'none',
              whiteSpace: 'nowrap',
              transition: 'transform 0.15s ease',
              flexShrink: 0,
            }}
          >
            <span>{isCompactMobile ? 'Sign Up' : 'Unlock Full Platform'}</span>
            <ExternalLink size={13} />
          </a>
        </div>
      </header>

      {/* Main Chat Stream */}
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
          padding: isMobile ? '0.85rem 0.65rem' : '1.25rem',
          display: 'flex',
          flexDirection: 'column',
          gap: '1rem',
        }}
      >
        {messages.map((msg) => {
          const isUser = msg.role === 'user';
          return (
            <div
              key={msg.id}
              style={{
                display: 'flex',
                gap: isMobile ? '0.5rem' : '0.75rem',
                flexDirection: isUser ? 'row-reverse' : 'row',
                alignItems: 'flex-start',
                maxWidth: '900px',
                margin: isUser ? '0 0 0 auto' : '0 auto 0 0',
                width: '100%',
                minWidth: 0,
              }}
            >
              <div
                style={{
                  width: isMobile ? '26px' : '30px',
                  height: isMobile ? '26px' : '30px',
                  borderRadius: '50%',
                  backgroundColor: isUser ? 'rgba(212, 175, 55, 0.2)' : 'rgba(192, 253, 18, 0.2)',
                  border: `1px solid ${isUser ? '#d4af37' : '#c0fd12'}`,
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  color: isUser ? '#d4af37' : '#c0fd12',
                  flexShrink: 0,
                }}
              >
                {isUser ? <User size={14} /> : <Bot size={14} />}
              </div>

              <div
                style={{
                  maxWidth: isMobile ? 'calc(100% - 34px)' : '85%',
                  flex: !isUser && isMobile ? 1 : undefined,
                  minWidth: 0,
                  padding: isMobile ? '0.7rem 0.85rem' : '0.85rem 1.1rem',
                  borderRadius: '1rem',
                  backgroundColor: isUser ? 'rgba(212, 175, 55, 0.12)' : 'rgba(255, 255, 255, 0.04)',
                  border: `1px solid ${isUser ? 'rgba(212, 175, 55, 0.3)' : 'rgba(255, 255, 255, 0.08)'}`,
                  color: '#f8fafc',
                  fontSize: '0.875rem',
                  lineHeight: '1.5',
                  boxShadow: '0 4px 12px rgba(0, 0, 0, 0.2)',
                }}
              >
                {isUser ? (
                  <p style={{ margin: 0, whiteSpace: 'pre-wrap', overflowWrap: 'break-word' }}>{msg.content}</p>
                ) : (
                  <div className="prose prose-invert" style={{ margin: 0, maxWidth: '100%', minWidth: 0 }}>
                    <ResearchMarkdown content={msg.content} scopeId={msg.id} />
                  </div>
                )}
              </div>
            </div>
          );
        })}

        {loading && (
          <div
            style={{
              display: 'flex',
              gap: '0.75rem',
              alignItems: 'center',
              maxWidth: '900px',
              margin: '0 auto 0 0',
            }}
          >
            <div
              style={{
                width: '30px',
                height: '30px',
                borderRadius: '50%',
                backgroundColor: 'rgba(192, 253, 18, 0.2)',
                border: '1px solid #c0fd12',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                color: '#c0fd12',
              }}
            >
              <Zap size={15} className="animate-pulse" />
            </div>
            <div
              style={{
                padding: '0.65rem 1rem',
                borderRadius: '1rem',
                backgroundColor: 'rgba(255, 255, 255, 0.04)',
                border: '1px solid rgba(255, 255, 255, 0.08)',
                color: '#94a3b8',
                fontSize: '0.8rem',
                display: 'flex',
                alignItems: 'center',
                gap: '0.5rem',
              }}
            >
              <span>Nefertiti is thinking...</span>
            </div>
          </div>
        )}
      </main>

      {showScrollToBottom && (
        <button
          type="button"
          onClick={() => {
            mainRef.current?.scrollTo({ top: mainRef.current.scrollHeight, behavior: 'smooth' });
            isNearBottomRef.current = true;
            setShowScrollToBottom(false);
          }}
          style={{
            position: 'absolute',
            right: '0.85rem',
            bottom: '5rem',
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
          }}
        >
          <ArrowDown size={14} />
          <span>Latest</span>
        </button>
      )}

      {/* Suggested Prompts & Input Bar */}
      <footer
        style={{
          padding: isMobile
            ? (isKeyboardOpen
                ? '0.45rem 0.65rem'
                : '0.6rem 0.75rem calc(0.75rem + env(safe-area-inset-bottom, 0px))')
            : '0.85rem 1.25rem 1.25rem 1.25rem',
          borderTop: '1px solid rgba(255, 255, 255, 0.1)',
          backgroundColor: 'rgba(18, 20, 29, 0.98)',
          width: '100%',
          maxWidth: '100%',
          flexShrink: 0,
        }}
      >
        {messages.length <= 2 && !isKeyboardOpen && (
          <div
            style={{
              display: 'flex',
              gap: '0.5rem',
              overflowX: 'auto',
              paddingBottom: '0.65rem',
              scrollbarWidth: 'none',
            }}
          >
            {[
              'What is Nefertiti AI?',
              'How does Nefertiti keep my data secure?',
              'What features are included in Nefertiti?',
              'Write a Python REST API example',
            ].map((prompt, idx) => (
              <button
                key={idx}
                onClick={() => handleSend(prompt)}
                style={{
                  whiteSpace: 'nowrap',
                  padding: '0.4rem 0.75rem',
                  borderRadius: '1rem',
                  backgroundColor: 'rgba(255, 255, 255, 0.05)',
                  border: '1px solid rgba(255, 255, 255, 0.1)',
                  color: '#cbd5e1',
                  fontSize: '0.75rem',
                  cursor: 'pointer',
                  transition: 'all 0.15s ease',
                }}
                onMouseEnter={(e) => {
                  e.currentTarget.style.backgroundColor = 'rgba(192, 253, 18, 0.15)';
                  e.currentTarget.style.borderColor = 'rgba(192, 253, 18, 0.4)';
                  e.currentTarget.style.color = '#c0fd12';
                }}
                onMouseLeave={(e) => {
                  e.currentTarget.style.backgroundColor = 'rgba(255, 255, 255, 0.05)';
                  e.currentTarget.style.borderColor = 'rgba(255, 255, 255, 0.1)';
                  e.currentTarget.style.color = '#cbd5e1';
                }}
              >
                {prompt}
              </button>
            ))}
          </div>
        )}

        <form
          onSubmit={(e) => {
            e.preventDefault();
            handleSend();
          }}
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: '0.5rem',
            backgroundColor: 'rgba(255, 255, 255, 0.06)',
            border: '1px solid rgba(255, 255, 255, 0.12)',
            borderRadius: '0.85rem',
            padding: '0.35rem 0.45rem 0.35rem 0.75rem',
            width: '100%',
            minWidth: 0,
          }}
        >
          <input
            type="text"
            value={input}
            onChange={(e) => setInput(e.target.value)}
            placeholder="Ask Nefertiti AI anything..."
            disabled={loading}
            style={{
              flex: 1,
              minWidth: 0,
              backgroundColor: 'transparent',
              border: 'none',
              outline: 'none',
              color: '#f8fafc',
              fontSize: '16px',
            }}
          />

          <button
            type="submit"
            disabled={!input.trim() || loading}
            aria-label="Send message"
            style={{
              width: '38px',
              height: '38px',
              borderRadius: '0.6rem',
              backgroundColor: input.trim() && !loading ? '#c0fd12' : 'rgba(255, 255, 255, 0.1)',
              color: input.trim() && !loading ? '#08090d' : '#64748b',
              border: 'none',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              cursor: input.trim() && !loading ? 'pointer' : 'not-allowed',
              transition: 'all 0.15s ease',
              flexShrink: 0,
            }}
          >
            <Send size={16} />
          </button>
        </form>
      </footer>
    </div>
  );
}
