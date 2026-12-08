# LiveKit Real-Time Voice & Video Engine

Provides real-time, hands-free voice conversations and optional live agent video streams for Nefertiti. Speech detection, speech recognition, and speech synthesis all run **100% locally** on the host, while conversation intelligence routes directly through the Nefertiti backend (`NefertitiLLM`).

---

## How It Works

```text
[User Speaks into Microphone]
         │ (LiveKit WebRTC Audio)
         ▼
1. Local Voice Detection & Speech-to-Text
   • Silero VAD detects natural speech start and pause boundaries
   • Sherpa-ONNX Streaming Zipformer transcribes speech offline
         │
         ▼
2. Nefertiti Core Intelligence (NefertitiLLM)
   • Streams transcripts through Nefertiti's tier router, research/agent
     pipeline, and safety guardrails
   • Streams live incremental text deltas back to the user interface
         │
         ▼
3. Local Speech Synthesis & Optional Video
   • Sherpa-ONNX Kokoro-82M generates natural offline speech audio
   • Optional live agent video track projection into the active room
         │
         ▼
[User Hears Voice Response & Sees Live Transcript / Video]
```

---

## Directory Layout

```text
livekit-engine/
├── .env                  # LiveKit connection settings (LIVEKIT_URL, LIVEKIT_API_KEY, LIVEKIT_API_SECRET)
├── pyproject.toml        # Project dependencies (managed with uv)
├── uv.lock               # Dependency lockfile
├── main.py               # Worker entrypoint (NefertitiLLM & optional video publisher)
├── sherpa_plugins.py     # Local Sherpa-ONNX STT and Kokoro TTS wrappers
└── models/               # Local ONNX model weights (stt/ and tts/)
```

---

## Setup & Running

### 1. Configure Environment
Set your LiveKit credentials in `livekit-engine/.env`:
```env
LIVEKIT_URL="wss://<your-livekit-server>.livekit.cloud"
LIVEKIT_API_KEY="<your-api-key>"
LIVEKIT_API_SECRET="<your-api-secret>"
```

### 2. Install Dependencies
```bash
cd livekit-engine
uv sync
```
> `sherpa_plugins.py` automatically fetches a matching `libonnxruntime.so` on Linux x86_64 if one is not already present.

### 3. Run the Worker
```bash
# Development mode
uv run python main.py dev

# Production worker mode
uv run python main.py start
```
