import json
import re
from dataclasses import dataclass
from enum import StrEnum
from typing import Annotated, Literal

from google import genai
from google.genai import types
from pydantic import BaseModel, Field, StringConstraints, model_validator

ShortText = Annotated[
    str, StringConstraints(strip_whitespace=True, min_length=1, max_length=160)
]


class Level(StrEnum):
    A1 = "A1"
    A2 = "A2"
    B1 = "B1"


@dataclass(frozen=True)
class LevelGuide:
    min_turns: int
    max_turns: int
    instruction: str


LEVEL_GUIDES = {
    Level.A1: LevelGuide(
        8,
        14,
        "Aim for about 80–110 Russian words. Use short, simple "
        "sentences, everyday vocabulary, and natural repetition.",
    ),
    Level.A2: LevelGuide(
        10,
        14,
        "Aim for about 110–150 Russian words. Vary common phrases, "
        "ask follow-up questions, and connect ideas with и, но or потому что.",
    ),
    Level.B1: LevelGuide(
        12,
        18,
        "Aim for about 150–200 Russian words. Include reasons, "
        "comparisons, a small complication and a polite resolution. Use "
        "natural connectors such as поэтому or если and keep rare slang out.",
    ),
}


class Turn(BaseModel):
    speaker: Literal["male", "female"]
    text: ShortText


class Phrase(BaseModel):
    russian: ShortText
    english: ShortText


def words(text: str) -> str:
    return " ".join(re.findall(r"\w+", text.casefold()))


class Lesson(BaseModel):
    title: ShortText
    male_label: ShortText
    female_label: ShortText
    turns: list[Turn] = Field(min_length=8, max_length=18)
    phrases: list[Phrase] = Field(min_length=6, max_length=6)

    @model_validator(mode="after")
    def check_dialogue(self):
        if {turn.speaker for turn in self.turns} != {"male", "female"}:
            raise ValueError("Both speakers must have dialogue")
        if any(
            not re.search(r"[а-яё]", turn.text, re.IGNORECASE) for turn in self.turns
        ):
            raise ValueError("Every turn must contain Russian speech")
        lines = [f" {words(turn.text)} " for turn in self.turns]
        phrases = [words(phrase.russian) for phrase in self.phrases]
        if len(set(phrases)) != 6 or any(
            not phrase or not any(f" {phrase} " in line for line in lines)
            for phrase in phrases
        ):
            raise ValueError("Six distinct phrases must occur in the dialogue")
        return self

    def transcript(self) -> str:
        roles = {"male": self.male_label, "female": self.female_label}
        dialogue = "\n".join(
            f"{roles[turn.speaker]}: {turn.text}" for turn in self.turns
        )
        return f"{self.title}\n\n{dialogue}"

    def vocabulary(self) -> str:
        items = "\n".join(
            f"{i}. {phrase.russian} — {phrase.english}"
            for i, phrase in enumerate(self.phrases, 1)
        )
        return f"Six useful phrases\n\n{items}"


PROMPT = (
    "Write a Russian listening lesson centered on the user's topic. Follow the description "
    "for the setting, situation, and details. If the user supplies an abstract topic, "
    "have the speakers discuss that topic. Use two adult speakers, one male and one female, "
    "and choose roles or names that fit the topic. Set male_label and female_label to short, "
    "distinct Russian names or roles. Give the lesson a Russian title. Match the level of "
    "formality to the speakers' relationship. Keep speech in Russian only. "
    "Put only the words to be spoken in turn text. Spell out numbers. Do not add stage "
    "directions, labels, or markdown. Pick exactly six distinct practical Russian phrases "
    "that occur verbatim in the dialogue and give a short English translation for each."
)


def generate_lesson(
    client: genai.Client,
    model: str,
    topic: str,
    description: str,
    level: Level = Level.A1,
) -> Lesson:
    guide = LEVEL_GUIDES[level]
    schema = Lesson.model_json_schema()
    schema["properties"]["turns"].update(
        minItems=guide.min_turns, maxItems=guide.max_turns
    )
    reply = client.models.generate_content(
        model=model,
        contents=json.dumps(
            {"topic": topic, "description": description}, ensure_ascii=False
        ),
        config=types.GenerateContentConfig(
            system_instruction=(
                f"{PROMPT} Target CEFR level {level}. Use {guide.min_turns}–{guide.max_turns} turns. "
                f"{guide.instruction}"
            ),
            response_mime_type="application/json",
            response_json_schema=schema,
        ),
    )
    lesson = Lesson.model_validate_json(reply.text or "")
    if not guide.min_turns <= len(lesson.turns) <= guide.max_turns:
        raise ValueError(f"Dialogue turn count is out of range for {level}")
    return lesson
