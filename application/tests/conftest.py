import json
import os
from collections import deque
from types import SimpleNamespace
from uuid import uuid4

import pytest
from alembic import command
from alembic.config import Config
from app.ai import Reply, build_graph
from app.config import Settings
from app.database import connect
from app.main import create_app
from app.worker import Worker
from fastapi.testclient import TestClient
from sqlalchemy import create_engine, text
from sqlalchemy.engine import make_url


@pytest.fixture
def db(tmp_path, monkeypatch):
    # Give each PostgreSQL test a private schema. The default offline suite uses a fresh SQLite file.
    url = os.environ.get("TEST_POSTGRES_URL")
    admin = None
    if url:
        admin = create_engine(url)
        schema = "companion_test_" + uuid4().hex
        with admin.begin() as session:
            session.execute(text(f"CREATE SCHEMA {schema}"))
        url = (
            make_url(url)
            .update_query_dict({"options": f"-csearch_path={schema}"})
            .render_as_string(hide_password=False)
        )
    else:
        url = f"sqlite:///{tmp_path}/test.sqlite"
    monkeypatch.setenv("DATABASE_URL", url)
    factory = connect(url)
    try:
        command.upgrade(Config("alembic.ini"), "head")
        yield factory
    finally:
        factory.kw["bind"].dispose()
        if admin:
            with admin.begin() as session:
                session.execute(text(f"DROP SCHEMA {schema} CASCADE"))
            admin.dispose()


class Queue:
    def __init__(self):
        self.jobs, self.confirmed, self.next_id = deque(), [], 100

    def add(self, payload):
        self.jobs.append((self.next_id, payload))
        self.next_id += 1
        return self.next_id - 1

    def take(self):
        return self.jobs.popleft() if self.jobs else None

    def confirm(self, queue_id):
        self.confirmed.append(queue_id)


def account(client, name):
    form = {"username": name, "passphrase": "correct horse", "personality": "warm"}
    assert client.post("/auth/register", json=form).status_code == 201
    raw = client.post("/auth/login", json=form).json()["token"]
    return {"Authorization": f"Bearer {raw}"}


@pytest.fixture
def system(db):
    settings = Settings(_env_file=None)
    queue = Queue()
    prompts = []

    def generate(prompt):
        prompts.append(json.loads(prompt))
        return Reply(answer="Hello from the companion", summary="The user likes tea.")

    graph = build_graph(db, settings, generate)
    with TestClient(create_app(settings, db, queue)) as client:
        owner = account(client, "owner")
        cid = client.post(
            "/conversations", headers=owner, json={"title": "Tea"}
        ).json()["id"]
        yield SimpleNamespace(
            db=db,
            client=client,
            queue=queue,
            owner=owner,
            cid=cid,
            settings=settings,
            graph=graph,
            prompts=prompts,
            worker=Worker(db, queue, graph, settings),
        )


@pytest.fixture
def send(system):
    def submit(content="Oolong?"):
        return system.client.post(
            f"/conversations/{system.cid}/messages",
            headers=system.owner,
            json={"content": content},
        )

    return submit
