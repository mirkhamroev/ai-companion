from datetime import UTC, timedelta
from uuid import uuid4

from fastapi import HTTPException
from sqlalchemy import func, select, update

from .database import Conversation, Job, Message, User, now
from .queue_client import QueueError, QueueUnavailable
from .schemas import Envelope, JobView


def create_conversation(db, owner, title):
    with db.begin() as session:
        chat = Conversation(user_id=owner, title=title)
        session.add(chat)
    return chat


def list_conversations(db, owner):
    with db() as session:
        return session.scalars(
            select(Conversation)
            .where(Conversation.user_id == owner)
            .order_by(Conversation.updated_at.desc(), Conversation.id)
        ).all()


def history(db, owner, cid):
    with db() as session:
        conversation(session, owner, cid)
        return session.scalars(
            select(Message)
            .where(Message.conversation_id == cid)
            .order_by(Message.position)
        ).all()


def conversation(session, owner, cid, lock=False):
    stmt = select(Conversation).where(
        Conversation.id == cid, Conversation.user_id == owner
    )
    item = session.scalar(stmt.with_for_update() if lock else stmt)
    if item is None:
        raise HTTPException(404, "Conversation not found")
    return item


def owned_job(session, owner, jid, lock=False):
    stmt = (
        select(Job)
        .join(Conversation)
        .where(Job.id == jid, Conversation.user_id == owner)
    )
    job = session.scalar(stmt.with_for_update(of=Job) if lock else stmt)
    if job is None:
        raise HTTPException(404, "Job not found")
    return job


def open_job(session, cid):
    return session.scalar(
        select(Job).where(Job.conversation_id == cid, Job.status != "completed")
    )


def utc_time(value):
    # SQLite returns naive datetimes for our UTC writes. PostgreSQL can return any UTC offset.
    return value if value.tzinfo else value.replace(tzinfo=UTC)


def envelope(job, owner):
    return Envelope(
        application_job_id=job.id,
        message_id=job.message_id,
        conversation_id=job.conversation_id,
        user_id=owner,
    )


def prepare_message(db, owner, cid, content):
    with db.begin() as session:
        chat = conversation(session, owner, cid, lock=True)
        current = open_job(session, cid)
        if current:
            raise HTTPException(409, f"Conversation is waiting for job {current.id}")
        last = session.scalar(
            select(func.max(Message.position)).where(Message.conversation_id == cid)
        )
        message = Message(
            conversation_id=cid, position=(last or 0) + 1, content=content, role="user"
        )
        session.add(message)
        session.flush()
        job = Job(conversation_id=cid, message_id=message.id)
        session.add(job)
        chat.updated_at = now()
        session.flush()
        return envelope(job, owner)


def view(job, settings):
    status, detail = job.status, job.detail
    if status not in ("completed", "unavailable") and (
        now() - utc_time(job.updated_at) >= timedelta(seconds=settings.stalled_seconds)
    ):
        status, detail = "stalled", "No recent progress. Queue retry state is unknown."
    return JobView(id=job.id, status=status, result=job.result, detail=detail)


def prepare_retry(db, owner, jid, settings):
    with db.begin() as session:
        job = owned_job(session, owner, jid, lock=True)
        if view(job, settings).status not in ("stalled", "unavailable"):
            raise HTTPException(409, "Job is still active or has completed")
        job.status, job.updated_at, job.detail = "submitting", now(), None
        job.claim, job.claim_until = None, None
        return envelope(job, owner)


def dispatch(db, queue, payload, settings):
    try:
        queue_id = str(queue.add(payload))
        status, detail = "queued", None
    except QueueUnavailable:
        queue_id, status, detail = (
            None,
            "unavailable",
            "Could not connect to queue. Retry this job.",
        )
    except QueueError:
        queue_id, status, detail = (
            None,
            "uncertain",
            "ADD outcome unknown. Check this job before retrying.",
        )
    with db.begin() as session:
        # A worker can finish between ADD and the reply. Only advance our own submitting state.
        session.execute(
            update(Job)
            .where(Job.id == payload.application_job_id, Job.status == "submitting")
            .values(status=status, detail=detail, queue_id=queue_id)
        )
        return view(session.get(Job, payload.application_job_id), settings)


def delivery_job(session, payload):
    job = session.get(Job, payload.application_job_id, with_for_update=True)
    if (
        not job
        or job.conversation_id != payload.conversation_id
        or job.message_id != payload.message_id
    ):
        raise ValueError("Unknown delivery")
    chat = session.get(Conversation, job.conversation_id)
    message = session.get(Message, job.message_id)
    if (
        chat.user_id != payload.user_id
        or message.conversation_id != chat.id
        or message.role != "user"
    ):
        raise ValueError("Invalid delivery relationships")
    return job


def claim(db, payload, queue_id):
    with db.begin() as session:
        job = delivery_job(session, payload)
        if job.status == "completed":
            return "completed", None
        if job.claim_until and utc_time(job.claim_until) > now():
            return "busy", None
        job.claim = uuid4()
        job.claim_until = now() + timedelta(seconds=9)
        job.status, job.queue_id, job.detail = "processing", str(queue_id), None
        return "claimed", job.claim


def load_context(db, payload, limit):
    with db() as session:
        job = delivery_job(session, payload)
        chat = session.get(Conversation, job.conversation_id)
        message = session.get(Message, job.message_id)
        recent = session.scalars(
            select(Message)
            .where(
                Message.conversation_id == chat.id, Message.position < message.position
            )
            .order_by(Message.position.desc())
            .limit(limit)
        ).all()
        return {
            "personality": session.get(User, chat.user_id).personality,
            "summary": chat.summary,
            "history": [(m.role, m.content) for m in reversed(recent)],
            "current": message.content,
        }


def complete(db, payload, token, answer, summary):
    with db.begin() as session:
        job = delivery_job(session, payload)
        if job.status == "completed":
            return True
        if job.claim != token or utc_time(job.claim_until) <= now():
            return False
        origin = session.get(Message, job.message_id)
        session.add(
            Message(
                conversation_id=job.conversation_id,
                position=origin.position + 1,
                role="assistant",
                reply_to=origin.id,
                content=answer,
            )
        )
        chat = session.get(Conversation, job.conversation_id)
        chat.summary, chat.updated_at = summary, now()
        job.result, job.status, job.detail = answer, "completed", None
        job.claim, job.claim_until = None, None
        return True


def release(db, jid, token):
    with db.begin() as session:
        session.execute(
            update(Job)
            .where(Job.id == jid, Job.claim == token)
            .values(
                status="queued",
                detail="Processing interrupted. Awaiting queue redelivery.",
                claim=None,
                claim_until=None,
            )
        )
