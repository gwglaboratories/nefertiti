import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import {
  Activity,
  Bot,
  Check,
  CheckCircle2,
  ChevronDown,
  Globe,
  Kanban,
  KeyRound,
  Loader2,
  MessageSquare,
  Mic,
  MicOff,
  RefreshCw,
  Search,
  Send,
  ShieldCheck,
  Sparkles,
  Tag,
  Trash2,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import { SafeMarkdown } from './SafeMarkdown';
import { isTauriRuntime, SecurityBridge } from '../services/tauri';
import type {
  AppSettings,
  AppTab,
  ChatMessage,
  GoalConfirmationRequest,
  GuardrailDiagnostic,
  HiveConnectionStatus,
  LayaDiagnostic,
  ResearchDiagnostic,
  VoicePipelineStatus,
} from '../types/security';

const TIER_OPTIONS = [
  { id: 'T0', label: 'T0 • Greeting / Pleasantry' },
  { id: 'T1', label: 'T1 • Quick Chat' },
  { id: 'T1.5', label: 'T1.5 • Clarification' },
  { id: 'T2', label: 'T2 • Concise Fact / Summary' },
  { id: 'T2.5', label: 'T2.5 • Deep Research' },
  { id: 'T3', label: 'T3 • Multi-Agent / Code Task' },
];

const TIER_META: Record<string, { label: string; color: string; bg: string; border: string }> = {
  T0: { label: 'Greeting / Pleasantry', color: '#94a3b8', bg: 'rgba(148,163,184,0.16)', border: 'rgba(148,163,184,0.4)' },
  T1: { label: 'Quick Chat', color: '#6ee7b7', bg: 'rgba(52,211,153,0.16)', border: 'rgba(52,211,153,0.4)' },
  'T1.5': { label: 'Clarification', color: '#fde68a', bg: 'rgba(251,191,36,0.16)', border: 'rgba(251,191,36,0.4)' },
  T2: { label: 'Concise Fact / Summary', color: '#38bdf8', bg: 'rgba(56,189,248,0.16)', border: 'rgba(56,189,248,0.42)' },
  'T2.5': { label: 'Deep Research', color: '#c084fc', bg: 'rgba(168,85,247,0.16)', border: 'rgba(168,85,247,0.42)' },
  T3: { label: 'Multi-Agent / Code Task', color: '#c0fd12', bg: 'rgba(192,253,18,0.16)', border: 'rgba(192,253,18,0.45)' },
};

const DIAGNOSTICS_STORAGE_KEY = 'nefertiti_hive_gui_chat_diagnostics';
const TTS_STORAGE_KEY = 'nefertiti_hive_gui_tts_enabled';

function stripMarkdownForSpeech(text: string): string {
  return text
    .replace(/```[\s\S]*?```/g, '')
    .replace(/`[^`]+`/g, '')
    .replace(/#{1,6}\s/g, '')
    .replace(/\|[^\n]*\|/g, ' ')
    .replace(/[-|_]{3,}/g, ' ')
    .replace(/\*\*\*(.+?)\*\*\*/g, '$1')
    .replace(/\*\*(.+?)\*\*/g, '$1')
    .replace(/\*(.+?)\*/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
    .replace(/^[-*+]\s/gm, '')
    .replace(/^\d+\.\s/gm, '')
    .replace(/[>#~]/g, '')
    .replace(/\n{2,}/g, '. ')
    .replace(/\n/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

function splitSpeechChunks(clean: string, maxChars = 240): string[] {
  if (!clean) return [];
  const sentences = clean.split(/(?<=[.!?])\s+/).filter(Boolean);
  const chunks: string[] = [];
  let buf = '';
  for (const s of sentences) {
    if (buf && buf.length + s.length + 1 > maxChars) {
      chunks.push(buf.trim());
      buf = s;
    } else {
      buf = buf ? `${buf} ${s}` : s;
    }
  }
  if (buf.trim()) chunks.push(buf.trim());
  return chunks.length > 0 ? chunks : [clean];
}

function resolveBrowserFemaleVoice(): SpeechSynthesisVoice | null {
  if (typeof window === 'undefined' || !('speechSynthesis' in window)) return null;
  const voices = window.speechSynthesis.getVoices();
  if (!voices || voices.length === 0) return null;
  const isMale = (name: string) =>
    /male|david|mark|george|james|richard|guy|stefan|pablo|daniel|google us english|google uk english/i.test(
      name
    );
  const femaleKeywords = [
    'female',
    'samantha',
    'karen',
    'zira',
    'victoria',
    'fiona',
    'moira',
    'veena',
    'alice',
    'siri',
    'jenny',
    'aria',
    'natasha',
  ];
  return (
    voices.find(
      (v) =>
        v.lang.startsWith('en') &&
        !isMale(v.name) &&
        femaleKeywords.some((kw) => v.name.toLowerCase().includes(kw))
    ) ||
    voices.find((v) => v.lang.startsWith('en') && !isMale(v.name)) ||
    null
  );
}

async function blobToBase64(blob: Blob): Promise<string> {
  const buf = await blob.arrayBuffer();
  const bytes = new Uint8Array(buf);
  let binary = '';
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

function base64ToAudioBlob(base64: string, mimeType: string): Blob {
  const binary = atob(base64);
  const len = binary.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return new Blob([bytes], { type: mimeType });
}

const PipelineDiagnosticsCard: React.FC<{
  laya?: LayaDiagnostic | null;
  research?: ResearchDiagnostic | null;
  guardrail?: GuardrailDiagnostic | null;
  route: string;
}> = ({ laya, research, guardrail, route }) => {
  const meta = laya
    ? TIER_META[laya.tier] ?? {
        label: laya.tier === 'UNAVAILABLE' ? 'Laya Engine Offline' : 'Classified Tier',
        color: '#fca5a5',
        bg: 'rgba(239,68,68,0.14)',
        border: 'rgba(239,68,68,0.38)',
      }
    : null;
  const sortedProbs = laya
    ? Object.entries(laya.probabilities ?? {}).sort((a, b) => b[1] - a[1])
    : [];

  return (
    <div
      style={{
        marginTop: '0.65rem',
        padding: '0.6rem 0.75rem',
        borderRadius: '0.6rem',
        background: '#080c16',
        border: '1px solid rgba(148,163,184,0.2)',
        fontSize: '0.73rem',
        color: '#cbd5e1',
        display: 'flex',
        flexDirection: 'column',
        gap: '0.5rem',
      }}
    >
      {/* 1. Laya Decision Engine Row */}
      {laya && meta && (
        <>
          <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '0.45rem' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', flexWrap: 'wrap' }}>
              <Activity size={13} color="#38bdf8" />
              <span style={{ fontWeight: 700, color: '#94a3b8', letterSpacing: '0.03em', textTransform: 'uppercase', fontSize: '0.67rem' }}>
                Laya Raw
              </span>
              <span
                className="pill"
                style={{
                  fontSize: '0.68rem',
                  fontWeight: 700,
                  color: meta.color,
                  background: meta.bg,
                  border: `1px solid ${meta.border}`,
                }}
              >
                {laya.tier} · {meta.label}
              </span>
              {!laya.error && (
                <span style={{ fontFamily: 'ui-monospace, monospace', color: '#e2e8f0' }}>
                  {(laya.confidence * 100).toFixed(1)}% conf
                </span>
              )}
            </div>
            <div style={{ display: 'flex', gap: '0.55rem', fontFamily: 'ui-monospace, monospace', fontSize: '0.68rem', color: '#94a3b8' }}>
              {!laya.error && <span>src: {laya.source}</span>}
              {!laya.error && <span>{laya.inference_ms.toFixed(1)} ms</span>}
              <span>route: {route}</span>
            </div>
          </div>

          {laya.error ? (
            <div style={{ color: '#fca5a5', fontSize: '0.72rem' }}>{laya.error}</div>
          ) : (
            sortedProbs.length > 0 && (
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(110px, 1fr))', gap: '0.35rem 0.65rem' }}>
                {sortedProbs.map(([tier, prob]) => {
                  const pct = Math.max(0, Math.min(100, prob * 100));
                  const isWinner = tier === laya.tier;
                  return (
                    <div key={tier} style={{ display: 'flex', flexDirection: 'column', gap: '0.18rem' }}>
                      <div style={{ display: 'flex', justifyContent: 'space-between', fontFamily: 'ui-monospace, monospace', fontSize: '0.67rem' }}>
                        <span style={{ color: isWinner ? meta.color : '#94a3b8', fontWeight: isWinner ? 700 : 500 }}>
                          {tier}
                        </span>
                        <span style={{ color: isWinner ? '#f8fafc' : '#64748b' }}>{pct.toFixed(1)}%</span>
                      </div>
                      <div style={{ height: '4px', borderRadius: '999px', background: '#1e293b', overflow: 'hidden' }}>
                        <div
                          style={{
                            height: '100%',
                            width: `${Math.max(pct, pct > 0 ? 3 : 0)}%`,
                            background: isWinner ? meta.color : '#475569',
                          }}
                        />
                      </div>
                    </div>
                  );
                })}
              </div>
            )
          )}
        </>
      )}

      {/* 2. Research API Row */}
      {research && (
        <div
          style={{
            paddingTop: laya ? '0.45rem' : 0,
            borderTop: laya ? '1px solid rgba(148,163,184,0.12)' : 'none',
            display: 'flex',
            flexDirection: 'column',
            gap: '0.3rem',
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '0.45rem' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', flexWrap: 'wrap' }}>
              <Globe size={13} color={research.invoked ? '#38bdf8' : '#94a3b8'} />
              <span style={{ fontWeight: 700, color: '#94a3b8', letterSpacing: '0.03em', textTransform: 'uppercase', fontSize: '0.67rem' }}>
                Research API
              </span>
              <span
                className="pill"
                style={{
                  fontSize: '0.67rem',
                  color: research.invoked ? '#38bdf8' : '#cbd5e1',
                  background: research.invoked ? 'rgba(56,189,248,0.15)' : 'rgba(148,163,184,0.15)',
                  border: `1px solid ${research.invoked ? 'rgba(56,189,248,0.4)' : 'rgba(148,163,184,0.35)'}`,
                }}
              >
                {research.mode === 'skipped_offline'
                  ? 'SKIPPED (Web Research OFF)'
                  : `${research.mode.toUpperCase()} · ${research.sources_count} source(s)`}
              </span>
            </div>
            {research.invoked && (
              <span style={{ fontFamily: 'ui-monospace, monospace', fontSize: '0.68rem', color: '#94a3b8' }}>
                {research.search_time_ms.toFixed(0)} ms
              </span>
            )}
          </div>
          {research.error && <div style={{ color: '#fca5a5', fontSize: '0.71rem' }}>{research.error}</div>}
          {research.sources.length > 0 && (
            <div style={{ display: 'flex', flexDirection: 'column', gap: '0.15rem', paddingLeft: '0.2rem', fontSize: '0.7rem', color: '#94a3b8' }}>
              {research.sources.slice(0, 4).map((s, idx) => (
                <div key={idx} style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                  • <strong style={{ color: '#cbd5e1' }}>{s.title}</strong> ({s.source})
                  {s.url ? (
                    <>
                      {' — '}
                      <a
                        href={s.url}
                        onClick={(e) => {
                          e.preventDefault();
                          SecurityBridge.openExternalUrl(s.url).catch(() => {});
                        }}
                        style={{ color: '#38bdf8', textDecoration: 'underline' }}
                      >
                        {s.url}
                      </a>
                    </>
                  ) : null}
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* 3. Guardrails Row */}
      {guardrail && (
        <div
          style={{
            paddingTop: laya || research ? '0.45rem' : 0,
            borderTop: laya || research ? '1px solid rgba(148,163,184,0.12)' : 'none',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            flexWrap: 'wrap',
            gap: '0.45rem',
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', flexWrap: 'wrap' }}>
            <ShieldCheck size={13} color={guardrail.status === 'PASSED' ? '#4ade80' : '#fbbf24'} />
            <span style={{ fontWeight: 700, color: '#94a3b8', letterSpacing: '0.03em', textTransform: 'uppercase', fontSize: '0.67rem' }}>
              Guardrails
            </span>
            <span
              className="pill"
              style={{
                fontSize: '0.67rem',
                color: guardrail.status === 'PASSED' ? '#4ade80' : '#fde68a',
                background: guardrail.status === 'PASSED' ? 'rgba(34,197,94,0.14)' : 'rgba(251,191,36,0.14)',
                border: `1px solid ${guardrail.status === 'PASSED' ? 'rgba(34,197,94,0.4)' : 'rgba(251,191,36,0.4)'}`,
              }}
            >
              {guardrail.status}
              {guardrail.retried ? ' (Refined)' : ''}
            </span>
          </div>
          <span style={{ fontFamily: 'ui-monospace, monospace', fontSize: '0.68rem', color: '#94a3b8' }}>
            {guardrail.execution_time_ms.toFixed(0)} ms
          </span>
        </div>
      )}
    </div>
  );
};

const TierFeedbackBar: React.FC<{
  message: ChatMessage;
  userPrompt?: string;
}> = ({ message, userPrompt }) => {
  const currentTier = (message.tier || message.laya_diagnostic?.tier || 'T1').trim().toUpperCase();
  const [selectedTier, setSelectedTier] = useState<string>(currentTier);
  const [status, setStatus] = useState<'idle' | 'submitting' | 'confirmed' | 'corrected' | 'error'>('idle');
  const [errMsg, setErrMsg] = useState<string | null>(null);

  useEffect(() => {
    if (status === 'idle') {
      setSelectedTier(currentTier);
    }
  }, [currentTier, status]);

  const submitTierClassification = async (chosenTier: string, forcedRating?: number) => {
    const isCorrection = chosenTier !== currentTier;
    const rating = forcedRating !== undefined ? forcedRating : isCorrection ? -1 : 1;
    setStatus('submitting');
    setErrMsg(null);
    setSelectedTier(chosenTier);

    try {
      const targetPrompt =
        userPrompt || message.original_content || message.content.slice(0, 150);
      await SecurityBridge.layaSubmitFeedback({
        query: targetPrompt,
        predicted_tier: currentTier,
        confidence: message.laya_diagnostic?.confidence ?? 0.85,
        rating,
        corrected_tier: chosenTier,
        feedback_notes: isCorrection
          ? `User reclassified tier from ${currentTier} to ${chosenTier}`
          : `User confirmed ${currentTier} classification`,
      });
      setStatus(isCorrection ? 'corrected' : 'confirmed');
    } catch (err: unknown) {
      setErrMsg(err instanceof Error ? err.message : String(err));
      setStatus('error');
    }
  };

  return (
    <div
      style={{
        marginTop: '0.65rem',
        paddingTop: '0.5rem',
        borderTop: '1px solid rgba(255, 255, 255, 0.08)',
        display: 'flex',
        flexWrap: 'wrap',
        alignItems: 'center',
        justifyContent: 'space-between',
        gap: '0.5rem',
        fontSize: '0.74rem',
      }}
    >
      <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', flexWrap: 'wrap' }}>
        <span style={{ opacity: 0.7, fontSize: '0.71rem', display: 'flex', alignItems: 'center', gap: '0.28rem', color: '#94a3b8' }}>
          <Tag size={12} color="#c0fd12" />
          <span>Tier:</span>
        </span>

        <div style={{ position: 'relative', display: 'inline-flex', alignItems: 'center' }}>
          <select
            value={selectedTier}
            onChange={(e) => submitTierClassification(e.target.value)}
            disabled={status === 'submitting'}
            title="Verify or correct the Tier classification to train Laya locally"
            style={{
              appearance: 'none',
              WebkitAppearance: 'none',
              MozAppearance: 'none',
              background: '#0b0f19',
              border: `1px solid ${
                status === 'corrected'
                  ? 'rgba(192, 253, 18, 0.6)'
                  : status === 'confirmed'
                    ? 'rgba(34, 197, 94, 0.5)'
                    : 'rgba(148, 163, 184, 0.28)'
              }`,
              color: '#f8fafc',
              padding: '0.22rem 1.55rem 0.22rem 0.55rem',
              borderRadius: '0.4rem',
              fontSize: '0.72rem',
              fontWeight: 600,
              cursor: status === 'submitting' ? 'wait' : 'pointer',
              outline: 'none',
            }}
          >
            {TIER_OPTIONS.map((t) => (
              <option key={t.id} value={t.id} style={{ background: '#0b0f19', color: '#f8fafc' }}>
                {t.id === currentTier ? `${t.label} (Current)` : t.label}
              </option>
            ))}
          </select>
          <ChevronDown
            size={12}
            style={{
              position: 'absolute',
              right: '0.4rem',
              pointerEvents: 'none',
              color: status === 'corrected' ? '#c0fd12' : '#94a3b8',
            }}
          />
        </div>

        {(status === 'idle' || status === 'error') && (
          <button
            type="button"
            onClick={() => submitTierClassification(currentTier, 1)}
            title="Confirm that the predicted tier classification is correct"
            style={{
              background: 'rgba(255, 255, 255, 0.05)',
              border: '1px solid rgba(255, 255, 255, 0.16)',
              color: '#cbd5e1',
              borderRadius: '0.38rem',
              padding: '0.2rem 0.52rem',
              cursor: 'pointer',
              display: 'inline-flex',
              alignItems: 'center',
              gap: '0.25rem',
              fontSize: '0.7rem',
            }}
          >
            <Check size={11} />
            <span>Confirm Tier</span>
          </button>
        )}

        {status === 'submitting' && (
          <span style={{ fontSize: '0.7rem', color: '#94a3b8', display: 'inline-flex', alignItems: 'center', gap: '0.25rem' }}>
            <RefreshCw size={11} className="animate-spin" /> Saving...
          </span>
        )}

        {status === 'confirmed' && (
          <span style={{ display: 'inline-flex', alignItems: 'center', gap: '0.25rem', fontSize: '0.7rem', color: '#4ade80', fontWeight: 500 }}>
            <Check size={12} /> Confirmed as {currentTier}
          </span>
        )}

        {status === 'corrected' && (
          <span style={{ display: 'inline-flex', alignItems: 'center', gap: '0.25rem', fontSize: '0.7rem', color: '#c0fd12', fontWeight: 500 }}>
            <Check size={12} /> Reclassified to {selectedTier} (Logged for training)
          </span>
        )}

        {status === 'error' && errMsg && (
          <span style={{ fontSize: '0.7rem', color: '#fca5a5' }}>{errMsg}</span>
        )}
      </div>
    </div>
  );
};

interface Props {
  settings: AppSettings;
  hiveStatus: HiveConnectionStatus;
  onToggleWebResearch: (enabled: boolean) => void;
  onGoalCommitted: (count: number) => void;
  onNavigate: (tab: AppTab) => void;
}

export const ChatPanel: React.FC<Props> = ({
  settings,
  hiveStatus,
  onToggleWebResearch,
  onGoalCommitted,
  onNavigate,
}) => {
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [input, setInput] = useState('');
  const [sending, setSending] = useState(false);
  const [committingId, setCommittingId] = useState<string | null>(null);
  const [committedGoals, setCommittedGoals] = useState<Record<string, number>>({});
  const [showDiagnostics, setShowDiagnostics] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem(DIAGNOSTICS_STORAGE_KEY) === 'true';
    } catch {
      return false;
    }
  });
  const [ttsEnabled, setTtsEnabledState] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem(TTS_STORAGE_KEY) === 'true';
    } catch {
      return false;
    }
  });
  const [sttState, setSttState] = useState<'idle' | 'listening' | 'transcribing'>('idle');
  const [voiceStatus, setVoiceStatus] = useState<VoicePipelineStatus | null>(null);
  const [error, setError] = useState<string | null>(null);

  const endRef = useRef<HTMLDivElement | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const ttsEnabledRef = useRef(ttsEnabled);
  const voiceStatusRef = useRef<VoicePipelineStatus | null>(null);
  const ttsQueueRef = useRef<string[]>([]);
  const ttsPlayingRef = useRef(false);
  const currentAudioRef = useRef<HTMLAudioElement | null>(null);
  const spokenMsgIdsRef = useRef<Set<string>>(new Set());

  // STT Refs
  const mediaRecorderRef = useRef<MediaRecorder | null>(null);
  const mediaStreamRef = useRef<MediaStream | null>(null);
  const audioChunksRef = useRef<Blob[]>([]);
  const audioCtxRef = useRef<AudioContext | null>(null);
  const silenceTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const maxTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const animFrameRef = useRef<number | null>(null);
  const recognitionRef = useRef<any>(null);
  const sttCancelledRef = useRef(false);
  const sendRef = useRef<(textOverride?: string, confirmed?: boolean) => Promise<void>>(async () => {});

  useEffect(() => {
    ttsEnabledRef.current = ttsEnabled;
  }, [ttsEnabled]);

  useEffect(() => {
    voiceStatusRef.current = voiceStatus;
  }, [voiceStatus]);

  // Auto-size composer textarea like old cloud GUI
  useLayoutEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 120)}px`;
  }, [input]);

  const stopTtsPlayback = useCallback(() => {
    ttsQueueRef.current = [];
    ttsPlayingRef.current = false;
    if (currentAudioRef.current) {
      currentAudioRef.current.pause();
      currentAudioRef.current = null;
    }
    if (typeof window !== 'undefined' && 'speechSynthesis' in window) {
      try {
        window.speechSynthesis.cancel();
      } catch {
        // ignore
      }
    }
  }, []);

  const speakWithBrowserFallback = useCallback((chunk: string): Promise<void> => {
    return new Promise((resolve) => {
      if (typeof window === 'undefined' || !('speechSynthesis' in window)) {
        resolve();
        return;
      }
      try {
        const utterance = new SpeechSynthesisUtterance(chunk);
        utterance.rate = 1.0;
        utterance.pitch = 1.12;
        const voice = resolveBrowserFemaleVoice();
        if (voice) utterance.voice = voice;
        utterance.onend = () => resolve();
        utterance.onerror = () => resolve();
        window.speechSynthesis.speak(utterance);
      } catch {
        resolve();
      }
    });
  }, []);

  const drainTtsQueue = useCallback(async () => {
    if (ttsPlayingRef.current) return;
    ttsPlayingRef.current = true;
    try {
      while (ttsEnabledRef.current && ttsQueueRef.current.length > 0) {
        const chunk = ttsQueueRef.current.shift()!;
        let playedLocal = false;

        if (isTauriRuntime()) {
          try {
            const res = await SecurityBridge.audioTtsSynthesize(
              chunk,
              settings.tts_voice || 'expr-voice-2-f',
              1.0
            );
            if (!ttsEnabledRef.current) break;
            const blob = base64ToAudioBlob(res.audio_base64, res.mime_type || 'audio/wav');
            const url = URL.createObjectURL(blob);
            await new Promise<void>((resolve) => {
              const audio = new Audio(url);
              currentAudioRef.current = audio;
              const finish = () => {
                URL.revokeObjectURL(url);
                if (currentAudioRef.current === audio) currentAudioRef.current = null;
                resolve();
              };
              audio.onended = finish;
              audio.onerror = finish;
              audio.play().catch(finish);
            });
            playedLocal = true;
          } catch {
            // Local KittenTTS unavailable — fall back seamlessly to Web Speech API
            playedLocal = false;
          }
        }

        if (!playedLocal && ttsEnabledRef.current) {
          await speakWithBrowserFallback(chunk);
        }
      }
    } finally {
      ttsPlayingRef.current = false;
    }
  }, [settings.tts_voice, speakWithBrowserFallback]);

  const speakAssistantReply = useCallback(
    (msg: ChatMessage) => {
      if (!ttsEnabledRef.current) return;
      if (msg.role !== 'assistant' || msg.is_confirmation) return;
      if (msg.route === 'research_pending' || msg.route === 't3_delegating') return;
      const dedupKey = `${msg.id}:${msg.content.length}`;
      if (spokenMsgIdsRef.current.has(dedupKey)) return;
      spokenMsgIdsRef.current.add(dedupKey);

      const clean = stripMarkdownForSpeech(msg.content);
      if (!clean) return;
      stopTtsPlayback();
      ttsQueueRef.current = splitSpeechChunks(clean);
      drainTtsQueue();
    },
    [drainTtsQueue, stopTtsPlayback]
  );

  const toggleTts = () => {
    setTtsEnabledState((prev) => {
      const next = !prev;
      ttsEnabledRef.current = next;
      try {
        window.localStorage.setItem(TTS_STORAGE_KEY, String(next));
      } catch {
        // ignore
      }
      if (!next) {
        stopTtsPlayback();
      }
      return next;
    });
  };

  const toggleDiagnostics = () => {
    setShowDiagnostics((prev) => {
      const next = !prev;
      try {
        window.localStorage.setItem(DIAGNOSTICS_STORAGE_KEY, String(next));
      } catch {
        // ignore
      }
      return next;
    });
  };

  const cleanupSttSensors = useCallback(() => {
    if (silenceTimerRef.current) {
      clearTimeout(silenceTimerRef.current);
      silenceTimerRef.current = null;
    }
    if (maxTimerRef.current) {
      clearTimeout(maxTimerRef.current);
      maxTimerRef.current = null;
    }
    if (animFrameRef.current) {
      cancelAnimationFrame(animFrameRef.current);
      animFrameRef.current = null;
    }
    if (audioCtxRef.current) {
      audioCtxRef.current.close().catch(() => {});
      audioCtxRef.current = null;
    }
    if (recognitionRef.current) {
      try {
        recognitionRef.current.abort();
      } catch {
        // ignore
      }
      recognitionRef.current = null;
    }
  }, []);

  const stopStt = useCallback(
    (cancel = false) => {
      sttCancelledRef.current = cancel;
      cleanupSttSensors();
      if (mediaRecorderRef.current && mediaRecorderRef.current.state === 'recording') {
        try {
          mediaRecorderRef.current.stop();
        } catch {
          // ignore
        }
      } else {
        if (mediaStreamRef.current) {
          mediaStreamRef.current.getTracks().forEach((t) => t.stop());
          mediaStreamRef.current = null;
        }
        setSttState('idle');
      }
    },
    [cleanupSttSensors]
  );

  const startStt = useCallback(async () => {
    if (sttState !== 'idle') {
      // Second tap while listening stops recording and transcribes immediately
      stopStt(false);
      return;
    }

    setError(null);
    stopTtsPlayback();
    sttCancelledRef.current = false;

    // Refresh voice pipeline availability before recording
    let latestVoice = voiceStatusRef.current;
    if (isTauriRuntime()) {
      latestVoice = await SecurityBridge.audioVoiceStatus().catch(() => latestVoice);
      if (latestVoice) setVoiceStatus(latestVoice);
    }

    const preferLocalParakeet = Boolean(latestVoice?.stt_ready && isTauriRuntime());
    const SpeechRecognitionCtor =
      (window as any).SpeechRecognition || (window as any).webkitSpeechRecognition;

    // 1. Primary local path: MediaRecorder + RMS VAD -> Local Parakeet STT (127.0.0.1:8006)
    if (preferLocalParakeet || !SpeechRecognitionCtor) {
      if (!navigator.mediaDevices?.getUserMedia) {
        setError('Microphone capture is unavailable in this environment.');
        return;
      }
      try {
        const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
        mediaStreamRef.current = stream;
        audioChunksRef.current = [];

        const preferredMime = MediaRecorder.isTypeSupported('audio/webm;codecs=opus')
          ? 'audio/webm;codecs=opus'
          : MediaRecorder.isTypeSupported('audio/webm')
            ? 'audio/webm'
            : '';
        const recorder = preferredMime
          ? new MediaRecorder(stream, { mimeType: preferredMime })
          : new MediaRecorder(stream);
        mediaRecorderRef.current = recorder;

        const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
        if (AudioCtx) {
          const audioCtx = new AudioCtx();
          if (audioCtx.state === 'suspended') {
            await audioCtx.resume().catch(() => {});
          }
          audioCtxRef.current = audioCtx;
          const source = audioCtx.createMediaStreamSource(stream);
          const analyser = audioCtx.createAnalyser();
          analyser.fftSize = 512;
          source.connect(analyser);

          const floatData = new Float32Array(analyser.fftSize);
          let speechDetected = false;
          let frameCount = 0;
          let baselineRms = 0.005;

          const checkLevel = () => {
            analyser.getFloatTimeDomainData(floatData);
            let sumSquares = 0;
            for (let i = 0; i < floatData.length; i++) {
              sumSquares += floatData[i] * floatData[i];
            }
            const rms = Math.sqrt(sumSquares / floatData.length);
            if (frameCount < 10) {
              baselineRms = (baselineRms * frameCount + rms) / (frameCount + 1);
              frameCount++;
            }
            const threshold = Math.max(0.008, baselineRms + 0.006);
            if (rms > threshold) {
              speechDetected = true;
              if (silenceTimerRef.current) {
                clearTimeout(silenceTimerRef.current);
                silenceTimerRef.current = null;
              }
            } else if (speechDetected && !silenceTimerRef.current) {
              silenceTimerRef.current = setTimeout(() => {
                if (mediaRecorderRef.current && mediaRecorderRef.current.state === 'recording') {
                  mediaRecorderRef.current.stop();
                }
              }, 650);
            }
            if (mediaRecorderRef.current && mediaRecorderRef.current.state === 'recording') {
              animFrameRef.current = requestAnimationFrame(checkLevel);
            }
          };
          animFrameRef.current = requestAnimationFrame(checkLevel);
        }

        maxTimerRef.current = setTimeout(() => {
          if (mediaRecorderRef.current && mediaRecorderRef.current.state === 'recording') {
            mediaRecorderRef.current.stop();
          }
        }, 12000);

        recorder.ondataavailable = (ev) => {
          if (ev.data.size > 0) audioChunksRef.current.push(ev.data);
        };

        recorder.onstop = async () => {
          cleanupSttSensors();
          if (mediaStreamRef.current) {
            mediaStreamRef.current.getTracks().forEach((t) => t.stop());
            mediaStreamRef.current = null;
          }
          mediaRecorderRef.current = null;

          if (sttCancelledRef.current || audioChunksRef.current.length === 0) {
            setSttState('idle');
            return;
          }

          setSttState('transcribing');
          try {
            const mime = recorder.mimeType || 'audio/webm';
            const blob = new Blob(audioChunksRef.current, { type: mime });
            const base64 = await blobToBase64(blob);
            const ext = mime.includes('ogg') ? 'ogg' : mime.includes('wav') ? 'wav' : 'webm';
            const res = await SecurityBridge.audioSttTranscribe(
              base64,
              `recording.${ext}`,
              mime.split(';')[0]
            );
            const transcript = res.text.trim();
            setSttState('idle');
            if (transcript) {
              await sendRef.current(transcript, false);
            }
          } catch (e: unknown) {
            setSttState('idle');
            setError(
              e instanceof Error
                ? `Voice transcription failed: ${e.message}`
                : 'Voice transcription failed. Check Local STT service in Settings.'
            );
          }
        };

        recorder.start();
        setSttState('listening');
        return;
      } catch (e: unknown) {
        cleanupSttSensors();
        setSttState('idle');
        setError(
          e instanceof Error ? `Microphone access failed: ${e.message}` : 'Microphone access denied.'
        );
        return;
      }
    }

    // 2. Fallback: Native Browser SpeechRecognition API
    try {
      const recognition = new SpeechRecognitionCtor();
      recognitionRef.current = recognition;
      recognition.continuous = false;
      recognition.interimResults = true;
      recognition.lang = navigator.language || 'en-US';

      let latestTranscript = '';
      let sent = false;

      const flush = (txt: string) => {
        if (sent) return;
        const clean = txt.trim();
        if (!clean) return;
        sent = true;
        cleanupSttSensors();
        setSttState('idle');
        sendRef.current(clean, false).catch(() => {});
      };

      recognition.onstart = () => setSttState('listening');
      recognition.onresult = (event: any) => {
        const last = event.results?.[event.results.length - 1];
        const text = last?.[0]?.transcript || '';
        if (text.trim()) {
          latestTranscript = text.trim();
          if (last.isFinal) {
            flush(latestTranscript);
          } else {
            if (silenceTimerRef.current) clearTimeout(silenceTimerRef.current);
            silenceTimerRef.current = setTimeout(() => flush(latestTranscript), 450);
          }
        }
      };
      recognition.onend = () => {
        if (!sent && latestTranscript && !sttCancelledRef.current) {
          flush(latestTranscript);
        } else {
          setSttState('idle');
        }
      };
      recognition.onerror = (ev: any) => {
        if (ev.error !== 'aborted' && ev.error !== 'no-speech') {
          setError(`Speech recognition error: ${ev.error}`);
        }
        setSttState('idle');
      };
      recognition.start();
    } catch (e: unknown) {
      setSttState('idle');
      setError(e instanceof Error ? e.message : 'Speech recognition could not start.');
    }
  }, [cleanupSttSensors, stopStt, stopTtsPlayback, sttState]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    const unlisteners: Array<() => void> = [];

    const refreshHistory = async (speakLatest = false) => {
      try {
        const hist = await SecurityBridge.chatGetHistory();
        if (!active) return;
        setMessages(hist);
        if (speakLatest && hist.length > 0) {
          const last = hist[hist.length - 1];
          if (last.role === 'assistant') {
            speakAssistantReply(last);
          }
        }
      } catch {
        // ignore
      }
    };

    refreshHistory(false);
    SecurityBridge.audioVoiceStatus()
      .then((vs) => {
        if (active) setVoiceStatus(vs);
      })
      .catch(() => {});

    (async () => {
      const u1 = await SecurityBridge.onCloudJobUpdated((upd) => {
        if (active && upd.is_final_job_result) {
          refreshHistory(true);
        }
      }).catch(() => null);
      if (u1) unlisteners.push(u1);

      const u2 = await SecurityBridge.onChatMessageUpdated((msg) => {
        if (!active) return;
        refreshHistory(false);
        speakAssistantReply(msg);
      }).catch(() => null);
      if (u2) unlisteners.push(u2);
    })();

    return () => {
      active = false;
      unlisteners.forEach((fn) => fn());
      stopTtsPlayback();
      stopStt(true);
    };
  }, [speakAssistantReply, stopStt, stopTtsPlayback]);

  useEffect(() => {
    try {
      endRef.current?.scrollIntoView({ behavior: 'smooth' });
    } catch {
      endRef.current?.scrollIntoView();
    }
  }, [messages.length, messages[messages.length - 1]?.content]);

  const send = useCallback(
    async (textOverride?: string, confirmed = false) => {
      const text = (textOverride ?? input).trim();
      if (!text || sending) return;
      setSending(true);
      setError(null);
      if (textOverride === undefined) {
        setInput('');
      }
      stopTtsPlayback();
      try {
        if (!isTauriRuntime()) {
          throw new Error('Launch via the native Nefertiti Hive GUI binary to chat.');
        }
        const reply = await SecurityBridge.chatSendMessage(text, {
          confirmed,
          forceHiveGoal: false,
          includeDiagnostics: showDiagnostics,
        });
        const updated = await SecurityBridge.chatGetHistory();
        setMessages(updated);
        if (reply.message.route === 't3_delegating') {
          onGoalCommitted(1);
        } else {
          speakAssistantReply(reply.message);
        }
      } catch (e: unknown) {
        setError(e instanceof Error ? e.message : String(e));
        if (textOverride === undefined) {
          setInput(text);
        }
      } finally {
        setSending(false);
      }
    },
    [input, onGoalCommitted, sending, showDiagnostics, speakAssistantReply, stopTtsPlayback]
  );

  useEffect(() => {
    sendRef.current = send;
  }, [send]);

  const handleDismissConfirmation = async (messageId: string) => {
    if (!isTauriRuntime()) return;
    await SecurityBridge.chatDismissConfirmation(messageId).catch(() => {});
    const updated = await SecurityBridge.chatGetHistory().catch(() => []);
    setMessages(updated);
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
    stopTtsPlayback();
    if (isTauriRuntime()) {
      await SecurityBridge.chatClearHistory();
    }
    setMessages([]);
  };

  const isPaid = hiveStatus.connected && hiveStatus.paid_plan_enabled && !hiveStatus.local_only_mode;
  const webResearchActive = isPaid || settings.web_research_enabled;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '0.85rem', height: 'calc(100vh - 3.2rem)' }}>
      {/* Header Bar */}
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.75rem' }}>
        <div>
          <h1 style={{ margin: 0, fontSize: '1.35rem', display: 'flex', alignItems: 'center', gap: '0.5rem', flexWrap: 'wrap' }}>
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
            {voiceStatus && (voiceStatus.tts_ready || voiceStatus.stt_ready) && (
              <span
                className="pill"
                style={{
                  background: 'rgba(192,253,18,0.12)',
                  border: '1px solid rgba(192,253,18,0.35)',
                  color: '#c0fd12',
                  fontSize: '0.68rem',
                }}
                title={`TTS: ${voiceStatus.tts_ready ? voiceStatus.tts_model || 'KittenTTS' : 'Browser fallback'} | STT: ${voiceStatus.stt_ready ? voiceStatus.stt_model || 'Parakeet' : 'Browser fallback'}`}
              >
                ● VOICE {voiceStatus.tts_ready && voiceStatus.stt_ready ? 'TTS + STT' : voiceStatus.tts_ready ? 'TTS' : 'STT'}
              </span>
            )}
          </h1>
          <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.82rem' }}>
            {isPaid
              ? 'Encrypted Hive chat with Laya tier routing, live Research API, Tier 3 confirmation, and voice pipeline'
              : 'Private local Hive chat with Laya tier routing, optional Research API, Tier 3 confirmation, and local voice'}
          </p>
        </div>

        <div style={{ display: 'flex', gap: '0.5rem', alignItems: 'center', flexWrap: 'wrap' }}>
          <button
            type="button"
            className={`btn ${webResearchActive ? 'btn-lime' : ''}`}
            onClick={() => onToggleWebResearch(!settings.web_research_enabled)}
            aria-pressed={webResearchActive}
            title="When ON (or when Cloud Plan is connected), Tier 2 / Tier 2.5 queries automatically query the Research API for live grounded sources."
          >
            <Globe size={14} />
            <span>Web Research: {webResearchActive ? 'ON' : 'OFF'}</span>
          </button>
          <button
            type="button"
            className={`btn ${showDiagnostics ? 'btn-lime' : ''}`}
            onClick={toggleDiagnostics}
            aria-pressed={showDiagnostics}
            title="Show raw Laya probabilities, Research API sources, and Guardrails metrics for each reply"
          >
            <Activity size={14} />
            <span>Diagnostics: {showDiagnostics ? 'ON' : 'OFF'}</span>
          </button>
          <button className="btn" onClick={handleClear} disabled={messages.length === 0}>
            <Trash2 size={14} />
            <span>Clear Chat</span>
          </button>
        </div>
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
            display: 'flex',
            justifyContent: 'space-between',
            alignItems: 'center',
            gap: '0.5rem',
          }}
        >
          <span>{error}</span>
          <button
            type="button"
            onClick={() => setError(null)}
            style={{ background: 'none', border: 'none', color: '#fca5a5', cursor: 'pointer', display: 'flex' }}
          >
            <X size={14} />
          </button>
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
            <div style={{ fontWeight: 700, fontSize: '1.05rem', color: '#c0fd12', marginBottom: '0.35rem' }}>
              Ready to serve the Hive
            </div>
            <p style={{ fontSize: '0.84rem', lineHeight: 1.5, margin: 0 }}>
              Awaiting instructions. Laya automatically routes quick chat (T1), clarifying questions (T1.5), live
              research (T2/T2.5), and multi-agent tasks (T3 with confirmation). Use the mic or speaker icons below
              for local STT/TTS voice.
            </p>
          </div>
        ) : (
          messages.map((m, idx) => {
            const isUser = m.role === 'user';
            const isPending = m.route === 'research_pending' || m.route === 't3_delegating';
            const resolvedTier = (m.tier || m.laya_diagnostic?.tier || '').trim().toUpperCase();
            const tierMeta = resolvedTier ? TIER_META[resolvedTier] : undefined;
            const prevMsg = idx > 0 ? messages[idx - 1] : null;
            const precedingUserPrompt =
              prevMsg && prevMsg.role === 'user' ? prevMsg.content : m.original_content || undefined;
            const proposal = m.goal_proposal;
            const committedCount = proposal ? committedGoals[proposal.goal_id] : undefined;

            return (
              <div
                key={m.id}
                style={{
                  alignSelf: isUser ? 'flex-end' : 'flex-start',
                  maxWidth: '86%',
                  padding: '0.8rem 1rem',
                  borderRadius: '0.85rem',
                  background: isUser ? 'rgba(192,253,18,0.12)' : '#121826',
                  border: `1px solid ${isUser ? 'rgba(192,253,18,0.35)' : 'rgba(148,163,184,0.18)'}`,
                }}
              >
                {/* Header */}
                <div
                  style={{
                    display: 'flex',
                    justifyContent: 'space-between',
                    alignItems: 'center',
                    gap: '1rem',
                    fontSize: '0.72rem',
                    color: '#94a3b8',
                    marginBottom: '0.38rem',
                    flexWrap: 'wrap',
                  }}
                >
                  <strong
                    style={{
                      color: isUser ? '#c0fd12' : '#38bdf8',
                      display: 'flex',
                      alignItems: 'center',
                      gap: '0.42rem',
                      flexWrap: 'wrap',
                    }}
                  >
                    {!isUser && (
                      resolvedTier === 'T2' || resolvedTier === 'T2.5' ? (
                        <Search size={13} color={tierMeta?.color || '#38bdf8'} />
                      ) : (
                        <Bot size={13} color={tierMeta?.color || '#38bdf8'} />
                      )
                    )}
                    <span>{isUser ? 'You' : m.agent_name || 'NefertitiAI'}</span>
                    {!isUser && resolvedTier && tierMeta && (
                      <span
                        className="pill"
                        style={{
                          fontSize: '0.64rem',
                          fontWeight: 700,
                          color: tierMeta.color,
                          background: tierMeta.bg,
                          border: `1px solid ${tierMeta.border}`,
                        }}
                      >
                        {resolvedTier}
                      </span>
                    )}
                    {isPending && (
                      <span
                        className="pill"
                        style={{
                          fontSize: '0.64rem',
                          background: 'rgba(56,189,248,0.16)',
                          border: '1px solid rgba(56,189,248,0.4)',
                          color: '#38bdf8',
                          display: 'inline-flex',
                          alignItems: 'center',
                          gap: '0.28rem',
                        }}
                      >
                        <Loader2 size={11} className="animate-spin" />
                        <span>{m.route === 'research_pending' ? 'Researching...' : 'Working...'}</span>
                      </span>
                    )}
                    {(m.route === 'cloud_final_result' || m.route === 't3_local_result') && (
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
                  </strong>
                  <span>{new Date(m.timestamp).toLocaleTimeString()}</span>
                </div>

                {/* Body */}
                {isUser ? (
                  <div style={{ whiteSpace: 'pre-wrap', fontSize: '0.86rem', lineHeight: 1.52, color: '#f1f5f9' }}>
                    {m.content}
                  </div>
                ) : (
                  <>
                    <SafeMarkdown content={m.content} />

                    {/* Tier 3 Confirmation Gate (exact old cloud GUI Proceed flow) */}
                    {m.is_confirmation && (
                      <div style={{ marginTop: '0.75rem', display: 'flex', gap: '0.55rem', flexWrap: 'wrap' }}>
                        <button
                          type="button"
                          className="btn btn-lime"
                          disabled={sending}
                          onClick={() => send(m.original_content || precedingUserPrompt || '', true)}
                        >
                          <Sparkles size={14} />
                          <span>Proceed</span>
                        </button>
                        <button
                          type="button"
                          className="btn"
                          disabled={sending}
                          onClick={() => handleDismissConfirmation(m.id)}
                        >
                          <X size={14} />
                          <span>Cancel</span>
                        </button>
                      </div>
                    )}

                    {/* Live Task Board link while T3 delegation is running */}
                    {m.route === 't3_delegating' && (
                      <div style={{ marginTop: '0.65rem', display: 'flex', gap: '0.5rem', flexWrap: 'wrap' }}>
                        <button
                          type="button"
                          className="btn"
                          style={{ padding: '0.32rem 0.68rem', fontSize: '0.75rem' }}
                          onClick={() => onNavigate('kanban')}
                        >
                          <Kanban size={13} />
                          <span>View Progress on Task Board</span>
                        </button>
                      </div>
                    )}

                    {/* Offline notice if T2/T2.5 skipped research because Web Research was OFF */}
                    {m.research_diagnostic?.mode === 'skipped_offline' && !webResearchActive && (
                      <div
                        style={{
                          marginTop: '0.55rem',
                          padding: '0.45rem 0.65rem',
                          borderRadius: '0.5rem',
                          background: 'rgba(56,189,248,0.08)',
                          border: '1px solid rgba(56,189,248,0.28)',
                          fontSize: '0.74rem',
                          color: '#bae6fd',
                          display: 'flex',
                          alignItems: 'center',
                          justifyContent: 'space-between',
                          gap: '0.6rem',
                          flexWrap: 'wrap',
                        }}
                      >
                        <span>Web Research is OFF in Offline Mode — answered without live web lookup.</span>
                        <button
                          type="button"
                          className="btn"
                          style={{ padding: '0.2rem 0.55rem', fontSize: '0.72rem' }}
                          onClick={() => onToggleWebResearch(true)}
                        >
                          <Globe size={12} />
                          <span>Enable Web Research</span>
                        </button>
                      </div>
                    )}

                    {/* Legacy Goal Proposal Card (if present) */}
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
                              Added {committedCount} task(s) to your Task Board.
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
                            <span>{committingId === proposal.goal_id ? 'Adding...' : 'Add to Task Board'}</span>
                          </button>
                        )}
                      </div>
                    )}

                    {/* Tier Classification & Training Feedback Dropdown (every non-pending assistant message) */}
                    {!isPending && (
                      <TierFeedbackBar message={m} userPrompt={precedingUserPrompt} />
                    )}

                    {/* Optional Advanced Pipeline Diagnostics */}
                    {showDiagnostics &&
                      (m.laya_diagnostic || m.research_diagnostic || m.guardrail_diagnostic) && (
                        <PipelineDiagnosticsCard
                          laya={m.laya_diagnostic}
                          research={m.research_diagnostic}
                          guardrail={m.guardrail_diagnostic}
                          route={m.route}
                        />
                      )}
                  </>
                )}
              </div>
            );
          })
        )}

        {sending && (
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', padding: '0.4rem 0.6rem', fontSize: '0.8rem', color: '#c0fd12' }}>
            <Loader2 size={14} className="animate-spin" />
            <span>Evaluating query &amp; generating response...</span>
          </div>
        )}
        <div ref={endRef} />
      </div>

      {/* Input Composer (Matches Old Cloud GUI: Clear + Textarea + TTS + STT Mic + Send) */}
      <div
        className="card"
        style={{
          padding: '0.6rem 0.75rem',
          display: 'flex',
          gap: '0.45rem',
          alignItems: 'flex-end',
          borderColor: sttState === 'listening' ? 'rgba(192,253,18,0.65)' : undefined,
        }}
      >
        <button
          type="button"
          className="btn"
          onClick={handleClear}
          disabled={messages.length === 0}
          title="Clear active chat messages"
          aria-label="Clear active chat messages"
          style={{ padding: '0.5rem', minHeight: '38px' }}
        >
          <Trash2 size={16} />
        </button>

        <textarea
          ref={textareaRef}
          rows={1}
          value={input}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault();
              send(undefined, false);
            }
          }}
          placeholder={
            sttState === 'listening'
              ? 'Listening... speak now (click mic to stop & send)'
              : sttState === 'transcribing'
                ? 'Transcribing voice with Parakeet STT...'
                : 'Instruct the Hive mind...'
          }
          style={{
            flex: 1,
            background: '#090d16',
            border: '1px solid rgba(148,163,184,0.2)',
            borderRadius: '0.6rem',
            color: '#f8fafc',
            padding: '0.52rem 0.75rem',
            fontSize: '0.88rem',
            lineHeight: 1.4,
            resize: 'none',
            outline: 'none',
            fontFamily: 'inherit',
            minHeight: '38px',
          }}
          disabled={sending || sttState === 'transcribing'}
        />

        {/* TTS Spoken Replies Toggle */}
        <button
          type="button"
          className="btn"
          onClick={toggleTts}
          title={
            ttsEnabled
              ? `Disable spoken replies (${voiceStatus?.tts_ready ? 'KittenTTS Local' : 'Browser Voice'})`
              : `Enable spoken replies (${voiceStatus?.tts_ready ? 'KittenTTS Local' : 'Browser Voice'})`
          }
          aria-label={ttsEnabled ? 'Disable spoken replies' : 'Enable spoken replies'}
          style={{
            padding: '0.5rem',
            minHeight: '38px',
            color: ttsEnabled ? '#c0fd12' : '#94a3b8',
            borderColor: ttsEnabled ? 'rgba(192,253,18,0.45)' : undefined,
          }}
        >
          {ttsEnabled ? <Volume2 size={17} /> : <VolumeX size={17} />}
        </button>

        {/* STT Microphone Toggle */}
        <button
          type="button"
          className="btn"
          onClick={startStt}
          disabled={sending || sttState === 'transcribing'}
          title={
            sttState === 'listening'
              ? 'Stop recording and send'
              : sttState === 'transcribing'
                ? 'Transcribing speech...'
                : `Voice input (${voiceStatus?.stt_ready ? 'Parakeet STT Local' : 'Browser Speech Recognition'})`
          }
          aria-label={sttState === 'listening' ? 'Stop microphone' : 'Enable microphone'}
          style={{
            padding: '0.5rem',
            minHeight: '38px',
            color:
              sttState === 'listening'
                ? '#c0fd12'
                : sttState === 'transcribing'
                  ? '#38bdf8'
                  : '#94a3b8',
            background:
              sttState === 'listening' ? 'rgba(192,253,18,0.16)' : undefined,
            borderColor:
              sttState === 'listening' ? 'rgba(192,253,18,0.55)' : undefined,
          }}
        >
          {sttState === 'transcribing' ? (
            <Loader2 size={17} className="animate-spin" />
          ) : sttState === 'listening' ? (
            <Mic size={17} />
          ) : (
            <MicOff size={17} />
          )}
        </button>

        <button
          type="button"
          className="btn btn-lime"
          onClick={() => send(undefined, false)}
          disabled={sending || !input.trim()}
          style={{ minHeight: '38px' }}
        >
          <Send size={15} />
          <span>{sending ? 'Thinking...' : 'Send'}</span>
        </button>
      </div>
    </div>
  );
};
