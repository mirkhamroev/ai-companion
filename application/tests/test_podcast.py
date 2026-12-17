import json
import shutil
import subprocess
import wave
from io import BytesIO
from types import SimpleNamespace
from unittest.mock import Mock

import httpx
import pytest
from app.podcast.__main__ import Telegram, handle_message
from app.podcast.audio import SAMPLE_RATE, PiperSpeech, assemble_dialogue, encode_mp3
from app.podcast.lesson import Lesson, Level, generate_lesson
from pydantic import ValidationError


@pytest.fixture
def lesson():
    lines = [
        ("male", "Добрый день. Можно чай, пожалуйста?"),
        ("female", "Конечно. Чёрный или зелёный?"),
        ("male", "Зелёный, пожалуйста. Сколько он стоит?"),
        ("female", "Сто рублей. Хотите сахар?"),
        ("male", "Без сахара, пожалуйста."),
        ("female", "Хорошо. Вот Ваш чай."),
        ("male", "Спасибо большое."),
        ("female", "До свидания!"),
    ]
    phrases = [
        ("Добрый день", "Good afternoon"),
        ("Можно чай, пожалуйста?", "Could I have some tea, please?"),
        ("Сколько он стоит?", "How much does it cost?"),
        ("Без сахара", "No sugar"),
        ("Спасибо большое", "Thank you very much"),
        ("До свидания", "Goodbye"),
    ]
    return Lesson(
        title="В кафе",
        male_label="Посетитель",
        female_label="Бариста",
        turns=[{"speaker": speaker, "text": text} for speaker, text in lines],
        phrases=[{"russian": ru, "english": en} for ru, en in phrases],
    )


def wav(frame):
    stream = BytesIO()
    with wave.open(stream, "wb") as output:
        output.setparams((1, 2, SAMPLE_RATE, 0, "NONE", "not compressed"))
        output.writeframes(frame * 2400)
    return stream.getvalue()


def message(text, user_id=123):
    return {
        "chat": {"type": "private", "id": 456},
        "from": {"id": user_id},
        "text": text,
    }


def test_rejects_phrases_that_are_absent_or_duplicated(lesson):
    for replacement in ("Чайник", "До свидания"):
        data = lesson.model_dump()
        data["phrases"][0]["russian"] = replacement
        with pytest.raises(ValidationError, match="Six distinct phrases"):
            Lesson.model_validate(data)


def test_lesson_audio_and_telegram_delivery(lesson, tmp_path, monkeypatch):
    model = Mock()
    model.models.generate_content.return_value = SimpleNamespace(
        text=lesson.model_dump_json()
    )
    female_sample = b"\x02\x00"
    male_sample = b"\x01\x00"
    voices = []
    spoken = []
    model_files = ["ru_RU-dmitri-medium", "ru_RU-irina-medium"]
    for name in model_files:
        (tmp_path / f"{name}.onnx").touch()
        (tmp_path / f"{name}.onnx.json").touch()

    def load(voice_path):
        name = voice_path.stem
        frame = male_sample if name == model_files[0] else female_sample

        def synthesize(text, output):
            voices.append(name)
            spoken.append(text)
            output.setparams((1, 2, SAMPLE_RATE, 0, "NONE", "not compressed"))
            output.writeframes(frame * 2400)

        return Mock(synthesize_wav=synthesize)

    loader = Mock(side_effect=load)
    monkeypatch.setattr("app.podcast.audio.PiperVoice.load", loader)
    speech = PiperSpeech(tmp_path)
    telegram_calls = []

    def telegram_reply(request):
        telegram_calls.append((request.url.path.rsplit("/", 1)[-1], request.read()))
        return httpx.Response(200, json={"ok": True, "result": {}})

    def render(generated):
        with wave.open(BytesIO(assemble_dialogue(generated, speech)), "rb") as audio:
            assert audio.readframes(2400) == male_sample * 2400
            pause_frames = SAMPLE_RATE * 450 // 1000
            assert audio.readframes(pause_frames) == b"\0\0" * pause_frames
            assert audio.readframes(2400) == female_sample * 2400
        return b"test audio attachment"

    with httpx.Client(transport=httpx.MockTransport(telegram_reply)) as http:
        handle_message(
            Telegram(http, "test"),
            message("At a café\nOrder green tea"),
            123,
            lambda topic, desc, level: generate_lesson(
                model, "test-model", topic, desc, level
            ),
            render,
        )

    assert (
        "Order green tea" in model.models.generate_content.call_args.kwargs["contents"]
    )
    assert (
        "CEFR level A1"
        in model.models.generate_content.call_args.kwargs["config"].system_instruction
    )
    assert loader.call_count == 2
    assert voices == model_files * 4
    assert spoken == [turn.text for turn in lesson.turns]
    assert [method for method, _ in telegram_calls] == ["sendMessage"] * 3 + [
        "sendAudio"
    ]
    assert b"Six+useful+phrases" in telegram_calls[2][1]
    assert b'filename="russian-dialogue.mp3"' in telegram_calls[-1][1]
    assert b"test audio attachment" in telegram_calls[-1][1]


