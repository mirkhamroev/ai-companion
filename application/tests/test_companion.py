from datetime import timedelta
from uuid import UUID, uuid4

import pytest
from app import repository
from app.ai import build_graph
from app.database import Conversation, Job, LoginSession, Message, User, now
from app.main import create_app
from app.queue_client import QueueError, QueueUnavailable
from conftest import account
from fastapi.testclient import TestClient
from sqlalchemy import event, select, update
from sqlalchemy.exc import OperationalError


def test_credentials_expiry_and_revocation(system):
    s = system
    form = {"username": "owner", "passphrase": "incorrect", "personality": "friendly"}
    assert s.client.post("/auth/register", json=form).status_code == 409
    assert s.client.post("/auth/login", json=form).status_code == 401
    assert s.client.get("/users/me", headers=s.owner).json()["username"] == "owner"
    assert s.client.get("/users/me").status_code == 401
    with s.db.begin() as db:
        user = db.scalar(select(User))
        login = db.scalar(select(LoginSession))
        assert (
            user.password_hash.startswith("$argon2id$")
            and login.token_hash not in s.owner["Authorization"]
        )
        login.expires_at = now() - timedelta(seconds=1)
    assert s.client.get("/users/me", headers=s.owner).status_code == 401
    headers = account(s.client, "second")
    assert s.client.post("/auth/logout", headers=headers).status_code == 204
    assert s.client.get("/users/me", headers=headers).status_code == 401


def test_resources_are_owner_scoped(system, send):
    s = system
    jid = send().json()["id"]
    other = account(s.client, "other")
    assert s.client.get("/conversations", headers=other).json() == []
    for path in (
        f"/jobs/{jid}",
        f"/conversations/{s.cid}/messages",
        f"/conversations/{s.cid}/active-job",
    ):
        assert s.client.get(path, headers=other).status_code == 404
    assert s.client.post(f"/jobs/{jid}/retry", headers=other).status_code == 404
    assert (
        s.client.post(
            f"/conversations/{s.cid}/messages", headers=other, json={"content": "x"}
        ).status_code
        == 404
    )


def test_conversation_round_trip_and_restart(system, send):
    s = system
    response = send()
    assert response.status_code == 202 and response.json()["status"] == "queued"
    assert send("too soon").status_code == 409
    assert s.worker.once() == "processed"
    assert s.queue.confirmed == [100]
    job = s.client.get("/jobs/" + response.json()["id"], headers=s.owner).json()
    assert job["status"] == "completed" and job["result"] == "Hello from the companion"

    with TestClient(create_app(s.settings)) as restarted:
        history = restarted.get(
            f"/conversations/{s.cid}/messages", headers=s.owner
        ).json()
    assert [(m["role"], m["position"]) for m in history] == [
        ("user", 1),
        ("assistant", 2),
    ]
    assert s.prompts[0]["recent_history"] == []
    assert s.prompts[0]["current_message"] == "Oolong?"
    assert send("What about green tea?").status_code == 202
    s.worker.once()
    assert s.prompts[1]["summary"] == "The user likes tea."
    assert s.prompts[1]["recent_history"] == [
        ["user", "Oolong?"],
        ["assistant", job["result"]],
    ]


def fail(*_):
    raise QueueError("test interruption")


@pytest.mark.parametrize(
    "failure, expected", [(QueueUnavailable, "unavailable"), (QueueError, "uncertain")]
)
def test_unsuccessful_add_returns_durable_id(
    system, send, monkeypatch, failure, expected
):
    s = system

    def unavailable(payload):
        raise failure()

    with monkeypatch.context() as m:
        m.setattr(s.queue, "add", unavailable)
        response = send()
    assert response.status_code == 503
    job = response.json()
    assert job["status"] == expected
    jid = UUID(job["id"])
    if expected == "uncertain":
        assert s.client.post(f"/jobs/{jid}/retry", headers=s.owner).status_code == 409
        with s.db.begin() as db:
            db.execute(
                update(Job)
                .where(Job.id == jid)
                .values(updated_at=now() - timedelta(hours=1))
            )
        assert (
            s.client.get(f"/jobs/{jid}", headers=s.owner).json()["status"] == "stalled"
        )
    retry = s.client.post(f"/jobs/{jid}/retry", headers=s.owner)
    assert retry.status_code == 202 and retry.json()["id"] == str(jid)
    assert s.queue.jobs[0][1].application_job_id == jid


