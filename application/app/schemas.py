from datetime import datetime
from typing import Annotated, Literal
from uuid import UUID

from pydantic import BaseModel, ConfigDict, Field, SecretStr, StringConstraints

Username = Annotated[
    str, StringConstraints(strip_whitespace=True, min_length=1, max_length=64)
]
Content = Annotated[
    str, StringConstraints(strip_whitespace=True, min_length=1, max_length=8000)
]
Status = Literal[
    "submitting",
    "unavailable",
    "uncertain",
    "queued",
    "processing",
    "completed",
    "stalled",
]


class Login(BaseModel):
    username: Username
    passphrase: SecretStr = Field(min_length=1, max_length=256)


class Registration(Login):
    passphrase: SecretStr = Field(min_length=8, max_length=256)
    personality: Annotated[
        str, StringConstraints(strip_whitespace=True, min_length=1, max_length=2000)
    ]


class Profile(BaseModel):
    model_config = ConfigDict(from_attributes=True)
    id: UUID
    username: str
    personality: str


class SessionToken(BaseModel):
    token: str
    expires_at: datetime


class NewConversation(BaseModel):
    title: Annotated[
        str, StringConstraints(strip_whitespace=True, min_length=1, max_length=200)
    ]


class ConversationView(NewConversation):
    model_config = ConfigDict(from_attributes=True)
    id: UUID
    updated_at: datetime


class NewMessage(BaseModel):
    content: Content


class MessageView(BaseModel):
    model_config = ConfigDict(from_attributes=True)
    id: UUID
    role: Literal["assistant", "user"]
    content: str
    position: int
    created_at: datetime


class JobView(BaseModel):
    id: UUID
    status: Status
    result: str | None
    detail: str | None


class Envelope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True)
    application_job_id: UUID
    user_id: UUID
    conversation_id: UUID
    message_id: UUID
