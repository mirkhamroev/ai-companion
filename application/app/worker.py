import logging
import signal
from threading import Event
from time import monotonic

from . import repository as repo
from .ai import Gemini, build_graph
from .config import Settings
from .database import connect
from .queue_client import QueueClient

log = logging.getLogger(__name__)


class Worker:
    def __init__(self, db, queue, graph, settings):
        self.db, self.queue, self.graph, self.settings = db, queue, graph, settings

    def once(self):
        # Start before TAKE so network latency counts against the queue's ten seconds.
        deadline = monotonic() + 10 - self.settings.queue_timeout
        delivery = self.queue.take()
        if delivery is None:
            return "empty"
        queue_id, payload = delivery
        state, token = repo.claim(self.db, payload, queue_id)
        if state == "busy":
            return "busy"
        if state == "claimed":
            try:
                output = self.graph.invoke({"delivery": payload})
                if not repo.complete(
                    self.db, payload, token, output["answer"], output["updated_summary"]
                ):
                    return "busy"
            except Exception:
                # A failed transaction cannot acknowledge a job. The Rust queue owns redelivery.
                repo.release(self.db, payload.application_job_id, token)
                raise
        if monotonic() < deadline:
            self.queue.confirm(queue_id)
        return "processed"

    def run(self, stop):
        backoff = self.settings.poll_interval
        while not stop.is_set():
            try:
                outcome = self.once()
            except Exception as exc:  # noqa: BLE001 - isolate each delivery at the worker boundary
                # Exceptions from SDKs can contain request data. Log only their type.
                log.warning("Delivery interrupted (%s)", type(exc).__name__)
                stop.wait(backoff)
                backoff = min(8.0, 2 * backoff)
                continue
            backoff = self.settings.poll_interval
            if outcome != "processed":
                stop.wait(backoff)


def main():
    settings = Settings()
    db = connect(settings.database_url)
    try:
        model = Gemini(settings)
    except ValueError as exc:
        raise SystemExit(str(exc)) from None
    stop = Event()
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, lambda *_: stop.set())
    Worker(db, QueueClient(settings), build_graph(db, settings, model), settings).run(
        stop
    )


if __name__ == "__main__":
    main()
