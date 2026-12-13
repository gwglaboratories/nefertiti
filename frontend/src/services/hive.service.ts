import type { Agent, ConversationSession, Message } from '../types/hive.types';
import { MlkemService } from './mlkem.service';

let cachedFemaleVoice: SpeechSynthesisVoice | null = null;

function resolveFemaleVoice(): SpeechSynthesisVoice | null {
  if (typeof window === 'undefined' || !('speechSynthesis' in window)) return null;
  if (cachedFemaleVoice) return cachedFemaleVoice;

  const voices = window.speechSynthesis.getVoices();
  if (!voices || voices.length === 0) return null;

  const isMale = (name: string) => /male|david|mark|george|james|richard|guy|stefan|pablo|daniel|google us english|google uk english/i.test(name);
  const femaleKeywords = ['female', 'samantha', 'karen', 'zira', 'victoria', 'fiona', 'moira', 'veena', 'alice', 'siri', 'jenny', 'aria', 'natasha'];

  const found = voices.find(
    v => v.lang.startsWith('en') && !isMale(v.name) && femaleKeywords.some(kw => v.name.toLowerCase().includes(kw))
  ) || voices.find(
    v => v.lang.startsWith('en') && !isMale(v.name)
  );

  if (found) {
    cachedFemaleVoice = found;
  }
  return found || null;
}

if (typeof window !== 'undefined' && 'speechSynthesis' in window) {
  window.speechSynthesis.getVoices();
  window.speechSynthesis.onvoiceschanged = () => {
    resolveFemaleVoice();
  };
}

export class HiveService {
  static async fetchAgents(): Promise<Agent[]> {
    return [];
  }

  static getWebSocketUrl(sessionId?: string): string {
    let baseUrl = import.meta.env.VITE_WS_URL;
    if (!baseUrl) {
      const isSecure = window.location.protocol === 'https:';
      baseUrl = `${isSecure ? 'wss:' : 'ws:'}//${window.location.host}`;
    }
    const url = new URL(`${baseUrl}/ws/chat`);
    if (sessionId) {
      url.searchParams.append('session_id', sessionId);
    }
    return url.toString();
  }

  static async listConversations(): Promise<ConversationSession[]> {
    try {
      // Exclusively via Encrypted ML-KEM WebSocket Channel
      const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'list_conversations' });
      if (wsData && wsData.data && Array.isArray(wsData.data.conversations)) {
        return wsData.data.conversations;
      }
      return [];
    } catch (e) {
      console.error('Failed to list conversations over ML-KEM:', e);
      return [];
    }
  }

  static async getConversation(sessionId: string): Promise<Message[]> {
    try {
      // Exclusively via Encrypted ML-KEM WebSocket Channel
      const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'get_conversation', session_id: sessionId });
      if (wsData && wsData.data && Array.isArray(wsData.data.messages)) {
        return wsData.data.messages.map((m: any) => ({
          id: m.id || Date.now().toString(),
          role: m.role === 'ai' ? 'assistant' : m.role === 'user' ? 'user' : m.role || 'assistant',
          content: m.content || '',
          tier: typeof m.tier === 'string' && m.tier.trim() ? m.tier.trim() : undefined,
          timestamp: typeof m.timestamp === 'number' ? new Date(m.timestamp).toISOString() : (m.timestamp || new Date().toISOString())
        }));
      }
      return [];
    } catch (e) {
      console.error(`Failed to get conversation ${sessionId} over ML-KEM:`, e);
      return [];
    }
  }

  static async deleteConversation(sessionId: string): Promise<boolean> {
    try {
      // Exclusively via Encrypted ML-KEM WebSocket Channel
      const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'delete_conversation', session_id: sessionId });
      return !!(wsData && wsData.data && wsData.data.success);
    } catch (e) {
      console.error(`Failed to delete conversation ${sessionId} over ML-KEM:`, e);
      return false;
    }
  }

  static speakText(text: string): void {
    if (typeof window === 'undefined' || !('speechSynthesis' in window)) return;
    const clean = text
      .replace(/```[\s\S]*?```/g, '')
      .replace(/`[^`]+`/g, '')
      .replace(/#{1,6}\s/g, '')
      .replace(/\*\*(.+?)\*\*/g, '$1')
      .replace(/\*(.+?)\*/g, '$1')
      .replace(/[-*+>]/g, '')
      .trim();
    if (!clean) return;

    try {
      window.speechSynthesis.cancel();
      const utterance = new SpeechSynthesisUtterance(clean);
      utterance.rate = 1.0;
      utterance.pitch = 1.15;

      const femaleVoice = resolveFemaleVoice();
      if (femaleVoice) {
        utterance.voice = femaleVoice;
        window.speechSynthesis.speak(utterance);
      } else {
        // Asynchronous voice loading fallback for first prompt
        const doSpeak = () => {
          const v = resolveFemaleVoice();
          if (v) utterance.voice = v;
          window.speechSynthesis.speak(utterance);
        };
        const voices = window.speechSynthesis.getVoices();
        if (voices.length > 0) {
          doSpeak();
        } else {
          window.speechSynthesis.onvoiceschanged = () => {
            doSpeak();
            window.speechSynthesis.onvoiceschanged = null;
          };
          setTimeout(() => {
            if (!window.speechSynthesis.speaking) {
              doSpeak();
            }
          }, 200);
        }
      }
    } catch (e) {
      console.warn('Web Speech API synthesis failed:', e);
    }
  }

  static async tts(_text: string): Promise<Blob | null> {
    return null;
  }

  static async stt(_audioBlob: Blob): Promise<string | null> {
    return null;
  }
}