def test_access_and_audio_failure(lesson):
    telegram = Mock()
    generate = Mock(return_value=lesson)
    render = Mock(side_effect=RuntimeError)
    handle_message(
        telegram, message("Café\nOrder tea", user_id=789), 123, generate, render
    )
    telegram.send.assert_not_called()
    generate.assert_not_called()

    handle_message(telegram, message("Café\nOrder tea"), 123, generate, render)
    messages = [call.args[1] for call in telegram.send.call_args_list]
    assert messages[1] == f"A1 · {lesson.transcript()}"
    assert messages[2] == lesson.vocabulary()
    assert "couldn’t make the audio" in messages[-1]
    telegram.send_audio.assert_not_called()


@pytest.mark.parametrize(
    ("header", "level", "turn_count", "max_turns", "guidance"),
    [
        ("Level: a2", Level.A2, 10, 14, "follow-up questions"),
        ("Level: B1", Level.B1, 16, 18, "a polite resolution"),
    ],
)
def test_higher_level_reaches_generation_and_audio(
    lesson, header, level, turn_count, max_turns, guidance
):
    data = lesson.model_dump()
    data["turns"] = (data["turns"] * 2)[:turn_count]
    advanced_lesson = Lesson.model_validate(data)
    model = Mock()
    model.models.generate_content.return_value.text = advanced_lesson.model_dump_json()
    telegram = Mock()
    render = Mock(return_value=b"mp3")
    handle_message(
        telegram,
        message(f"{header}\nAt a café\nAsk about dairy-free options"),
        123,
        lambda topic, desc, selected: generate_lesson(
            model, "test-model", topic, desc, selected
        ),
        render,
    )
    config = model.models.generate_content.call_args.kwargs["config"]
    assert f"CEFR level {level}" in config.system_instruction
    assert guidance in config.system_instruction
    assert config.response_json_schema["properties"]["turns"]["maxItems"] == max_turns
    render.assert_called_once_with(advanced_lesson)
    telegram.send_audio.assert_called_once_with(456, f"{level} · В кафе", b"mp3")


def test_unknown_level_returns_options_without_generation():
    telegram, generate, render = Mock(), Mock(), Mock()
    handle_message(
        telegram, message("Level: B2\nAt a café\nOrder some tea"), 123, generate, render
    )
    telegram.send.assert_called_once_with(
        456, "Choose Level: A1, Level: A2, or Level: B1."
    )
    generate.assert_not_called()


def test_episode_uses_requested_topic_and_generated_speaker_labels(lesson):
    turns = [
        "Где купить билет?",
        "Билет можно купить здесь.",
        "Поезд уже на платформе?",
        "Поезд задерживается на десять минут.",
        "С какой платформы он отправится?",
        "Со второй платформы.",
        "Спасибо за помощь.",
        "Счастливого пути!",
    ]
    model = Mock()
    payload = {
        "title": "На вокзале",
        "male_label": "Пассажир",
        "female_label": "Кассир",
        "turns": [
            {"speaker": turn.speaker, "text": line}
            for turn, line in zip(lesson.turns, turns, strict=True)
        ],
        "phrases": [{"russian": line, "english": "Translation"} for line in turns[:6]],
    }
    model.models.generate_content.return_value.text = json.dumps(
        payload, ensure_ascii=False
    )
    episode = generate_lesson(model, "test-model", "At a station", "Ask about a delay.")

    request = model.models.generate_content.call_args.kwargs
    assert json.loads(request["contents"]) == {
        "topic": "At a station",
        "description": "Ask about a delay.",
    }
    assert "café" not in request["config"].system_instruction.lower()
    assert "Пассажир: Где купить билет?" in episode.transcript()
    assert "Кассир: Билет можно купить здесь." in episode.transcript()


@pytest.mark.skipif(not shutil.which("ffmpeg"), reason="requires FFmpeg")
def test_mp3_encoder_produces_decodable_audio():
    mp3 = encode_mp3(wav(b"\x11\x00"))
    decoded = subprocess.run(
        [
            "ffmpeg",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "mp3",
            "-i",
            "pipe:0",
            "-f",
            "s16le",
            "pipe:1",
        ],
        input=mp3,
        capture_output=True,
        check=True,
        timeout=10,
    )
    assert len(decoded.stdout) >= 2400 * 2