def test_fast_worker_finishes_before_add_reply(system, send, monkeypatch):
    s = system
    add = s.queue.add

    def immediate(payload):
        queue_id = add(payload)
        s.worker.once()
        return queue_id

    monkeypatch.setattr(s.queue, "add", immediate)
    assert send().json()["status"] == "completed"


@pytest.mark.parametrize("failure", ["gemini", "database"])
def test_failed_generation_or_commit_never_confirms(system, send, failure):
    s = system
    job_id = UUID(send().json()["id"])
    delivery = s.queue.jobs[0]

    def lose_database(mapper, connection, message):
        if message.role == "assistant":
            raise OperationalError("test", {}, OSError())

    if failure == "gemini":
        s.worker.graph = build_graph(s.db, s.settings, fail)
    else:
        # Fail during the transaction flush, after the graph generated a valid answer.
        event.listen(Message, "before_insert", lose_database)
    try:
        with pytest.raises((QueueError, OperationalError)):
            s.worker.once()
    finally:
        if failure == "database":
            event.remove(Message, "before_insert", lose_database)
    assert s.queue.confirmed == []
    history = s.client.get(f"/conversations/{s.cid}/messages", headers=s.owner).json()
    assert [m["role"] for m in history] == ["user"]
    with s.db() as db:
        assert db.get(Job, job_id).result is None
        assert db.get(Conversation, UUID(s.cid)).summary == ""
    s.queue.jobs.append(delivery)
    s.worker.graph = s.graph
    assert s.worker.once() == "processed" and s.queue.confirmed == [100]


def test_result_is_idempotent_after_lost_confirmation(system, send, monkeypatch):
    s = system
    send()
    delivery = s.queue.jobs[0]
    with monkeypatch.context() as m:
        m.setattr(s.queue, "confirm", fail)
        with pytest.raises(QueueError):
            s.worker.once()
    s.queue.jobs.append(delivery)
    assert s.worker.once() == "processed"
    assert len(s.prompts) == 1 and s.queue.confirmed == [100]
    history = s.client.get(f"/conversations/{s.cid}/messages", headers=s.owner).json()
    assert len(history) == 2


def test_foreign_delivery_and_concurrent_claim(system, send):
    s = system
    send()
    qid, payload = s.queue.jobs[0]
    s.queue.jobs.appendleft((qid, payload.model_copy(update={"user_id": uuid4()})))
    with pytest.raises(ValueError):
        s.worker.once()
    _, token = repository.claim(s.db, payload, qid)
    assert s.worker.once() == "busy" and s.queue.confirmed == []
    with s.db.begin() as db:
        db.get(Job, payload.application_job_id).claim_until = now() - timedelta(
            seconds=1
        )
    _, replacement = repository.claim(s.db, payload, qid)
    assert not repository.complete(s.db, payload, token, "old", "old")
    assert repository.complete(s.db, payload, replacement, "new", "new")


def test_worker_waits_on_empty_and_backs_off_on_disconnect(system, monkeypatch):
    waits = []

    class Stop:
        def is_set(self):
            return len(waits) == 3

        def wait(self, seconds):
            waits.append(seconds)

    actions = iter([None, QueueUnavailable(), QueueUnavailable()])

    def take():
        value = next(actions)
        if value:
            raise value

    monkeypatch.setattr(system.queue, "take", take)
    system.worker.run(Stop())
    assert waits == [0.75, 0.75, 1.5]


def test_simultaneous_submissions_serialize_in_postgres(system, send):
    from concurrent.futures import ThreadPoolExecutor
    from threading import Barrier

    if system.db.kw["bind"].dialect.name != "postgresql":
        pytest.skip("requires PostgreSQL row locking")
    barrier = Barrier(2)

    def submit(content):
        barrier.wait(timeout=3)
        return send(content).status_code

    with ThreadPoolExecutor(max_workers=2) as pool:
        assert sorted(pool.map(submit, ["first", "second"])) == [202, 409]
    assert len(system.queue.jobs) == 1
