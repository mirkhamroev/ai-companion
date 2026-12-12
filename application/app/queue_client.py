import re
import socket
from time import monotonic

from pydantic import ValidationError

from .schemas import Envelope


class QueueError(Exception):
    """A command may have reached the queue."""


class QueueUnavailable(QueueError):
    """Connection failed before any command bytes were sent."""


def number(value):
    if not re.fullmatch(r"[0-9]{1,20}", value) or int(value) >= 2**64:
        raise QueueError("Invalid queue ID")
    return int(value)


class QueueClient:
    def __init__(self, settings):
        self.address = (settings.queue_host, settings.queue_port)
        self.timeout = settings.queue_timeout

    def request(self, command):
        deadline = monotonic() + self.timeout
        try:
            sock = socket.create_connection(self.address, self.timeout)
        except OSError as exc:
            raise QueueUnavailable("Queue connection unavailable") from exc
        with sock:
            try:
                sock.sendall((command + "\n").encode())
                frame = bytearray()
                while len(frame) < 4096:
                    remaining = deadline - monotonic()
                    if remaining <= 0:
                        break
                    sock.settimeout(remaining)
                    chunk = sock.recv(4096 - len(frame))
                    if not chunk:
                        break
                    frame.extend(chunk)
                    if b"\n" in frame:
                        line, tail = frame.split(b"\n", 1)
                        if tail or line.startswith(b"ERR "):
                            raise QueueError(
                                "Queue rejected command or sent an invalid frame"
                            )
                        return line.decode("utf-8")
            except (OSError, UnicodeError) as exc:
                raise QueueError("Queue reply unavailable") from exc
        raise QueueError("Incomplete queue reply")

    def add(self, payload: Envelope):
        reply = self.request("ADD " + payload.model_dump_json())
        if not reply.startswith("OK ADD "):
            raise QueueError("Invalid ADD reply")
        return number(reply[7:])

    def take(self):
        reply = self.request("TAKE")
        if reply == "OK EMPTY":
            return None
        fields = reply.split(" ", 3)
        if len(fields) != 4 or fields[:2] != ["OK", "TAKEN"]:
            raise QueueError("Invalid TAKE reply")
        try:
            return number(fields[2]), Envelope.model_validate_json(fields[3])
        except ValidationError as exc:
            raise QueueError("Invalid queue payload") from exc

    def confirm(self, queue_id):
        reply = self.request(f"CONFIRM {queue_id}")
        if reply != f"OK CONFIRMED : {queue_id}, STATUS : true":
            raise QueueError("Queue did not confirm delivery")
