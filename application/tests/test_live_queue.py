import os
import selectors
import shutil
import socket
import subprocess
from pathlib import Path

import pytest
from app.main import create_app
from app.queue_client import QueueClient
from app.worker import Worker
from fastapi.testclient import TestClient


@pytest.fixture
def live_queue(system, tmp_path):
    if os.getenv("TEST_RUST_QUEUE") != "1":
        pytest.skip("opt in to compiling an isolated Rust queue")
    # Build only in a fresh copy. A harness signals *after* bind, so we can never talk to
    # a pre-existing server. It runs the same TcpServer as main, with a private data/ cwd.
    root = Path(__file__).resolve().parents[2] / "job-queue"
    copy = tmp_path / "crate"
    shutil.copytree(root / "src", copy / "src")
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy2(root / name, copy / name)
    (copy / "examples").mkdir()
    (copy / "examples" / "isolated.rs").write_text("""
fn main() {
    let mut server = job_queue::server::TcpServer::bind(&std::env::args().nth(1).unwrap()).unwrap();
    println!("ready");
    server.start();
}
""")
    subprocess.run(
        [
            "cargo",
            "build",
            "--offline",
            "--locked",
            "--example",
            "isolated",
            "--target-dir",
            str(copy / "target"),
        ],
        cwd=copy,
        check=True,
        timeout=90,
    )
    with socket.socket() as port:
        port.bind(("127.0.0.1", 0))
        addr = port.getsockname()
    proc = subprocess.Popen(
        [copy / "target/debug/examples/isolated", f"{addr[0]}:{addr[1]}"],
        cwd=tmp_path,
        stdout=subprocess.PIPE,
    )
    try:
        with selectors.DefaultSelector() as selector:
            selector.register(proc.stdout, selectors.EVENT_READ)
            assert selector.select(10) and proc.stdout.readline() == b"ready\n"
        yield QueueClient(
            system.settings.model_copy(
                update={"queue_host": addr[0], "queue_port": addr[1]}
            )
        )
    finally:
        proc.terminate()
        proc.wait(timeout=5)


def test_real_queue_round_trip(system, live_queue, tmp_path):
    s = system
    worker = Worker(s.db, live_queue, s.graph, s.settings)
    with TestClient(create_app(s.settings, s.db, live_queue)) as client:
        path = f"/conversations/{s.cid}/messages"
        sent = client.post(path, headers=s.owner, json={"content": "Hello from TCP"})
        assert sent.status_code == 202
        assert worker.once() == "processed" and worker.once() == "empty"
        assert (
            client.get("/jobs/" + sent.json()["id"], headers=s.owner).json()["status"]
            == "completed"
        )
    assert "3|CONFIRM|100" in (tmp_path / "data/queue.log").read_text()


@pytest.mark.skipif(
    not os.getenv("TEST_CLI_BINARY"), reason="opt in with a built CLI and expect"
)
def test_terminal_round_trip(system, live_queue):
    from threading import Event, Thread

    import uvicorn

    s = system
    stop = Event()
    worker = Worker(s.db, live_queue, s.graph, s.settings)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        port = listener.getsockname()[1]
        server = uvicorn.Server(
            uvicorn.Config(create_app(s.settings, s.db, live_queue), log_level="error")
        )
        api_thread = Thread(target=server.run, kwargs={"sockets": [listener]})
        consumer = Thread(target=worker.run, args=(stop,))
        api_thread.start()
        consumer.start()
        try:
            subprocess.run(
                ["expect", Path(__file__).with_name("chat.exp")],
                check=True,
                timeout=45,
                env={**os.environ, "COMPANION_API_URL": f"http://127.0.0.1:{port}"},
            )
        finally:
            stop.set()
            server.should_exit = True
            consumer.join(10)
            api_thread.join(10)
