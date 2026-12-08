"""
sherpa_plugins.py
-----------------
Custom LiveKit Agents plugin wrappers for 100% local, offline inference:
  - STT: Sherpa-ONNX Streaming Zipformer  (replaces Deepgram)
  - TTS: Sherpa-ONNX Kokoro-82M           (replaces OpenAI TTS)

Expected model directory layout (relative to this file):
  models/
    stt/
      encoder-epoch-99-avg-1-chunk-16-left-128.int8.onnx
      decoder-epoch-99-avg-1-chunk-16-left-128.int8.onnx
      joiner-epoch-99-avg-1-chunk-16-left-128.int8.onnx
      tokens.txt
    tts/kokoro-en-v0_19/
      model.onnx
      voices.bin
      tokens.txt
      espeak-ng-data/
"""

from __future__ import annotations

import os
import asyncio
import logging
import time
from pathlib import Path
import re
import numpy as np


def _normalize_transcript(text: str) -> str:
    if not text:
        return text
    if text.isupper():
        text = text.lower()
        text = re.sub(r'(^\s*|[.!?]\s+)([a-z])', lambda m: m.group(1) + m.group(2).upper(), text)
        text = re.sub(r'\bi\b', 'I', text)
    return text

try:
    import sherpa_onnx
except ImportError as err:
    if "libonnxruntime.so" in str(err):
        import io, os, site, tarfile, urllib.request
        site_packages = site.getsitepackages()[0]
        target_dir = os.path.join(site_packages, "sherpa_onnx", "lib")
        os.makedirs(target_dir, exist_ok=True)
        url = "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-v1.13.8-linux-x64-shared-lib.tar.bz2"
        req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
        data = urllib.request.urlopen(req).read()
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:bz2") as tar:
            for member in tar.getmembers():
                if member.name.endswith("libonnxruntime.so"):
                    f = tar.extractfile(member)
                    with open(os.path.join(target_dir, "libonnxruntime.so"), "wb") as out:
                        out.write(f.read())
        import sherpa_onnx
    else:
        raise

from livekit import rtc
from livekit.agents import stt, tts, utils
from livekit.agents.types import (
    APIConnectOptions,
    DEFAULT_API_CONNECT_OPTIONS,
    NOT_GIVEN,
    NotGivenOr,
)

logger = logging.getLogger(__name__)

# ---------------------------------------------------------------------------
# Default model paths (relative to this file)
# ---------------------------------------------------------------------------
_HERE = Path(__file__).parent
STT_MODEL_DIR = _HERE / "models" / "stt"
_TTS_INT8_DIR = _HERE / "models" / "tts" / "kokoro-int8-en-v0_19"
_TTS_DIR = _HERE / "models" / "tts" / "kokoro-en-v0_19"
TTS_MODEL_DIR = _TTS_INT8_DIR if _TTS_INT8_DIR.exists() else _TTS_DIR



# ===========================================================================
#  STT — Sherpa-ONNX Streaming Zipformer
# ===========================================================================

_shared_stt_recognizer: sherpa_onnx.OnlineRecognizer | None = None

class SherpaSTT(stt.STT):
    """
    LiveKit STT plugin backed by Sherpa-ONNX Online (streaming) Zipformer.
    Runs 100% locally — no internet required.
    """

    def __init__(
        self,
        *,
        model_dir: Path = STT_MODEL_DIR,
        sample_rate: int = 16000,
        endpoint_silence_secs: float = 1.3,
    ) -> None:
        super().__init__(
            capabilities=stt.STTCapabilities(streaming=True, interim_results=True)
        )
        self._model_dir = model_dir
        self._sample_rate = sample_rate
        self._endpoint_silence = endpoint_silence_secs
        self._recognizer = self._get_or_build_recognizer()

    def _get_or_build_recognizer(self) -> sherpa_onnx.OnlineRecognizer:
        global _shared_stt_recognizer
        if _shared_stt_recognizer is None:
            d = self._model_dir
            _shared_stt_recognizer = sherpa_onnx.OnlineRecognizer.from_transducer(
                tokens=str(d / "tokens.txt"),
                encoder=str(d / "encoder-epoch-99-avg-1-chunk-16-left-128.int8.onnx"),
                decoder=str(d / "decoder-epoch-99-avg-1-chunk-16-left-128.int8.onnx"),
                joiner=str(d / "joiner-epoch-99-avg-1-chunk-16-left-128.int8.onnx"),
                num_threads=4,
                sample_rate=self._sample_rate,
                feature_dim=80,
                enable_endpoint_detection=True,
                rule1_min_trailing_silence=2.4,
                rule2_min_trailing_silence=self._endpoint_silence,
                rule3_min_utterance_length=35.0,
                decoding_method="greedy_search",
                provider="cpu",
            )
            logger.info("SherpaSTT: Zipformer recognizer loaded from %s", d)
        return _shared_stt_recognizer

    @property
    def model(self) -> str:
        return "zipformer-en-2023-06-26"

    @property
    def provider(self) -> str:
        return "sherpa-onnx"

    async def _recognize_impl(
        self,
        buffer: utils.AudioBuffer,
        *,
        language: NotGivenOr[str] = NOT_GIVEN,
        conn_options: APIConnectOptions = DEFAULT_API_CONNECT_OPTIONS,
    ) -> stt.SpeechEvent:
        """One-shot recognition — concatenate all frames and recognize."""
        loop = asyncio.get_event_loop()

        def _sync_recognize() -> str:
            stream = self._recognizer.create_stream()
            for frame in buffer:
                pcm = np.frombuffer(bytes(frame.data), dtype=np.int16).astype(np.float32)
                pcm /= 32768.0
                stream.accept_waveform(frame.sample_rate, pcm)
            stream.input_finished()
            result = self._recognizer.get_result(stream)
            raw_text = result.text if hasattr(result, "text") else str(result)
            return _normalize_transcript(raw_text.strip())

        text = await loop.run_in_executor(None, _sync_recognize)
        return stt.SpeechEvent(
            type=stt.SpeechEventType.FINAL_TRANSCRIPT,
            alternatives=[
                stt.SpeechData(
                    text=text,
                    language="en",
                    start_time=0.0,
                    end_time=0.0,
                    confidence=1.0,
                )
            ],
        )

    def stream(
        self,
        *,
        language: NotGivenOr[str] = NOT_GIVEN,
        conn_options: APIConnectOptions = DEFAULT_API_CONNECT_OPTIONS,
    ) -> "SherpaSTTStream":
        return SherpaSTTStream(
            stt=self,
            conn_options=conn_options,
            sample_rate=self._sample_rate,
            recognizer=self._recognizer,
        )


