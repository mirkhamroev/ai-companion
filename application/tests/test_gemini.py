import json

import httpx
from app.ai import Gemini
from app.config import Settings
from google import genai
from pydantic import SecretStr


def test_gemini_sdk_sends_prompt_and_parses_structured_reply(monkeypatch):
    # Use the actual SDK serializer and response parser without an external model call.
    settings = Settings(
        _env_file=None, gemini_api_key=SecretStr("test-key"), gemini_model="test-model"
    )
    real_client = genai.Client

    def handle(request):
        assert request.url.path.endswith("/models/test-model:generateContent")
        assert int(request.headers["X-Server-Timeout"]) >= 10
        body = json.loads(request.content)
        assert body["contents"][0]["parts"][0]["text"] == "test prompt"
        assert body["generationConfig"]["responseMimeType"] == "application/json"
        return httpx.Response(
            200,
            json={
                "candidates": [
                    {
                        "content": {
                            "role": "model",
                            "parts": [
                                {
                                    "text": json.dumps(
                                        {"answer": "hello", "summary": "greetings"}
                                    )
                                }
                            ],
                        },
                        "finishReason": "STOP",
                    }
                ]
            },
        )

    def client(api_key, http_options):
        http_options.async_client_args = {"transport": httpx.MockTransport(handle)}
        return real_client(api_key=api_key, vertexai=False, http_options=http_options)

    monkeypatch.setattr(genai, "Client", client)
    reply = Gemini(settings)("test prompt")
    assert (reply.answer, reply.summary) == ("hello", "greetings")
