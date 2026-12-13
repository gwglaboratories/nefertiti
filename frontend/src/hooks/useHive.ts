import { useState, useEffect, useCallback, useRef } from 'react';
import { HiveService } from '../services/hive.service';
import type { Message, Agent, ConversationSession } from '../types/hive.types';

import { AuthService } from '../services/auth.service';
import { ProjectSessionService } from '../services/projectSession.service';
import { MlkemService, type MlkemSession } from '../services/mlkem.service';

// TTS Config helpers
const SENTENCE_END = /[.!?]["'»]?(?:\s|$)|\n\n/;
const TTS_MIN_CHUNK = 50;

function stripMarkdown(text: string) {
  return text
    .replace(/```[\s\S]*?```/g, '')
    .replace(/`[^`]+`/g, '')
    .replace(/#{1,6}\s/g, '')
    .replace(/\|[^\n]*\|/g, ' ')
    .replace(/[-|_]{3,}/g, ' ')
    .replace(/\*\*\*(.+?)\*\*\*/g, '$1')
    .replace(/\*\*(.+?)\*\*/g, '$1')
    .replace(/\*(.+?)\*/g, '$1')
    .replace(/^[-*+]\s/gm, '')
    .replace(/^\d+\.\s/gm, '')
    .replace(/[>#~]/g, '')
    .replace(/\n{2,}/g, '. ')
    .replace(/\n/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

export function useHive(isLiveKitActive: boolean = false) {
  const [messages, setMessages] = useState<Message[]>([]);
  const [status, setStatus] = useState<'connecting' | 'connected' | 'error' | 'disconnected'>('disconnected');
  const [agents, setAgents] = useState<Agent[]>([]);
  const [conversations, setConversations] = useState<ConversationSession[]>([]);
  const [isStreaming, setIsStreaming] = useState(false);

  const isLiveKitActiveRef = useRef(isLiveKitActive);
  useEffect(() => {
    isLiveKitActiveRef.current = isLiveKitActive;
  }, [isLiveKitActive]);
  
  // Active session ID state (persisted across page reloads)
  const [currentSessionId, setCurrentSessionId] = useState<string>(() => {
    const saved = localStorage.getItem('hive_active_session_id');
    if (saved) return saved;
    const initial = 'session-' + Date.now();
    localStorage.setItem('hive_active_session_id', initial);
    return initial;
  });

  const sessionIdRef = useRef<string>(currentSessionId);
  useEffect(() => {
    sessionIdRef.current = currentSessionId;
  }, [currentSessionId]);

  // Voice State
  const [ttsEnabled, setTtsEnabled] = useState(false);
  const ttsEnabledRef = useRef(false);
  const [sttRecording, setSttRecording] = useState(false);

  // Kanban Execution Mode ('live' = obfuscated cards, 'debug' = full developer visibility)
  const [kanbanMode, setKanbanModeState] = useState<'live' | 'debug'>(() => {
    const saved = localStorage.getItem('hive_kanban_mode');
    return saved === 'debug' ? 'debug' : 'live';
  });
  const kanbanModeRef = useRef<'live' | 'debug'>(kanbanMode);
  const setKanbanMode = useCallback((mode: 'live' | 'debug') => {
    setKanbanModeState(mode);
    kanbanModeRef.current = mode;
    localStorage.setItem('hive_kanban_mode', mode);
  }, []);
  
  const wsRef = useRef<WebSocket | null>(null);
  const chatMlkemSessionRef = useRef<MlkemSession | null>(null);
  const mlkemRetriedRef = useRef<boolean>(false);
  const pendingAckMsgIdRef = useRef<string | null>(null);
  const pendingTurnTierRef = useRef<string | undefined>(undefined);

  // Web Audio API Context Ref for unlocking autoplay
  const sharedAudioCtxRef = useRef<AudioContext | null>(null);

  const unlockAudioContext = useCallback(() => {
    try {
      if (!sharedAudioCtxRef.current) {
        const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
        if (AudioCtx) {
          sharedAudioCtxRef.current = new AudioCtx();
        }
      }
      if (sharedAudioCtxRef.current && sharedAudioCtxRef.current.state === 'suspended') {
        sharedAudioCtxRef.current.resume();
      }
    } catch (e) {
      console.warn('AudioContext unlock failed:', e);
    }
  }, []);

  interface TtsQueueSlot {
    url: string | null;
    buffer: AudioBuffer | null;
    ready: boolean;
  }
  
  // TTS Refs for queuing
  const ttsBufferRef = useRef('');
  const ttsQueueRef = useRef<TtsQueueSlot[]>([]);
  const ttsPlayingRef = useRef(false);
  const currentAudioRef = useRef<HTMLAudioElement | null>(null);
  const currentSourceNodeRef = useRef<AudioBufferSourceNode | null>(null);

  // 1. History & Session Helper Functions
  const loadConversations = useCallback(async () => {
    const list = await HiveService.listConversations();
    setConversations(list);
    return list;
  }, []);

  const loadSessionMessages = useCallback(async (sid: string) => {
    // Use sessionStorage (tab-scoped, cleared on tab close/logout) instead of persistent localStorage
    localStorage.removeItem('hive_messages_' + sid);
    const cached = sessionStorage.getItem('hive_messages_' + sid);
    if (cached) {
      try {
        setMessages(JSON.parse(cached));
      } catch (e) {
        sessionStorage.removeItem('hive_messages_' + sid);
      }
    } else {
      setMessages([]);
    }

    // Sync from backend
    const backendMsgs = await HiveService.getConversation(sid);
    if (backendMsgs && backendMsgs.length > 0) {
      setMessages(backendMsgs);
      sessionStorage.setItem('hive_messages_' + sid, JSON.stringify(backendMsgs));
    }
  }, []);

  // Save messages to tab-scoped sessionStorage whenever they change
  useEffect(() => {
    if (currentSessionId && messages.length > 0) {
      sessionStorage.setItem('hive_messages_' + currentSessionId, JSON.stringify(messages));
    }
  }, [messages, currentSessionId]);

  // 2. TTS Logic
  const ttsPlayNext = useCallback(() => {
    if (ttsPlayingRef.current || ttsQueueRef.current.length === 0) return;
    
    const slot = ttsQueueRef.current[0];
    if (!slot.ready) return;
    
    ttsQueueRef.current.shift();
    if (!slot.url && !slot.buffer) { ttsPlayNext(); return; }

    ttsPlayingRef.current = true;

    const cleanup = () => {
      if (slot.url) URL.revokeObjectURL(slot.url);
      ttsPlayingRef.current = false;
      currentAudioRef.current = null;
      currentSourceNodeRef.current = null;
      if (ttsQueueRef.current.length > 0) {
        ttsPlayNext();
      } else {
        if (userMicActiveRef.current && startListeningCycleRef.current) {
          setTimeout(() => {
            if (userMicActiveRef.current && startListeningCycleRef.current) {
              startListeningCycleRef.current();
            }
          }, 350);
        }
      }
    };

    // Attempt Web Audio API playback if buffer is available and context is active
    if (slot.buffer && sharedAudioCtxRef.current && sharedAudioCtxRef.current.state === 'running') {
      try {
        const source = sharedAudioCtxRef.current.createBufferSource();
        source.buffer = slot.buffer;
        source.connect(sharedAudioCtxRef.current.destination);
        currentSourceNodeRef.current = source;
        source.onended = cleanup;
        source.start(0);
        return;
      } catch (e) {
        console.warn('Web Audio API playback failed, using HTMLAudioElement fallback:', e);
      }
    }

    // Fallback to HTMLAudioElement
    if (slot.url) {
      const audio = new Audio(slot.url);
      currentAudioRef.current = audio;
      audio.onended = cleanup;
      audio.onerror = cleanup;
      audio.play().catch(e => {
        console.warn('HTMLAudioElement play() caught:', e);
        cleanup();
      });
    } else {
      cleanup();
    }
  }, []);

  const ttsFetchChunk = useCallback(async (text: string) => {
    const clean = stripMarkdown(text);
    if (!clean) return;

    const slot: TtsQueueSlot = { url: null, buffer: null, ready: false };
    ttsQueueRef.current.push(slot);

    let blob = await HiveService.tts(clean);
    // Retry once for transient 500 cold-start errors
    if (!blob) {
      await new Promise(r => setTimeout(r, 400));
      blob = await HiveService.tts(clean);
    }

    if (blob) {
      slot.url = URL.createObjectURL(blob);
      if (sharedAudioCtxRef.current && sharedAudioCtxRef.current.state === 'running') {
        try {
          const arrayBuffer = await blob.arrayBuffer();
          slot.buffer = await sharedAudioCtxRef.current.decodeAudioData(arrayBuffer);
        } catch (e) {
          // Keep slot.url fallback
        }
      }
    }
    slot.ready = true;
    ttsPlayNext();
  }, [ttsPlayNext]);

  const ttsFlush = useCallback(() => {
    const chunk = ttsBufferRef.current.trim();
    ttsBufferRef.current = '';
    if (chunk) ttsFetchChunk(chunk);
  }, [ttsFetchChunk]);

  const ttsStreamToken = useCallback((token: string) => {
    if (!ttsEnabledRef.current) return;
    ttsBufferRef.current += token;
    if (ttsBufferRef.current.length >= TTS_MIN_CHUNK && SENTENCE_END.test(ttsBufferRef.current)) {
      ttsFlush();
    }
  }, [ttsFlush]);

  const ttsReset = useCallback(() => {
    ttsBufferRef.current = '';
    ttsQueueRef.current.forEach(s => s.url && URL.revokeObjectURL(s.url));
    ttsQueueRef.current = [];
    if (currentSourceNodeRef.current) {
      try { currentSourceNodeRef.current.stop(); } catch (e) {}
      currentSourceNodeRef.current = null;
    }
    if (currentAudioRef.current) {
      currentAudioRef.current.pause();
      currentAudioRef.current = null;
    }
    ttsPlayingRef.current = false;
  }, []);

  // 3. STT Logic
  const mediaRecorderRef = useRef<MediaRecorder | null>(null);
  const audioChunksRef = useRef<Blob[]>([]);
  const audioContextRef = useRef<AudioContext | null>(null);
  const recognitionRef = useRef<any>(null);
  const userMicActiveRef = useRef<boolean>(false);
  const restartLoopTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const silenceTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const maxTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const animFrameRef = useRef<number | null>(null);

  const sendMessageRef = useRef<(text: string, confirmed?: boolean) => void>(() => {});
  const startListeningCycleRef = useRef<() => void>(() => {});
  const isStreamingRef = useRef<boolean>(false);
  const listeningCycleIdRef = useRef<number>(0);

  useEffect(() => {
    isStreamingRef.current = isStreaming;
  }, [isStreaming]);

  const cleanupAudioSensors = useCallback(() => {
    if (restartLoopTimerRef.current) {
      clearTimeout(restartLoopTimerRef.current);
      restartLoopTimerRef.current = null;
    }
    if (recognitionRef.current) {
      try { recognitionRef.current.abort(); } catch (e) {}
      recognitionRef.current = null;
    }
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
    if (audioContextRef.current) {
      audioContextRef.current.close().catch(() => {});
      audioContextRef.current = null;
    }
  }, []);

  const stopStt = useCallback(() => {
    userMicActiveRef.current = false;
    cleanupAudioSensors();
    if (mediaRecorderRef.current && mediaRecorderRef.current.state === 'recording') {
      try { mediaRecorderRef.current.stop(); } catch (e) {}
    }
    setSttRecording(false);
  }, [cleanupAudioSensors]);

  const startStt = useCallback(async () => {
    unlockAudioContext();
    setTtsEnabled(true);
    ttsEnabledRef.current = true;
    userMicActiveRef.current = true;

    const startListeningCycle = async () => {
      if (!userMicActiveRef.current) return;
      const cycleId = ++listeningCycleIdRef.current;
      startListeningCycleRef.current = startListeningCycle;
      cleanupAudioSensors();

      // 1. Primary: Use Native Browser Web Speech API
      const SpeechRecognition = (window as any).SpeechRecognition || (window as any).webkitSpeechRecognition;
      if (SpeechRecognition) {
        const recognition = new SpeechRecognition();
        recognitionRef.current = recognition;
        recognition.continuous = false;
        recognition.interimResults = true;
        recognition.lang = navigator.language || 'en-US';

        let latestTranscript = '';
        let transcriptSent = false;

        const sendFinalTranscript = (text: string) => {
          if (cycleId !== listeningCycleIdRef.current) return;
          if (transcriptSent) return;
          const cleanText = text.trim();
          if (!cleanText) return;
          transcriptSent = true;
          if (silenceTimerRef.current) {
            clearTimeout(silenceTimerRef.current);
            silenceTimerRef.current = null;
          }
          sendMessageRef.current(cleanText);
          try { recognition.abort(); } catch (e) {}
        };

        const scheduleSilenceFlush = (text: string) => {
          if (cycleId !== listeningCycleIdRef.current) return;
          if (silenceTimerRef.current) clearTimeout(silenceTimerRef.current);
          silenceTimerRef.current = setTimeout(() => {
            if (cycleId === listeningCycleIdRef.current) {
              sendFinalTranscript(text);
            }
          }, 450);
        };

        recognition.onstart = () => {
          if (cycleId === listeningCycleIdRef.current) {
            setSttRecording(true);
          }
        };

        recognition.onresult = (event: any) => {
          if (cycleId !== listeningCycleIdRef.current) return;
          const results = event.results;
          if (!results || results.length === 0) return;
          const lastResult = results[results.length - 1];
          const text = lastResult[0]?.transcript || '';
          if (text.trim()) {
            latestTranscript = text.trim();
            if (lastResult.isFinal) {
              sendFinalTranscript(latestTranscript);
            } else {
              scheduleSilenceFlush(latestTranscript);
            }
          }
        };

        recognition.onend = () => {
          if (cycleId !== listeningCycleIdRef.current) return;
          recognitionRef.current = null;
          if (silenceTimerRef.current) {
            clearTimeout(silenceTimerRef.current);
            silenceTimerRef.current = null;
          }
          if (!transcriptSent && latestTranscript.trim()) {
            sendFinalTranscript(latestTranscript);
          }
          if (userMicActiveRef.current) {
            restartLoopTimerRef.current = setTimeout(() => {
              if (cycleId === listeningCycleIdRef.current && userMicActiveRef.current && !isStreamingRef.current && !ttsPlayingRef.current) {
                startListeningCycle();
              }
            }, 300);
          } else {
            setSttRecording(false);
          }
        };

        recognition.onerror = (e: any) => {
          if (cycleId !== listeningCycleIdRef.current) return;
          if (e.error !== 'aborted' && e.error !== 'no-speech') {
            console.warn('SpeechRecognition error:', e.error);
          }
          recognitionRef.current = null;
          if (silenceTimerRef.current) {
            clearTimeout(silenceTimerRef.current);
            silenceTimerRef.current = null;
          }
          if (userMicActiveRef.current && e.error !== 'aborted') {
            restartLoopTimerRef.current = setTimeout(() => {
              if (cycleId === listeningCycleIdRef.current && userMicActiveRef.current && !isStreamingRef.current && !ttsPlayingRef.current) {
                startListeningCycle();
              }
            }, 400);
          } else if (!userMicActiveRef.current) {
            setSttRecording(false);
          }
        };

        try {
          recognition.start();
        } catch (e: any) {
          if (cycleId === listeningCycleIdRef.current && userMicActiveRef.current) {
            restartLoopTimerRef.current = setTimeout(() => {
              if (cycleId === listeningCycleIdRef.current && userMicActiveRef.current && !isStreamingRef.current && !ttsPlayingRef.current) {
                startListeningCycle();
              }
            }, 300);
          }
        }
        return;
      }

      // 2. Fallback: Web Audio API VAD + MediaRecorder
      try {
        const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
        audioChunksRef.current = [];
        const recorder = new MediaRecorder(stream);
        mediaRecorderRef.current = recorder;

        const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
        const audioCtx = new AudioCtx();
        if (audioCtx.state === 'suspended') {
          await audioCtx.resume();
        }
        audioContextRef.current = audioCtx;
        const source = audioCtx.createMediaStreamSource(stream);
        const analyser = audioCtx.createAnalyser();
        analyser.fftSize = 512;
        source.connect(analyser);

        const floatData = new Float32Array(analyser.fftSize);
        let speechDetected = false;
        let frameCount = 0;
        let baselineRms = 0.005;

        const SILENCE_AFTER_SPEECH_MS = 450;
        const MAX_TOTAL_RECORDING_MS = 7000;

        maxTimerRef.current = setTimeout(() => {
          if (mediaRecorderRef.current && mediaRecorderRef.current.state === 'recording') {
            mediaRecorderRef.current.stop();
          }
        }, MAX_TOTAL_RECORDING_MS);

        const checkAudioLevel = () => {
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

          const speechThreshold = Math.max(0.008, baselineRms + 0.006);

          if (rms > speechThreshold) {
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
            }, SILENCE_AFTER_SPEECH_MS);
          }

          if (mediaRecorderRef.current && mediaRecorderRef.current.state === 'recording') {
            animFrameRef.current = requestAnimationFrame(checkAudioLevel);
          }
        };

        recorder.ondataavailable = (e) => {
          if (e.data.size > 0) audioChunksRef.current.push(e.data);
        };

        recorder.onstop = async () => {
          cleanupAudioSensors();
          stream.getTracks().forEach(t => t.stop());
          const blob = new Blob(audioChunksRef.current, { type: 'audio/webm' });
          const text = await HiveService.stt(blob);
          if (text) sendMessageRef.current(text);
          if (userMicActiveRef.current) {
            restartLoopTimerRef.current = setTimeout(() => {
              if (userMicActiveRef.current && !isStreaming) startListeningCycle();
            }, 400);
          } else {
            setSttRecording(false);
          }
        };

        recorder.start();
        setSttRecording(true);
        animFrameRef.current = requestAnimationFrame(checkAudioLevel);
      } catch (err) {
        console.error('Fallback STT failed:', err);
        cleanupAudioSensors();
        setSttRecording(false);
        userMicActiveRef.current = false;
      }
    };

    startListeningCycle();
  }, [cleanupAudioSensors, isStreaming]);

  // Auto-resume listening when assistant completes streaming response
  useEffect(() => {
    if (!isStreaming && userMicActiveRef.current && !recognitionRef.current && !mediaRecorderRef.current) {
      if (restartLoopTimerRef.current) clearTimeout(restartLoopTimerRef.current);
      restartLoopTimerRef.current = setTimeout(() => {
        if (!isStreaming && userMicActiveRef.current && !recognitionRef.current && !mediaRecorderRef.current) {
          startStt();
        }
      }, 300);
    }
  }, [isStreaming, startStt]);

  // 4. WebSocket Logic
  const connect = useCallback(async (forceReconnect = false, overrideSessionId?: string) => {
    if (!forceReconnect && wsRef.current && (wsRef.current.readyState === WebSocket.OPEN || wsRef.current.readyState === WebSocket.CONNECTING)) {
      return;
    }

    if (wsRef.current) {
      try { wsRef.current.close(); } catch (e) {}
      wsRef.current = null;
    }

    const token = AuthService.getToken();
    if (!token) {
      setStatus('disconnected');
      return;
    }

    let mlkemSession: MlkemSession;
    try {
      mlkemSession = await MlkemService.ensureSession();
      chatMlkemSessionRef.current = mlkemSession;
    } catch (e) {
      console.error('Failed to establish ML-KEM session for /ws/chat:', e);
      setStatus('error');
      return;
    }

    const activeSid = overrideSessionId || sessionIdRef.current;
    const wsUrl = HiveService.getWebSocketUrl(activeSid);
    const ws = new WebSocket(wsUrl);
    wsRef.current = ws;

    ws.onopen = async () => {
      // Authenticate via post-quantum ML-KEM encrypted auth frame so JWT never travels in plaintext or URL/logs
      try {
        const { ciphertextHex, ivHex } = await MlkemService.encryptWithCryptoKey(
          mlkemSession.cryptoKey,
          JSON.stringify({ type: 'auth', token, session_id: activeSid })
        );
        ws.send(JSON.stringify({
          mlkem_session_id: mlkemSession.sessionId,
          ciphertext_hex: ciphertextHex,
          iv_hex: ivHex,
        }));
      } catch (e) {
        console.error('Failed to send ML-KEM encrypted WebSocket auth handshake:', e);
        setStatus('disconnected');
      }
    };

    let messageChain = Promise.resolve();

    ws.onmessage = (event) => {
      const rawData = event.data;
      messageChain = messageChain.then(async () => {
        try {
          let msg = JSON.parse(rawData);
          if (msg && msg.encrypted && msg.ciphertext_hex && msg.iv_hex) {
            const decrypted = await MlkemService.decryptWithCryptoKey(
              mlkemSession.cryptoKey,
              msg.ciphertext_hex,
              msg.iv_hex
            );
            msg = JSON.parse(decrypted);
          }
        if (msg.type === 'connected') {
          mlkemRetriedRef.current = false;
          setStatus('connected');
        } else if (msg.type === 'error' && msg.code === 'MLKEM_SESSION_EXPIRED') {
          if (!mlkemRetriedRef.current) {
            mlkemRetriedRef.current = true;
            MlkemService.clearSession();
            chatMlkemSessionRef.current = null;
            try { ws.close(); } catch (_) {}
            connect(true, activeSid);
            return;
          }
          console.error('WebSocket ML-KEM session expired after retry:', msg.message);
          setStatus('error');
        } else if (msg.type === 'error' && (msg.code === 'UNAUTHORIZED' || msg.code === 'MLKEM_REQUIRED')) {
          console.error('WebSocket authentication rejected:', msg.message);
          setStatus('disconnected');
        } else if (msg.type === 'tier') {
          if (typeof msg.tier === 'string' && msg.tier.trim()) {
            pendingTurnTierRef.current = msg.tier.trim();
          }
        } else if (msg.type === 'research.started') {
          if (typeof msg.tier === 'string' && msg.tier.trim()) {
            pendingTurnTierRef.current = msg.tier.trim();
          }
          // Track the transient ack bubble (T2/T2.5/T3) so research.complete replaces it cleanly
          setMessages(prev => {
            const last = prev[prev.length - 1];
            if (last && last.role === 'assistant') {
              pendingAckMsgIdRef.current = last.id;
            }
            return prev;
          });
        } else if (msg.type === 'research.progress') {
          // Background task running
        } else if (msg.type === 'research.complete') {
          const researchContent = (msg.content || '').trim();
          const resolvedTier = msg.tier || pendingTurnTierRef.current;
          pendingTurnTierRef.current = undefined;
          if (researchContent) {
            const ackIdToReplace = pendingAckMsgIdRef.current;
            pendingAckMsgIdRef.current = null;
            const researchMsg: Message = {
              id: Date.now().toString(),
              role: 'assistant',
              content: researchContent,
              tier: resolvedTier,
              agentName: msg.agentName,
              timestamp: new Date().toISOString(),
            };
            setMessages(prev => {
              const filtered = prev.filter(m => {
                if (m.role !== 'assistant') return true;
                if (ackIdToReplace && m.id === ackIdToReplace) return false;
                const c = (m.content || '').trim();
                const isAck = c.startsWith('Initiating multi-agent task delegation') || c.includes('Initiating multi-agent task delegation');
                const isConf = m.isConfirmation || c.includes('complex hive orchestration') || c.includes('Would you like me to proceed');
                return !isAck && !isConf;
              });
              const lastFiltered = filtered[filtered.length - 1];
              if (lastFiltered && lastFiltered.role === 'assistant' && (lastFiltered.content || '').trim() === researchContent) {
                return filtered;
              }
              return [...filtered, researchMsg];
            });
            loadConversations();
          }
        } else if (msg.type === 'research.error') {
          pendingAckMsgIdRef.current = null;
          pendingTurnTierRef.current = undefined;
          // Research failed silently
        } else if (msg.type === 'chunk' || msg.type === 'token') {
          const content = msg.content || '';
          const chunkTier = msg.tier || pendingTurnTierRef.current;
          setMessages(prev => {
            const last = prev[prev.length - 1];
            if (last && last.role === 'assistant') {
              return [...prev.slice(0, -1), { ...last, content: last.content + content, tier: chunkTier || last.tier }];
            }
            if (content) {
              const newMsg: Message = {
                id: (Date.now() + 1).toString(),
                role: 'assistant',
                content: content,
                tier: chunkTier,
                timestamp: new Date().toISOString()
              };
              return [...prev, newMsg];
            }
            return prev;
          });
          if (ttsEnabledRef.current) ttsStreamToken(content);
        } else if (msg.type === 'chunk_reset') {
          setMessages(prev => {
            const last = prev[prev.length - 1];
            if (last && last.role === 'assistant') {
              return [...prev.slice(0, -1), { ...last, content: '' }];
            }
            return prev;
          });
        } else if (msg.type === 'tool_call') {
          setMessages(prev => {
            const last = prev[prev.length - 1];
            const toolContent = `\n\n> 🛠️ **Using tool:** \`${msg.name}\`...\n\n`;
            if (last && last.role === 'assistant') {
              return [...prev.slice(0, -1), { ...last, content: last.content + toolContent }];
            }
            const newMsg: Message = {
              id: (Date.now() + 1).toString(),
              role: 'assistant',
              content: toolContent,
              tier: pendingTurnTierRef.current,
              timestamp: new Date().toISOString()
            };
            return [...prev, newMsg];
          });
        } else if (msg.type === 'done') {
          setIsStreaming(false);
          const doneTier = msg.tier || pendingTurnTierRef.current;
          pendingTurnTierRef.current = undefined;
          if (ttsEnabledRef.current) {
            ttsFlush();
          } else if (userMicActiveRef.current && startListeningCycleRef.current) {
            setTimeout(() => {
              if (userMicActiveRef.current && startListeningCycleRef.current) {
                startListeningCycleRef.current();
              }
            }, 500);
          }
          if (msg.full_response) {
            let finalContent = msg.full_response;
            try {
              const json = JSON.parse(finalContent);
              if (json.tool_calls && Array.isArray(json.tool_calls)) {
                const tools = json.tool_calls.map((t: any) => t.function?.name).join(', ');
                finalContent = json.content || `\n\n> 🛠️ **Executed Tools:** \`${tools}\``;
              } else if (json.content !== undefined) {
                finalContent = json.content;
              }
            } catch (e) {}
            
            setMessages(prev => {
              const last = prev[prev.length - 1];
              if (last && last.role === 'assistant') {
                return [...prev.slice(0, -1), { ...last, content: finalContent, tier: doneTier || last.tier }];
              }
              if (finalContent) {
                const newMsg: Message = {
                  id: (Date.now() + 1).toString(),
                  role: 'assistant',
                  content: finalContent,
                  tier: doneTier,
                  timestamp: new Date().toISOString()
                };
                return [...prev, newMsg];
              }
              return prev;
            });

            if (ttsEnabledRef.current && !isLiveKitActiveRef.current && finalContent) {
              HiveService.speakText(finalContent);
            }
          } else if (doneTier) {
            setMessages(prev => {
              const last = prev[prev.length - 1];
              if (last && last.role === 'assistant' && !last.tier) {
                return [...prev.slice(0, -1), { ...last, tier: doneTier }];
              }
              return prev;
            });
          }
          loadConversations();
        } else if (msg.type === 'error') {
          setIsStreaming(false);
          pendingTurnTierRef.current = undefined;
          console.error('Agent error:', msg.message);
        } else if (msg.type === 'confirmation_required') {
          setIsStreaming(false);
          const confirmTier = msg.tier || pendingTurnTierRef.current;
          pendingTurnTierRef.current = undefined;
          if (ttsEnabledRef.current) ttsFlush();
          
          setMessages(prev => {
            const filtered = prev.filter(m => !(m.role === 'assistant' && m.content === ''));
            const text = confirmTier === 'T3'
              ? `This task requires complex hive orchestration. Would you like me to proceed?`
              : `This task requires deep research. Would you like me to proceed?`;
            const confirmMsg: Message = {
              id: Date.now().toString(),
              role: 'assistant',
              content: text,
              tier: confirmTier,
              isConfirmation: true,
              originalContent: msg.originalContent,
              timestamp: new Date().toISOString(),
            };
            return [...filtered, confirmMsg];
          });
          loadConversations();
        } else if (msg.type === 'aborted') {
          setIsStreaming(false);
          pendingTurnTierRef.current = undefined;
        }
        } catch (e) {
          console.error('WebSocket message parse error:', e);
        }
      });
    };

    ws.onerror = () => {
      setStatus('error');
    };

    ws.onclose = () => {
      setStatus('disconnected');
    };
  }, [loadConversations, ttsFlush, ttsStreamToken]);

  const sendMessage = useCallback(async (text: string, confirmed: boolean = false) => {
    if (!text.trim() || isStreaming) return;
    unlockAudioContext();

    if (!wsRef.current || wsRef.current.readyState !== WebSocket.OPEN) {
      console.error('WebSocket not connected');
      return;
    }

    setIsStreaming(true);
    pendingTurnTierRef.current = undefined;

    if (confirmed) {
      // Immediately dismiss the confirmation prompt and set progress message
      setMessages(prev => {
        const filtered = prev.filter(m => !m.isConfirmation && !(m.content || '').includes('complex hive orchestration'));
        const assistantId = (Date.now() + 1).toString();
        const assistantMsg: Message = {
          id: assistantId,
          role: 'assistant',
          content: 'Initiating multi-agent task delegation...',
          timestamp: new Date().toISOString()
        };
        return [...filtered, assistantMsg];
      });
    } else {
      const userMsg: Message = { id: Date.now().toString(), role: 'user', content: text, timestamp: new Date().toISOString() };
      setMessages(prev => [...prev, userMsg]);
    }

    if (ttsEnabled) ttsReset();

    const sid = sessionIdRef.current || currentSessionId;
    if (sid) {
      const activeProjId = localStorage.getItem('hive_last_selected_project_id');
      const activeProjName = localStorage.getItem('hive_last_selected_project_name');
      if (activeProjId && !ProjectSessionService.getSessionProject(sid)) {
        ProjectSessionService.setSessionProject(sid, activeProjId, activeProjName);
      }
    }

    const activeMlkem = chatMlkemSessionRef.current;
    if (!activeMlkem) {
      console.error('ML-KEM session unavailable for /ws/chat');
      setIsStreaming(false);
      return;
    }

    const { ciphertextHex, ivHex } = await MlkemService.encryptWithCryptoKey(
      activeMlkem.cryptoKey,
      JSON.stringify({
        type: 'message',
        content: text,
        confirmed,
        mode: kanbanModeRef.current,
      })
    );
    wsRef.current.send(JSON.stringify({
      mlkem_session_id: activeMlkem.sessionId,
      ciphertext_hex: ciphertextHex,
      iv_hex: ivHex,
    }));
    loadConversations();
  }, [isStreaming, ttsEnabled, ttsReset, loadConversations, unlockAudioContext, currentSessionId]);

  useEffect(() => {
    sendMessageRef.current = sendMessage;
  }, [sendMessage]);

  // Session Control Actions
  const selectSession = useCallback(async (sid: string) => {
    setCurrentSessionId(sid);
    sessionIdRef.current = sid;
    localStorage.setItem('hive_active_session_id', sid);
    await loadSessionMessages(sid);
    connect(true, sid);
    loadConversations();
  }, [connect, loadSessionMessages, loadConversations]);

  const createNewChat = useCallback(() => {
    const newSid = 'session-' + Date.now();
    setCurrentSessionId(newSid);
    sessionIdRef.current = newSid;
    localStorage.setItem('hive_active_session_id', newSid);
    setMessages([]);

    const activeProjId = localStorage.getItem('hive_last_selected_project_id');
    const activeProjName = localStorage.getItem('hive_last_selected_project_name');
    if (activeProjId) {
      ProjectSessionService.setSessionProject(newSid, activeProjId, activeProjName);
    }

    connect(true, newSid);
    loadConversations();
  }, [connect, loadConversations]);

  const deleteSession = useCallback(async (sid: string) => {
    await HiveService.deleteConversation(sid);
    localStorage.removeItem('hive_messages_' + sid);
    sessionStorage.removeItem('hive_messages_' + sid);
    setConversations(prev => prev.filter(c => c.id !== sid));
    if (sid === currentSessionId) {
      createNewChat();
    }
  }, [currentSessionId, createNewChat]);

  const clearMessages = useCallback(() => {
    setMessages([]);
    if (currentSessionId) {
      localStorage.removeItem('hive_messages_' + currentSessionId);
      sessionStorage.removeItem('hive_messages_' + currentSessionId);
    }
  }, [currentSessionId]);

  // Initialization Effect
  useEffect(() => {
    loadSessionMessages(currentSessionId);
    loadConversations();
    connect(false, currentSessionId);
    HiveService.fetchAgents().then(data => setAgents(data));
    return () => {
        wsRef.current?.close();
        ttsReset();
    };
  }, []);

  const addMessage = useCallback((msg: { role: 'user' | 'assistant'; content: string }) => {
    if (!msg.content || !msg.content.trim()) return;
    const trimmed = msg.content.trim();
    const newMsg: Message = {
      id: 'msg-' + Date.now() + '-' + Math.random().toString(36).substring(2, 7),
      role: msg.role,
      content: trimmed,
      timestamp: new Date().toISOString()
    };
    setMessages((prev) => {
      if (prev.length > 0 && prev[prev.length - 1].content === trimmed && prev[prev.length - 1].role === msg.role) {
        return prev;
      }
      const updated = [...prev, newMsg];
      sessionStorage.setItem('hive_messages_' + sessionIdRef.current, JSON.stringify(updated));
      return updated;
    });

    if (msg.role === 'assistant') {
      setTimeout(() => {
        loadSessionMessages(sessionIdRef.current);
        loadConversations();
      }, 400);
    }
  }, [loadSessionMessages, loadConversations]);

  const handleVoiceStreamEvent = useCallback((ev: {
    id: string;
    role: 'user' | 'assistant';
    delta?: string;
    content?: string;
    done?: boolean;
  }) => {
    if (!ev.id) return;
    setMessages((prev) => {
      const idx = prev.findIndex((m) => m.id === ev.id);
      let updated: Message[];
      if (idx === -1) {
        const initialContent = ev.done ? (ev.content || '').trim() : (ev.delta || '');
        if (!initialContent) return prev;
        updated = [
          ...prev,
          {
            id: ev.id,
            role: ev.role,
            content: initialContent,
            timestamp: new Date().toISOString(),
          },
        ];
      } else {
        updated = [...prev];
        const existing = updated[idx];
        const nextContent = ev.done
          ? (ev.content || existing.content).trim()
          : existing.content + (ev.delta || '');
        updated[idx] = { ...existing, content: nextContent };
      }
      sessionStorage.setItem('hive_messages_' + sessionIdRef.current, JSON.stringify(updated));
      return updated;
    });

    if (ev.done && ev.role === 'assistant') {
      setTimeout(() => {
        loadConversations();
      }, 400);
    }
  }, [loadConversations]);

  return {
    messages, status, agents, conversations, currentSessionId, isStreaming, sendMessage, addMessage, handleVoiceStreamEvent, clearMessages, reconnect: connect,
    selectSession, createNewChat, deleteSession, loadConversations, unlockAudioContext,
    kanbanMode, setKanbanMode,
    ttsEnabled, setTtsEnabled: (val: boolean) => { if (val) unlockAudioContext(); setTtsEnabled(val); ttsEnabledRef.current = val; if (!val) ttsReset(); },
    sttRecording, startStt, stopStt
  };
}

