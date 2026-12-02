import React, { useState, useEffect } from 'react';
import { LiveKitRoom, RoomAudioRenderer, VoiceAssistantControlBar, useVoiceAssistant } from '@livekit/components-react';
import { motion, AnimatePresence } from 'framer-motion';
import { X, Radio, Sparkles } from 'lucide-react';
import { fetchLiveKitToken, type LiveKitTokenResponse } from '../services/livekit.service';

interface LiveKitVoiceModalProps {
  isOpen: boolean;
  onClose: () => void;
  roomName?: string;
}

function VoiceVisualizer() {
  const { state } = useVoiceAssistant();

  return (
    <div className="flex flex-col items-center justify-center space-y-6 py-8" style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'center', padding: '2rem 0' }}>
      <div className="relative flex items-center justify-center" style={{ position: 'relative', display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
        <div 
          className={`absolute rounded-full transition-all duration-500 ${
            state === 'speaking' ? 'bg-amber-500/30 animate-ping' :
            state === 'listening' ? 'bg-emerald-500/20 animate-pulse' :
            state === 'thinking' ? 'bg-blue-500/20 animate-pulse' : 'bg-amber-500/10'
          }`}
          style={{ position: 'absolute', width: '9rem', height: '9rem', borderRadius: '50%' }}
        />
        
        <div 
          className="w-28 h-28 rounded-full border border-gold/30 flex items-center justify-center shadow-2xl relative z-10"
          style={{ width: '7rem', height: '7rem', borderRadius: '50%', border: '1px solid rgba(212,175,55,0.3)', display: 'flex', alignItems: 'center', justifyContent: 'center', zIndex: 10, background: 'rgba(15,23,42,0.8)' }}
        >
          <Sparkles 
            size={48}
            className={`transition-colors ${
              state === 'speaking' ? 'text-amber-400' :
              state === 'listening' ? 'text-emerald-400' :
              state === 'thinking' ? 'text-blue-400' : 'text-gold'
            }`}
            style={{ color: state === 'speaking' ? '#fbbf24' : state === 'listening' ? '#34d399' : state === 'thinking' ? '#60a5fa' : '#d4af37' }}
          />
        </div>
      </div>

      <div className="text-center" style={{ textAlign: 'center', marginTop: '1.5rem' }}>
        <p className="text-xs uppercase tracking-widest text-slate-400 font-semibold mb-1" style={{ fontSize: '10px', textTransform: 'uppercase', color: '#94a3b8', margin: '0 0 0.25rem 0', letterSpacing: '0.1em' }}>
          LiveKit Real-Time Voice Engine
        </p>
        <p className="text-lg font-bold text-gold-dark capitalize" style={{ fontSize: '1.125rem', fontWeight: 700, color: 'var(--gold-dark)', margin: 0, textTransform: 'capitalize' }}>
          {state === 'speaking' ? 'Agent Speaking...' :
           state === 'listening' ? 'Listening to you...' :
           state === 'thinking' ? 'Processing Response...' : 'Ready'}
        </p>
      </div>
    </div>
  );
}

