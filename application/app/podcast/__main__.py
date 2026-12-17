import argparse
import logging
import shutil
from time import sleep

import httpx
from google import genai
from google.genai import types
from pydantic import Field, SecretStr
from pydantic_settings import SettingsConfigDict

from ..config import Settings
from .audio import PiperSpeech, assemble_dialogue, encode_mp3
from .lesson import Level, generate_lesson

log = logging.getLogger(__name__)
HELP = (
    "Send a topic and a short description on separate lines. A1 is the default. "
    "Add Level: A2 or Level: B1 above the topic to change the difficulty.\n\n"
    "Level: A2\nAt the train station\nI want to buy a ticket and ask which platform to use."
)


class PodcastSettings(Settings):
    model_config = SettingsConfigDict(env_ignore_empty=True)
    telegram_bot_token: SecretStr | None = None
    telegram_allowed_user_id: int | None = Field(default=None, gt=0)
    podcast_gemini_model: str = "gemini-3.5-flash-lite"


class TelegramError(Exception):
    pass


class Telegram:
    def __init__(self, http: httpx.Client, token: str):
        self.http = http
        self.base = f"https://api.telegram.org/bot{token}"

    def call(self, method: str, *, data=None, files=None):
        response = self.http.post(f"{self.base}/{method}", data=data, files=files)
        if not response.is_success:
            raise TelegramError(f"{method} returned HTTP {response.status_code}")
        payload = response.json()
        if not payload["ok"]:
            raise TelegramError(f"{method} failed")
        return payload["result"]

    def updates(self, offset):
        data = {"timeout": 25, "allowed_updates": '["message"]'}
        if offset is not None:
            data["offset"] = offset
        return self.call("getUpdates", data=data)

    def send(self, chat_id: int, text: str):
        self.call("sendMessage", data={"chat_id": chat_id, "text": text})

    def send_audio(self, chat_id: int, title: str, mp3: bytes):
        self.call(
            "sendAudio",
            data={"chat_id": chat_id, "title": title[:64]},
            files={"audio": ("russian-dialogue.mp3", mp3, "audio/mpeg")},
        )


def handle_message(telegram, message, allowed_user_id, generate, render):
    chat = message.get("chat") or {}
    sender = message.get("from") or {}
    if chat.get("type") != "private" or sender.get("id") != allowed_user_id:
        return
    chat_id = chat["id"]
    text = message.get("text", "").strip()
    first_line, _, rest = text.partition("\n")
    label, _, selection = first_line.partition(":")
    level = Level.A1
    if label.strip().casefold() == "level":
        try:
            level = Level(selection.strip().upper())
        except ValueError:
            telegram.send(chat_id, "Choose Level: A1, Level: A2, or Level: B1.")
            return
        text = rest
    topic, _, description = text.partition("\n")
    topic, description = topic.strip(), description.strip()
    if (
        topic.startswith("/")
        or not topic
        or not description
        or len(topic) > 120
        or len(description) > 600
    ):
        telegram.send(chat_id, HELP)
        return
    telegram.send(
        chat_id,
        f"I’ll write your {level} Russian dialogue, then record it with two voices.",
    )

    try:
        lesson = generate(topic, description, level)
    except Exception as error:  # noqa: BLE001 - isolate a provider failure from the polling loop
        log.warning("Lesson generation failed (%s)", type(error).__name__)
        telegram.send(
            chat_id,
            "I couldn’t generate the dialogue. Please try sending your topic again.",
        )
        return

    telegram.send(chat_id, f"{level} · {lesson.transcript()}")
    telegram.send(chat_id, lesson.vocabulary())
    try:
        mp3 = render(lesson)
    except Exception as error:  # noqa: BLE001 - the learner already has the transcript
        log.warning("Audio rendering failed (%s)", type(error).__name__)
        telegram.send(
            chat_id, "The transcript and phrases are ready. I couldn’t make the audio."
        )
        return
    telegram.send_audio(chat_id, f"{level} · {lesson.title}", mp3)


def run(telegram, allowed_user_id, generate, render):
    offset = None
    while True:
        try:
            for update in telegram.updates(offset):
                try:
                    handle_message(
                        telegram,
                        update.get("message") or {},
                        allowed_user_id,
                        generate,
                        render,
                    )
                except (httpx.HTTPError, TelegramError, ValueError, KeyError) as error:
                    log.warning("Telegram delivery failed (%s)", type(error).__name__)
                offset = update["update_id"] + 1
        except (httpx.HTTPError, TelegramError, ValueError, KeyError) as error:
            log.warning("Telegram polling failed (%s)", type(error).__name__)
            sleep(3)


def main():
    parser = argparse.ArgumentParser(
        description="Run the Russian podcast Telegram bot."
    )
    parser.add_argument(
        "--show-user-ids",
        action="store_true",
        help="Show sender IDs for recent private messages without starting the bot.",
    )
    args = parser.parse_args()
    settings = PodcastSettings()
    if not settings.telegram_bot_token:
        raise SystemExit("Set TELEGRAM_BOT_TOKEN in the root .env.")
    if args.show_user_ids:
        with httpx.Client(timeout=40) as http:
            telegram = Telegram(http, settings.telegram_bot_token.get_secret_value())
            print("Send /start to your bot in a private chat.", flush=True)
            try:
                updates = telegram.updates(None)
            except (httpx.HTTPError, TelegramError, ValueError, KeyError):
                raise SystemExit(
                    "Could not receive Telegram updates. Check the token and stop any running bot instance."
                ) from None
            users = {
                message["from"]["id"]
                for update in updates
                if (message := update.get("message"))
                and message["chat"]["type"] == "private"
                and message.get("from")
            }
            for user in sorted(users):
                print(user)
            if not users:
                print("No private messages received. Run again and send /start.")
        return
    if not settings.telegram_allowed_user_id:
        raise SystemExit("Set TELEGRAM_ALLOWED_USER_ID in the root .env.")
    if not settings.gemini_api_key:
        raise SystemExit("Set GEMINI_API_KEY in the root .env.")
    if not shutil.which("ffmpeg"):
        raise SystemExit("Install FFmpeg and make ffmpeg available on PATH.")
    try:
        speech = PiperSpeech()
    except FileNotFoundError as error:
        raise SystemExit(
            f"{error}. Run the Piper voice download command in the README."
        ) from None

    logging.basicConfig(level=logging.WARNING)
    with (
        # Retry connection failures before a Telegram request has been sent.
        httpx.Client(
            timeout=httpx.Timeout(40, connect=8),
            transport=httpx.HTTPTransport(retries=2),
        ) as http,
        genai.Client(
            api_key=settings.gemini_api_key.get_secret_value(),
            http_options=types.HttpOptions(timeout=30_000),
        ) as model,
    ):
        telegram = Telegram(http, settings.telegram_bot_token.get_secret_value())
        try:
            telegram.call("getMe")
            webhook = telegram.call("getWebhookInfo")
        except (httpx.HTTPError, TelegramError, ValueError, KeyError):
            raise SystemExit(
                "Could not connect to Telegram. Check the bot token and connectivity."
            ) from None
        if webhook.get("url"):
            raise SystemExit(
                "This bot has an active webhook. Use a dedicated token for polling."
            )

        def generate(topic, description, level):
            return generate_lesson(
                model, settings.podcast_gemini_model, topic, description, level
            )

        def render(lesson):
            return encode_mp3(assemble_dialogue(lesson, speech))

        print(
            "Russian podcast bot is polling Telegram. Press Ctrl-C to stop.", flush=True
        )
        try:
            run(telegram, settings.telegram_allowed_user_id, generate, render)
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
