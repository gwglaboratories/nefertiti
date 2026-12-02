import React, { useState, useEffect, useRef } from 'react';
import {
  LiveKitRoom,
  RoomAudioRenderer,
  VideoTrack,
  isTrackReference,
  useConnectionState,
  useRoomContext,
  useTracks,
  type TrackReference,
} from '@livekit/components-react';
import { ConnectionState, RoomEvent, Track } from 'livekit-client';
import { Video, Minimize2, Maximize2 } from 'lucide-react';
import { fetchLiveKitToken, type LiveKitTokenResponse } from '../services/livekit.service';

export type LiveKitVoiceState = 'disconnected' | 'connecting' | 'connected';

export interface VoiceStreamEvent {
  id: string;
  role: 'user' | 'assistant';
  delta?: string;
  content?: string;
  done?: boolean;
}

interface LiveKitVoiceSessionProps {
  active: boolean;
  sessionId?: string;
  ttsEnabled?: boolean;
  onDisconnected: () => void;
  onStateChange: (state: LiveKitVoiceState) => void;
  onMessageReceived?: (msg: { role: 'user' | 'assistant'; content: string }) => void;
  onStreamDelta?: (ev: VoiceStreamEvent) => void;
}

function InnerConnectionMonitor({ onStateChange }: { onStateChange: (state: LiveKitVoiceState) => void }) {
  const connState = useConnectionState();

  useEffect(() => {
    if (connState === ConnectionState.Connected) {
      onStateChange('connected');
    } else if (connState === ConnectionState.Connecting || connState === ConnectionState.Reconnecting) {
      onStateChange('connecting');
    } else if (connState === ConnectionState.Disconnected) {
      onStateChange('disconnected');
    }
  }, [connState, onStateChange]);

  return null;
}

function ChatDataListener({
  onMessageReceived,
  onStreamDelta,
}: {
  onMessageReceived?: (msg: { role: 'user' | 'assistant'; content: string }) => void;
  onStreamDelta?: (ev: VoiceStreamEvent) => void;
}) {
  const room = useRoomContext();

  useEffect(() => {
    if (!room) return;

    const handleDataReceived = (payload: Uint8Array) => {
      try {
        const str = new TextDecoder().decode(payload);
        const data = JSON.parse(str);
        if (data.type === 'chat_delta' && data.id && typeof data.delta === 'string') {
          if (onStreamDelta) {
            onStreamDelta({
              id: String(data.id),
              role: data.role || 'assistant',
              delta: data.delta,
              done: false,
            });
          }
        } else if (data.type === 'chat_done' && data.content) {
          if (onStreamDelta && data.id) {
            onStreamDelta({
              id: String(data.id),
              role: data.role || 'assistant',
              content: data.content,
              done: true,
            });
          } else if (onMessageReceived) {
            onMessageReceived({ role: data.role || 'assistant', content: data.content });
          }
        } else if (data.type === 'chat' && data.content && onMessageReceived) {
          onMessageReceived({ role: data.role || 'assistant', content: data.content });
        }
      } catch (e) {
        console.warn('Error parsing LiveKit chat data packet:', e);
      }
    };

    room.on(RoomEvent.DataReceived, handleDataReceived);
    return () => {
      room.off(RoomEvent.DataReceived, handleDataReceived);
    };
  }, [room, onMessageReceived, onStreamDelta]);

  return null;
}