class SherpaSTTStream(stt.RecognizeStream):
    """Streaming wrapper — feeds LiveKit AudioFrames into Sherpa-ONNX."""

    def __init__(
        self,
        *,
        stt: SherpaSTT,
        conn_options: APIConnectOptions,
        sample_rate: int,
        recognizer: sherpa_onnx.OnlineRecognizer,
    ) -> None:
        super().__init__(stt=stt, conn_options=conn_options, sample_rate=sample_rate)
        self._recognizer = recognizer
        self._sample_rate = sample_rate
        self._resampler: rtc.AudioResampler | None = None
        self._resampler_input_rate: int = 0

    async def _run(self) -> None:
        """Main loop: read audio frames, resample to 16kHz, push to recognizer, emit events."""
        stream = self._recognizer.create_stream()
        last_text: str = ""

        async for frame in self._input_ch:
            # FlushSentinel signals end of a segment (not end of all input)
            if isinstance(frame, stt.RecognizeStream._FlushSentinel):
                stream.input_finished()
                while self._recognizer.is_ready(stream):
                    self._recognizer.decode_stream(stream)
                result = self._recognizer.get_result(stream)
                raw_text = (result.text if hasattr(result, "text") else str(result)).strip()
                text = _normalize_transcript(raw_text)
                if text:
                    self._event_ch.send_nowait(
                        stt.SpeechEvent(
                            type=stt.SpeechEventType.FINAL_TRANSCRIPT,
                            alternatives=[
                                stt.SpeechData(
                                    text=text,
                                    language="en",
                                    start_time=0.0,
                                    end_time=0.0,
                                    confidence=1.0,
                                )
                            ],
                        )
                    )
                # Reset for the next utterance segment
                stream = self._recognizer.create_stream()
                last_text = ""
                continue

            # Convert WebRTC AudioFrame to 16kHz mono float32 PCM for Sherpa Zipformer
            if frame.sample_rate != self._sample_rate or frame.num_channels != 1:
                if self._resampler is None or self._resampler_input_rate != frame.sample_rate:
                    self._resampler_input_rate = frame.sample_rate
                    self._resampler = rtc.AudioResampler(
                        input_rate=frame.sample_rate,
                        output_rate=self._sample_rate,
                        num_channels=1
                    )
                resampled_frames = self._resampler.push(frame)
            else:
                resampled_frames = [frame]

            for r_frame in resampled_frames:
                pcm = np.frombuffer(bytes(r_frame.data), dtype=np.int16).astype(np.float32)
                pcm /= 32768.0
                stream.accept_waveform(self._sample_rate, pcm)

            while self._recognizer.is_ready(stream):
                self._recognizer.decode_stream(stream)

            result = self._recognizer.get_result(stream)
            raw_text = (result.text if hasattr(result, "text") else str(result)).strip()
            text = _normalize_transcript(raw_text)

            # Emit interim transcript if text changed
            if text and text != last_text:
                self._event_ch.send_nowait(
                    stt.SpeechEvent(
                        type=stt.SpeechEventType.INTERIM_TRANSCRIPT,
                        alternatives=[
                            stt.SpeechData(
                                text=text,
                                language="en",
                                start_time=0.0,
                                end_time=0.0,
                                confidence=1.0,
                            )
                        ],
                    )
                )
                last_text = text

            # Endpoint detected -> emit FINAL and reset for next utterance
            if self._recognizer.is_endpoint(stream):
                if text:
                    self._event_ch.send_nowait(
                        stt.SpeechEvent(
                            type=stt.SpeechEventType.FINAL_TRANSCRIPT,
                            alternatives=[
                                stt.SpeechData(
                                    text=text,
                                    language="en",
                                    start_time=0.0,
                                    end_time=0.0,
                                    confidence=1.0,
                                )
                            ],
                        )
                    )
                self._recognizer.reset(stream)
                last_text = ""


