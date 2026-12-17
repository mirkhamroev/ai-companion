import subprocess
import wave
from io import BytesIO
from pathlib import Path

from piper_tts import PiperVoice

from .lesson import Lesson

VOICES = {"male": "ru_RU-dmitri-medium", "female": "ru_RU-irina-medium"}
VOICE_DIR = Path(__file__).resolve().parents[3] / ".runtime" / "piper-voices"
SAMPLE_RATE = 22_050


class PiperSpeech:
    def __init__(self, directory: Path = VOICE_DIR):
        paths = {voice: directory / f"{voice}.onnx" for voice in VOICES.values()}
        for model in paths.values():
            if not model.is_file() or not model.with_suffix(".onnx.json").is_file():
                raise FileNotFoundError(
                    f"Missing Piper voice files for {model.stem} in {directory}"
                )
        # Load each voice once and reuse it for every turn and episode.
        self.voices = {voice: PiperVoice.load(model) for voice, model in paths.items()}

    def synthesize(self, text: str, voice: str) -> bytes:
        audio = BytesIO()
        with wave.open(audio, "wb") as output:
            self.voices[voice].synthesize_wav(text, output)
        return audio.getvalue()


def assemble_dialogue(lesson: Lesson, speech: PiperSpeech) -> bytes:
    assembled = BytesIO()
    # Strip each turn's WAV header and insert a short pause between turns.
    pause = b"\0\0" * (SAMPLE_RATE * 450 // 1000)
    with wave.open(assembled, "wb") as output:
        output.setparams((1, 2, SAMPLE_RATE, 0, "NONE", "not compressed"))
        for index, turn in enumerate(lesson.turns):
            raw = speech.synthesize(turn.text, VOICES[turn.speaker])
            with wave.open(BytesIO(raw), "rb") as clip:
                if (clip.getnchannels(), clip.getsampwidth(), clip.getframerate()) != (
                    1,
                    2,
                    SAMPLE_RATE,
                ):
                    raise ValueError("Unexpected speech audio format")
                frames = clip.readframes(clip.getnframes())
                if not frames or len(frames) != 2 * clip.getnframes():
                    raise ValueError("Empty or incomplete speech audio")
            if index:
                output.writeframesraw(pause)
            output.writeframesraw(frames)
    return assembled.getvalue()


def encode_mp3(audio: bytes) -> bytes:
    return subprocess.run(
        [
            "ffmpeg",
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            "pipe:0",
            "-codec:a",
            "libmp3lame",
            "-b:a",
            "64k",
            "-f",
            "mp3",
            "pipe:1",
        ],
        input=audio,
        capture_output=True,
        check=True,
        timeout=30,
    ).stdout
