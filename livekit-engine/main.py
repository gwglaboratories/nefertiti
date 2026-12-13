import os
import json
import uuid
import asyncio
import aiohttp
from dotenv import load_dotenv

load_dotenv()
load_dotenv(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".env"), override=False)

from livekit import rtc
from livekit.agents import (
    AutoSubscribe,
    JobContext,
    WorkerOptions,
    cli,
    Agent,
    AgentSession,
    llm,
    APIConnectOptions,
    DEFAULT_API_CONNECT_OPTIONS,
)
from livekit.plugins import silero

# Local Sherpa-ONNX plugins (100% offline STT + TTS)
from sherpa_plugins import SherpaSTT, SherpaKokoroTTS

class NefertitiLLM(llm.LLM):
    def __init__(self, backend_url: str = "http://127.0.0.1:42617/api/chat", room=None):
        super().__init__()
        self._backend_url = backend_url
        self.room = room

    @property
    def model(self) -> str:
        return "nefertiti-hive"

    @property
    def provider(self) -> str:
        return "nefertiti"

    def chat(
        self,
        *,
        chat_ctx: llm.ChatContext,
        tools: list | None = None,
        conn_options: APIConnectOptions = DEFAULT_API_CONNECT_OPTIONS,
        parallel_tool_calls=None,
        tool_choice=None,
        extra_kwargs=None,
    ) -> llm.LLMStream:
        return NefertitiLLMStream(
            self,
            chat_ctx=chat_ctx,
            backend_url=self._backend_url,
            conn_options=conn_options,
            room=self.room,
        )

class NefertitiLLMStream(llm.LLMStream):
    def __init__(
        self,
        llm_instance: llm.LLM,
        chat_ctx: llm.ChatContext,
        backend_url: str,
        conn_options: APIConnectOptions = DEFAULT_API_CONNECT_OPTIONS,
        room=None,
    ):
        super().__init__(
            llm=llm_instance,
            chat_ctx=chat_ctx,
            tools=[],
            conn_options=conn_options,
        )
        self._backend_url = backend_url
        self._room = room

    async def _run(self) -> None:
        user_message = ""
        msgs = self._chat_ctx.messages() if callable(getattr(self._chat_ctx, "messages", None)) else getattr(self._chat_ctx, "messages", [])
        for msg in reversed(msgs):
            text = getattr(msg, "text_content", None) or getattr(msg, "content", "")
            if isinstance(text, list):
                text = " ".join([str(t) for t in text])
            if getattr(msg, "role", "") == "user" and text:
                user_message = str(text)
                break

        if not user_message:
            return

        print(f"[NefertitiLLM] Routing user query to Rust backend (SSE streaming, query_len={len(user_message)})")
        session_id = self._room.name if (self._room and hasattr(self._room, "name") and self._room.name) else "livekit-session"
        msg_id = f"lk-{uuid.uuid4().hex[:12]}"
        accumulated = []
        streamed_any = False
        internal_token = os.environ.get("INTERNAL_SERVICE_TOKEN", "local-dev-token")

        try:
            async with aiohttp.ClientSession() as session:
                async with session.post(
                    self._backend_url,
                    json={"message": user_message, "session_id": session_id, "token": "default_user", "stream": True},
                    headers={
                        "Accept": "text/event-stream",
                        "X-Internal-Token": internal_token,
                    },
                    timeout=aiohttp.ClientTimeout(total=30)
                ) as resp:
                    if resp.status == 200:
                        ctype = (resp.headers.get("Content-Type") or "").lower()
                        if "text/event-stream" in ctype:
                            async for raw_line in resp.content:
                                line = raw_line.decode("utf-8", errors="ignore").strip()
                                if not line.startswith("data:"):
                                    continue
                                payload_str = line[5:].strip()
                                if not payload_str:
                                    continue
                                try:
                                    ev = json.loads(payload_str)
                                except Exception:
                                    continue
                                ev_type = ev.get("type")
                                if ev.get("id"):
                                    msg_id = str(ev["id"])
                                if ev_type == "delta":
                                    delta = ev.get("delta", "")
                                    if delta:
                                        streamed_any = True
                                        accumulated.append(delta)
                                        # Stream word delta to UI immediately before Kokoro TTS completes synthesis
                                        await safe_publish_data(
                                            self._room,
                                            {"type": "chat_delta", "id": msg_id, "role": "assistant", "delta": delta},
                                        )
                                        self._event_ch.send_nowait(
                                            llm.ChatChunk(
                                                id=msg_id,
                                                delta=llm.ChoiceDelta(role="assistant", content=delta),
                                            )
                                        )
                                elif ev_type == "done":
                                    final_text = ev.get("response") or "".join(accumulated)
                                    accumulated = [final_text]
                        else:
                            data = await resp.json()
                            reply = data.get("response", "")
                            if data.get("id"):
                                msg_id = str(data["id"])
                            if reply:
                                accumulated = [reply]
                    else:
                        accumulated = ["Sorry, I could not reach the Nefertiti backend service."]
        except Exception as e:
            print(f"[NefertitiLLM] Error contacting backend: {e}")
            accumulated = ["I'm having trouble connecting to the Nefertiti core."]

        reply = "".join(accumulated).strip() or "I received your message."
        print(f"[NefertitiLLM] Backend response: '{reply}' -> Synthesizing with local Sherpa TTS...")

        if not streamed_any:
            # Fallback incremental word-by-word publish if backend returned non-SSE JSON
            words = reply.split(" ")
            for idx, w in enumerate(words):
                piece = w if idx == 0 else " " + w
                await safe_publish_data(
                    self._room,
                    {"type": "chat_delta", "id": msg_id, "role": "assistant", "delta": piece},
                )
                self._event_ch.send_nowait(
                    llm.ChatChunk(
                        id=msg_id,
                        delta=llm.ChoiceDelta(role="assistant", content=piece),
                    )
                )

        # Signal final assembled assistant message over LiveKit Data Channel
        await safe_publish_data(
            self._room,
            {"type": "chat_done", "id": msg_id, "role": "assistant", "content": reply},
        )


