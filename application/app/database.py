from datetime import UTC, datetime
from uuid import UUID, uuid4

from sqlalchemy import (
    CheckConstraint,
    DateTime,
    ForeignKey,
    Index,
    String,
    Text,
    UniqueConstraint,
    create_engine,
    text,
)
from sqlalchemy.engine import make_url
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column, sessionmaker


def now():
    return datetime.now(UTC)


class Base(DeclarativeBase):
    pass


class Record:
    id: Mapped[UUID] = mapped_column(primary_key=True, default=uuid4)
    created_at: Mapped[datetime] = mapped_column(DateTime(timezone=True), default=now)


class User(Record, Base):
    __tablename__ = "users"
    username: Mapped[str] = mapped_column(String(64), unique=True)
    password_hash: Mapped[str] = mapped_column(Text)
    personality: Mapped[str] = mapped_column(Text)


class LoginSession(Record, Base):
    __tablename__ = "sessions"
    user_id: Mapped[UUID] = mapped_column(ForeignKey("users.id"), index=True)
    token_hash: Mapped[str] = mapped_column(String(64), unique=True)
    expires_at: Mapped[datetime] = mapped_column(DateTime(timezone=True))
    revoked_at: Mapped[datetime | None] = mapped_column(DateTime(timezone=True))


class Conversation(Record, Base):
    __tablename__ = "conversations"
    user_id: Mapped[UUID] = mapped_column(ForeignKey("users.id"), index=True)
    title: Mapped[str] = mapped_column(String(200))
    summary: Mapped[str] = mapped_column(Text, default="")
    updated_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), default=now, onupdate=now
    )


class Message(Record, Base):
    __tablename__ = "messages"
    __table_args__ = (
        UniqueConstraint("conversation_id", "position"),
        CheckConstraint(
            "(role = 'user' AND reply_to IS NULL) OR "
            "(role = 'assistant' AND reply_to IS NOT NULL)",
            name="message_role",
        ),
    )
    conversation_id: Mapped[UUID] = mapped_column(ForeignKey("conversations.id"))
    position: Mapped[int]
    role: Mapped[str] = mapped_column(String(10))
    content: Mapped[str] = mapped_column(Text)
    # Each job has one originating message. Only one assistant can answer it.
    reply_to: Mapped[UUID | None] = mapped_column(
        ForeignKey("messages.id"), unique=True
    )


class Job(Record, Base):
    __tablename__ = "jobs"
    __table_args__ = (
        Index(
            "one_open_job_per_conversation",
            "conversation_id",
            unique=True,
            postgresql_where=text("status <> 'completed'"),
            sqlite_where=text("status <> 'completed'"),
        ),
    )
    conversation_id: Mapped[UUID] = mapped_column(
        ForeignKey("conversations.id"), index=True
    )
    message_id: Mapped[UUID] = mapped_column(ForeignKey("messages.id"), unique=True)
    # Decimal text can represent the entire unsigned Rust u64 range on both databases.
    queue_id: Mapped[str | None] = mapped_column(String(20))
    status: Mapped[str] = mapped_column(String(24), default="submitting")
    result: Mapped[str | None] = mapped_column(Text)
    detail: Mapped[str | None] = mapped_column(Text)
    claim: Mapped[UUID | None]
    claim_until: Mapped[datetime | None] = mapped_column(DateTime(timezone=True))
    updated_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), default=now, onupdate=now
    )


def connect(url):
    url = make_url(url)
    options = {}
    if url.get_backend_name() == "postgresql":
        # A disconnected database or blocked row lock should give the delivery back to the queue.
        options["pool_timeout"] = 3
        options["connect_args"] = {
            "connect_timeout": 3,
            "options": f"{url.query.get('options', '')} -cstatement_timeout=3000".strip(),
        }
    return sessionmaker(
        create_engine(url, pool_pre_ping=True, hide_parameters=True, **options),
        expire_on_commit=False,
    )