export const LiveKitVoiceModal: React.FC<LiveKitVoiceModalProps> = ({ isOpen, onClose, roomName }) => {
  const [tokenData, setTokenData] = useState<LiveKitTokenResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (isOpen && !tokenData) {
      setLoading(true);
      setError(null);
      fetchLiveKitToken(roomName)
        .then((res) => {
          setTokenData(res);
          setLoading(false);
        })
        .catch((err) => {
          console.error("LiveKit token error:", err);
          setError(err.message || "Failed to connect to LiveKit Voice Engine");
          setLoading(false);
        });
    }
  }, [isOpen, roomName, tokenData]);

  if (!isOpen) return null;

  return (
    <AnimatePresence>
      <div 
        className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/70 backdrop-blur-md"
        style={{ position: 'fixed', top: 0, right: 0, bottom: 0, left: 0, zIndex: 50, display: 'flex', alignItems: 'center', justifyContent: 'center', padding: '1rem', backgroundColor: 'rgba(0,0,0,0.7)', backdropFilter: 'blur(8px)' }}
      >
        <motion.div
          initial={{ opacity: 0, scale: 0.9, y: 20 }}
          animate={{ opacity: 1, scale: 1, y: 0 }}
          exit={{ opacity: 0, scale: 0.9, y: 20 }}
          className="w-full max-w-lg rounded-3xl p-6 relative border border-gold/30 shadow-2xl"
          style={{ width: '100%', maxWidth: '32rem', borderRadius: '1.5rem', padding: '1.5rem', backgroundColor: '#0f172a', border: '1px solid rgba(212,175,55,0.3)', color: '#fff', boxShadow: '0 25px 50px -12px rgba(0,0,0,0.5)' }}
        >
          {/* Header */}
          <div className="flex items-center justify-between border-b border-slate-700 pb-4 mb-4" style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', borderBottom: '1px solid #334155', paddingBottom: '1rem', marginBottom: '1rem' }}>
            <div className="flex items-center gap-3" style={{ display: 'flex', alignItems: 'center', gap: '0.75rem' }}>
              <div className="w-10 h-10 rounded-xl bg-gold/20 flex items-center justify-center text-gold" style={{ width: '2.5rem', height: '2.5rem', borderRadius: '0.75rem', backgroundColor: 'rgba(212,175,55,0.2)', display: 'flex', alignItems: 'center', justifyContent: 'center', color: '#d4af37' }}>
                <Radio size={20} />
              </div>
              <div>
                <h3 className="text-base font-bold text-white m-0" style={{ fontSize: '1rem', fontWeight: 700, margin: 0, color: '#fff' }}>LiveKit Voice Session</h3>
                <p className="text-xs text-slate-400 m-0" style={{ fontSize: '0.75rem', color: '#94a3b8', margin: 0 }}>Real-time Bidirectional WebRTC Voice</p>
              </div>
            </div>
            <button
              onClick={() => {
                setTokenData(null);
                onClose();
              }}
              style={{ background: 'transparent', border: 'none', color: '#94a3b8', cursor: 'pointer', padding: '0.5rem' }}
            >
              <X size={20} />
            </button>
          </div>

          {/* Body */}
          {loading && (
            <div style={{ padding: '4rem 0', textAlign: 'center' }}>
              <p style={{ fontSize: '0.875rem', color: '#cbd5e1' }}>Connecting to LiveKit Voice Engine...</p>
            </div>
          )}

          {error && (
            <div style={{ padding: '3rem 0', textAlign: 'center' }}>
              <p style={{ fontSize: '0.875rem', color: '#f87171', marginBottom: '1rem' }}>{error}</p>
              <button
                onClick={() => {
                  setTokenData(null);
                  setLoading(true);
                  setError(null);
                  fetchLiveKitToken(roomName)
                    .then(setTokenData)
                    .catch(e => setError(e.message))
                    .finally(() => setLoading(false));
                }}
                style={{ padding: '0.5rem 1rem', backgroundColor: '#996515', color: '#fff', border: 'none', borderRadius: '0.5rem', cursor: 'pointer', fontWeight: 600 }}
              >
                Retry Connection
              </button>
            </div>
          )}

          {tokenData && (
            <LiveKitRoom
              serverUrl={tokenData.serverUrl}
              token={tokenData.token}
              connect={true}
              audio={true}
              video={false}
              onDisconnected={() => {
                setTokenData(null);
                onClose();
              }}
            >
              <VoiceVisualizer />
              <RoomAudioRenderer />
              <div style={{ display: 'flex', justifyContent: 'center', paddingTop: '1rem', borderTop: '1px solid #334155' }}>
                <VoiceAssistantControlBar />
              </div>
            </LiveKitRoom>
          )}
        </motion.div>
      </div>
    </AnimatePresence>
  );
};