function AgentVideoOverlay() {
  const [expanded, setExpanded] = useState(false);
  const trackRefs = useTracks(
    [
      { source: Track.Source.ScreenShare, withPlaceholder: false },
      { source: Track.Source.Camera, withPlaceholder: false },
    ],
    { onlySubscribed: true }
  );

  // Only show remote agent video tracks (never local user camera)
  const remoteVideoTracks = trackRefs.filter(
    (t): t is TrackReference => isTrackReference(t) && !t.participant.isLocal
  );

  if (remoteVideoTracks.length === 0) return null;

  const activeTrack = remoteVideoTracks[0];
  const label =
    activeTrack.source === Track.Source.ScreenShare
      ? 'Agent Live Screen'
      : 'Agent Live Render';

  return (
    <div
      style={{
        position: 'fixed',
        bottom: '6.5rem',
        right: '1.5rem',
        width: expanded ? '34rem' : '20rem',
        maxWidth: 'calc(100vw - 2rem)',
        borderRadius: '1rem',
        overflow: 'hidden',
        backgroundColor: 'rgba(12, 14, 21, 0.96)',
        border: '1px solid rgba(192, 253, 18, 0.45)',
        boxShadow: '0 20px 40px rgba(0, 0, 0, 0.85), 0 0 25px rgba(192, 253, 18, 0.15)',
        zIndex: 45,
        transition: 'width 0.2s ease',
      }}
    >
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          padding: '0.5rem 0.75rem',
          borderBottom: '1px solid rgba(192, 253, 18, 0.2)',
          backgroundColor: 'rgba(18, 20, 29, 0.95)',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: '0.45rem', color: '#c0fd12', fontSize: '0.75rem', fontWeight: 700 }}>
          <Video size={14} />
          <span>{label}</span>
        </div>
        <button
          onClick={() => setExpanded((prev) => !prev)}
          title={expanded ? 'Compact view' : 'Expand view'}
          style={{
            background: 'none',
            border: 'none',
            color: '#94a3b8',
            cursor: 'pointer',
            padding: '0.15rem',
            display: 'flex',
            alignItems: 'center',
          }}
        >
          {expanded ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
        </button>
      </div>
      <div style={{ width: '100%', aspectRatio: '16 / 9', backgroundColor: '#000000' }}>
        <VideoTrack
          trackRef={activeTrack}
          style={{ width: '100%', height: '100%', objectFit: 'contain' }}
        />
      </div>
    </div>
  );
}

export const LiveKitVoiceSession: React.FC<LiveKitVoiceSessionProps> = ({
  active,
  sessionId,
  ttsEnabled = true,
  onDisconnected,
  onStateChange,
  onMessageReceived,
  onStreamDelta,
}) => {
  const [tokenData, setTokenData] = useState<LiveKitTokenResponse | null>(null);
  const currentSessionIdRef = useRef<string | undefined>(sessionId);

  // If sessionId changes while active, clear old tokenData so fresh token is fetched
  useEffect(() => {
    if (currentSessionIdRef.current !== sessionId) {
      currentSessionIdRef.current = sessionId;
      setTokenData(null);
    }
  }, [sessionId]);

  useEffect(() => {
    if (active) {
      if (typeof window !== 'undefined' && 'speechSynthesis' in window) {
        window.speechSynthesis.cancel();
      }
    }

    if (active && !tokenData) {
      onStateChange('connecting');
      fetchLiveKitToken(sessionId)
        .then((res) => {
          setTokenData(res);
        })
        .catch((err) => {
          console.error("LiveKit token error:", err);
          onStateChange('disconnected');
          onDisconnected();
        });
    } else if (!active && tokenData) {
      setTokenData(null);
      onStateChange('disconnected');
    }
  }, [active, tokenData, sessionId, onDisconnected, onStateChange]);

  if (!active || !tokenData) return null;

  return (
    <LiveKitRoom
      key={`${sessionId || 'default'}-${tokenData.room}-${tokenData.token.slice(-10)}`}
      serverUrl={tokenData.serverUrl}
      token={tokenData.token}
      connect={true}
      audio={{
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: true,
      }}
      video={false}
      onDisconnected={() => {
        setTokenData(null);
        onStateChange('disconnected');
        onDisconnected();
      }}
    >
      <InnerConnectionMonitor onStateChange={onStateChange} />
      <ChatDataListener onMessageReceived={onMessageReceived} onStreamDelta={onStreamDelta} />
      <AgentVideoOverlay />
      <RoomAudioRenderer volume={ttsEnabled ? 1.0 : 0.0} />
    </LiveKitRoom>
  );
};