async def safe_publish_data(room, payload_dict: dict, topic: str = "chat_transcript", max_retries: int = 3):
    if not room or not hasattr(room, "local_participant") or not room.local_participant:
        return
    data_str = json.dumps(payload_dict)
    for attempt in range(max_retries):
        try:
            await room.local_participant.publish_data(
                data_str,
                reliable=True,
                topic=topic
            )
            return
        except Exception as e:
            if attempt < max_retries - 1:
                await asyncio.sleep(0.25)
            else:
                print(f"[LiveKitEngine] Error broadcasting data packet ({payload_dict.get('role')}): {e}")


class AgentVideoPublisher:
    """Optional on-demand WebRTC video track publisher for agent live visual renderings."""

    def __init__(self, room, width: int = 1280, height: int = 720, track_name: str = "agent-live-render"):
        self._room = room
        self._width = width
        self._height = height
        self._track_name = track_name
        self._source: rtc.VideoSource | None = None
        self._track: rtc.LocalVideoTrack | None = None
        self._publication = None

    async def start(self, source: rtc.TrackSource.ValueType = rtc.TrackSource.SOURCE_SCREENSHARE):
        if self._publication is not None or not self._room or not self._room.local_participant:
            return
        self._source = rtc.VideoSource(self._width, self._height)
        self._track = rtc.LocalVideoTrack.create_video_track(self._track_name, self._source)
        options = rtc.TrackPublishOptions(source=source)
        self._publication = await self._room.local_participant.publish_track(self._track, options)

    def push_rgba_frame(self, rgba_bytes: bytes):
        if not self._source:
            return
        frame = rtc.VideoFrame(self._width, self._height, rtc.VideoBufferType.RGBA, rgba_bytes)
        self._source.capture_frame(frame)

    async def stop(self):
        if self._publication is not None and self._room and self._room.local_participant:
            try:
                await self._room.local_participant.unpublish_track(self._publication.sid)
            except Exception as e:
                print(f"[LiveKitEngine] Error unpublishing video track: {e}")
        self._publication = None
        self._track = None
        self._source = None


async def entrypoint(ctx: JobContext):
    # Connect first so the room is available
    await ctx.connect(auto_subscribe=AutoSubscribe.AUDIO_ONLY)

    nefertiti_llm = NefertitiLLM(room=ctx.room)

    agent = Agent(
        instructions=(
            "You are Nefertiti voice assistant. Your interface with users is voice. "
            "Use short and concise responses, avoiding unpronounceable punctuation."
        )
    )

    session = AgentSession(
        # VAD: Silero (local) - tuned for fast activation (0.2 threshold), 300ms look-back ring buffer, 1.3s min silence & 35.0s max speech
        vad=silero.VAD.load(
            activation_threshold=0.2,
            min_speech_duration=0.1,
            min_silence_duration=1.3,
            prefix_padding_duration=0.3,
            max_buffered_speech=35.0,
        ),

        # STT: Sherpa-ONNX Streaming Zipformer (local)
        stt=SherpaSTT(endpoint_silence_secs=1.3),

        # LLM: Nefertiti Core Backend (100% local, replaces OpenAI)
        llm=nefertiti_llm,

        # TTS: Sherpa-ONNX Kokoro-82M (local)
        tts=SherpaKokoroTTS(speaker_id=0, speed=1.0),
    )

    # Capture User Questions / Transcripts
    @session.on("user_input_transcribed")
    def on_user_input_transcribed(ev):
        if ev.is_final and ev.transcript.strip():
            transcript = ev.transcript.strip()
            print(f"\n[CAPTURED USER QUESTION]: {transcript}\n")

            # Broadcast user transcript via LiveKit Data Channel for frontend UI
            asyncio.create_task(
                safe_publish_data(ctx.room, {"type": "chat", "role": "user", "content": transcript})
            )

    @session.on("conversation_item_added")
    def on_conversation_item_added(ev):
        if getattr(ev.item, "role", None) == "user":
            print(f"[CONVERSATION ITEM - USER]: {getattr(ev.item, 'text_content', '')}")

    await session.start(agent=agent, room=ctx.room)

    await session.say(
        "Hello! I am Nefertiti, running with fully local speech recognition, core intelligence, and voice synthesis.",
        allow_interruptions=True,
    )


if __name__ == "__main__":
    cli.run_app(
        WorkerOptions(
            entrypoint_fnc=entrypoint,
        )
    )
