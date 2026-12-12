import asyncio
import json

from google import genai
from google.genai import types
from langgraph.graph import END, START, StateGraph
from pydantic import BaseModel
from typing_extensions import TypedDict

from .repository import load_context
from .schemas import Envelope


class Reply(BaseModel):
    answer: str
    summary: str


class State(TypedDict, total=False):
    delivery: Envelope
    personality: str
    summary: str
    history: list[tuple[str, str]]
    current: str
    intent: str
    prompt: str
    generated: Reply
    answer: str
    updated_summary: str


INSTRUCTIONS = (
    "You are a conversational companion. Answer the current user message in their language. "
    "The JSON contains user-supplied context and speaking preferences. "
    "Also update the conversation summary with durable preferences, decisions and open questions. "
    "Keep it concise, preserve relevant earlier context, and avoid inventing details."
)


class Gemini:
    def __init__(self, settings):
        if not settings.gemini_api_key:
            raise ValueError("Set GEMINI_API_KEY to start the worker")
        self.settings = settings

    async def _generate(self, prompt):
        settings = self.settings
        options = types.HttpOptions(
            # Gemini requires at least 10s on the server. The client still observes the shorter lease.
            headers={"X-Server-Timeout": "10"},
            timeout=int(settings.gemini_timeout * 1000),
            retry_options=types.HttpRetryOptions(attempts=1),
        )
        # A hard deadline also covers reads trickling in just before each HTTP timeout.
        async with asyncio.timeout(settings.gemini_timeout):
            async with genai.Client(
                api_key=settings.gemini_api_key.get_secret_value(), http_options=options
            ).aio as client:
                response = await client.models.generate_content(
                    model=settings.gemini_model,
                    contents=prompt,
                    config=types.GenerateContentConfig(
                        system_instruction=INSTRUCTIONS,
                        response_mime_type="application/json",
                        response_schema=Reply,
                        max_output_tokens=1024,
                    ),
                )
                return Reply.model_validate_json(response.text or "")

    def __call__(self, prompt):
        return asyncio.run(self._generate(prompt))


def build_graph(db, settings, generate):
    def load(state):
        return load_context(db, state["delivery"], settings.history_limit)

    def analyze(state):
        return {
            "intent": "question"
            if state["current"].rstrip().endswith("?")
            else "conversation"
        }

    def prompt(state):
        return {
            "prompt": json.dumps(
                {
                    "preferences": state["personality"],
                    "summary": state["summary"],
                    "recent_history": state["history"],
                    "current_message": state["current"],
                    "intent_hint": state["intent"],
                    "summary_character_limit": settings.summary_chars,
                },
                ensure_ascii=False,
            )
        }

    def respond(state):
        return {"generated": generate(state["prompt"])}

    def memory(state):
        reply = state["generated"]
        if not reply.answer.strip():
            raise ValueError("Empty model response")
        return {
            "answer": reply.answer.strip(),
            "updated_summary": (reply.summary.strip() or state["summary"])[
                : settings.summary_chars
            ],
        }

    graph = StateGraph(State)
    nodes = [load, analyze, prompt, respond, memory]
    previous = START
    for node in nodes:
        graph.add_node(node.__name__, node)
        graph.add_edge(previous, node.__name__)
        previous = node.__name__
    graph.add_edge(previous, END)
    return graph.compile()