# ===========================================================================
#  TTS — Sherpa-ONNX Kokoro-82M
# ===========================================================================

class SherpaKokoroTTS(tts.TTS):
    """
    LiveKit TTS plugin backed by Sherpa-ONNX Kokoro-82M.
    Generates audio completely locally — no API calls, no internet required.

    Speaker IDs for kokoro-en-v0_19:
      0  = af           (American Female, default)
      1  = af_bella
      2  = af_nicole
      3  = af_sarah
      4  = af_sky
      5  = am_adam      (American Male)
      6  = am_michael
      7  = bf_emma      (British Female)
      8  = bf_isabella
      9  = bm_george    (British Male)
      10 = bm_lewis
    """

    SAMPLE_RATE = 24000  # Kokoro native output sample rate

    def __init__(
        self,
        *,
        model_dir: Path = TTS_MODEL_DIR,
        speaker_id: int = 0,
        speed: float = 1.0,
    ) -> None:
        super().__init__(
            capabilities=tts.TTSCapabilities(streaming=False),
            sample_rate=self.SAMPLE_RATE,
            num_channels=1,
        )
        self._speaker_id = speaker_id
        self._speed = speed
        self._engine = self._build_engine(model_dir)

    def _build_engine(self, model_dir: Path) -> sherpa_onnx.OfflineTts:
        model_file = model_dir / "model.int8.onnx"
        if not model_file.exists():
            model_file = model_dir / "model.onnx"

        # Try CUDA GPU provider first, fallback to CPU
        provider_name = os.environ.get("KOKORO_PROVIDER", "cuda")
        config = sherpa_onnx.OfflineTtsConfig(
            model=sherpa_onnx.OfflineTtsModelConfig(
                kokoro=sherpa_onnx.OfflineTtsKokoroModelConfig(
                    model=str(model_file),
                    voices=str(model_dir / "voices.bin"),
                    tokens=str(model_dir / "tokens.txt"),
                    data_dir=str(model_dir / "espeak-ng-data"),
                ),
                provider=provider_name,
                num_threads=4,
            ),
            max_num_sentences=1,
        )
        try:
            engine = sherpa_onnx.OfflineTts(config)
        except Exception as ex:
            logger.warning("Failed to initialize Kokoro-82M on %s GPU: %s. Falling back to CPU.", provider_name, ex)
            config.model.provider = "cpu"
            engine = sherpa_onnx.OfflineTts(config)
        logger.info(
            "SherpaKokoroTTS: Kokoro engine loaded (speaker_id=%d)", self._speaker_id
        )
        return engine

    @property
    def model(self) -> str:
        return "kokoro-en-v0_19"

    @property
    def provider(self) -> str:
        return "sherpa-onnx"

    def synthesize(
        self,
        text: str,
        *,
        conn_options: APIConnectOptions = DEFAULT_API_CONNECT_OPTIONS,
    ) -> "KokoroChunkedStream":
        return KokoroChunkedStream(
            tts=self,
            input_text=text,
            conn_options=conn_options,
            engine=self._engine,
            speaker_id=self._speaker_id,
            speed=self._speed,
        )


class KokoroChunkedStream(tts.ChunkedStream):
    """Synthesis stream — runs Kokoro in a thread and emits one audio chunk."""

    def __init__(
        self,
        *,
        tts: SherpaKokoroTTS,
        input_text: str,
        conn_options: APIConnectOptions,
        engine: sherpa_onnx.OfflineTts,
        speaker_id: int,
        speed: float,
    ) -> None:
        super().__init__(tts=tts, input_text=input_text, conn_options=conn_options)
        self._engine = engine
        self._speaker_id = speaker_id
        self._speed = speed

    async def _run(self, output_emitter: tts.AudioEmitter) -> None:
        loop = asyncio.get_event_loop()

        # Run blocking Kokoro inference in a thread pool
        audio_result = await loop.run_in_executor(
            None,
            lambda: self._engine.generate(
                self._input_text, sid=self._speaker_id, speed=self._speed
            ),
        )

        samples = np.array(audio_result.samples, dtype=np.float32)
        sample_rate: int = audio_result.sample_rate

        # Convert float32 -> int16 PCM
        pcm_int16 = (samples * 32767).clip(-32768, 32767).astype(np.int16)

        # Wrap in a LiveKit AudioFrame and push through the emitter
        frame = rtc.AudioFrame(
            data=pcm_int16.tobytes(),
            sample_rate=sample_rate,
            num_channels=1,
            samples_per_channel=len(pcm_int16),
        )
        output_emitter.initialize(
            request_id=utils.shortuuid(),
            sample_rate=sample_rate,
            num_channels=1,
            mime_type="audio/pcm",
        )
        output_emitter.push(frame)
        output_emitter.flush()
