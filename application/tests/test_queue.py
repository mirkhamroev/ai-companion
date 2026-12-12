from uuid import uuid4

import pytest
from app.config import Settings
from app.queue_client import QueueClient, QueueError
from app.schemas import Envelope


class Socket:
    def __init__(self, *parts):
        self.parts = iter(parts)
        self.sent = None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        pass

    def sendall(self, data):
        self.sent = data

    def settimeout(self, value):
        assert value > 0

    def recv(self, size):
        return next(self.parts, b"")


@pytest.fixture
def client():
    return QueueClient(Settings(_env_file=None))


def wire(monkeypatch, *parts):
    sock = Socket(*parts)
    monkeypatch.setattr("socket.create_connection", lambda *_: sock)
    return sock


def test_real_wire_spelling_and_partial_replies(client, monkeypatch):
    payload = Envelope(**{key: uuid4() for key in Envelope.model_fields})
    sock = wire(monkeypatch, b"OK A", b"DD 18446744073709551615\n")
    assert client.add(payload) == 2**64 - 1
    assert sock.sent == b"ADD " + payload.model_dump_json().encode() + b"\n"
    sock = wire(
        monkeypatch, b"OK TAKEN 100 ", payload.model_dump_json().encode(), b"\n"
    )
    assert client.take() == (100, payload)
    assert sock.sent == b"TAKE\n"
    sock = wire(monkeypatch, b"OK CONFIRMED : 100, STATUS : true\n")
    client.confirm(100)
    assert sock.sent == b"CONFIRM 100\n"
    wire(monkeypatch, b"OK EMPTY\n")
    assert client.take() is None


@pytest.mark.parametrize(
    "parts",
    [
        [b""],
        [b"OK EMPTY"],
        [b"ERR unknown command\n"],
        [b"OK TAKEN 100 {}\n"],
        [b"OK EMPTY\nsecond\n"],
        [b"\xff\n"],
        [b"x" * 4096],
    ],
)
def test_rejects_malformed_frames(client, monkeypatch, parts):
    wire(monkeypatch, *parts)
    with pytest.raises(QueueError):
        client.take()


def test_refused_confirmation_and_invalid_numeric_id(client, monkeypatch):
    wire(monkeypatch, b"NOT CONFIRMED : 100, STATUS : false\n")
    with pytest.raises(QueueError):
        client.confirm(100)
    wire(monkeypatch, b"OK ADD 18446744073709551616\n")
    with pytest.raises(QueueError):
        client.add(Envelope(**{key: uuid4() for key in Envelope.model_fields}))


def test_socket_timeout_is_an_unknown_outcome(client, monkeypatch):
    sock = wire(monkeypatch)

    def timeout(_):
        raise TimeoutError()

    sock.recv = timeout
    with pytest.raises(QueueError):
        client.take()
