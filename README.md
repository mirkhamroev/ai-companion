# AI Conversational Companion

The Rust terminal client talks to FastAPI over HTTP. FastAPI saves messages in PostgreSQL and submits work over TCP to the Rust queue. The Python worker runs a LangGraph conversation workflow, calls Gemini and saves the reply before confirming the queue delivery.

## Local setup

Install Rust with support for edition 2024, Python 3.11 or newer, uv, and PostgreSQL or Docker Compose. Run these commands from the repository root.

```sh
cp -n .env.example .env
```

Set `POSTGRES_PASSWORD` and the matching password in `DATABASE_URL` in `.env`. URL-encode special characters in the URL password. Set `GEMINI_API_KEY` for the worker and select a `GEMINI_MODEL` available to your account. The API can register and authenticate users while Gemini and the queue are offline.

```sh
docker compose up -d --wait db
uv sync --directory application --locked
(cd application && uv run --locked alembic upgrade head)
```

If you already run PostgreSQL, point `DATABASE_URL` at an empty database you own and omit the Compose command. The Python services and Alembic read the root `.env`. Shell environment variables take precedence.

## Run

Open four terminals in the repository root.

| Terminal | Command |
| --- | --- |
| Queue | `sh scripts/run-queue.sh` |
| HTTP API | `uv run --directory application --locked uvicorn app.main:app --host 127.0.0.1 --port 8000` |
| AI worker | `uv run --directory application --locked python -m app.worker` |
| Terminal client | `cargo run --locked --manifest-path cli/Cargo.toml` |

The launcher builds a temporary copy of the existing queue and keeps its working data in `.runtime/queue/data/` across restarts. Its fixed port must be available. Start one worker for local development. The API and worker have separate entry points. Ctrl-C lets the worker finish its current bounded model call.

In the CLI, choose `register`, enter a username, a passphrase of at least eight characters, and a tone or personality preference. Create a conversation with `new`. Send a message and the terminal polls for its reply. Use `/status` to resume polling, `/retry` for an unavailable or stalled job, and `/back` to select another chat, log out, or exit. Sessions are held in memory. Log in again to reopen saved history.

FastAPI exposes interactive API docs at `http://127.0.0.1:8000/docs`. `/health` checks the HTTP process and `/ready` checks database access. The CLI defaults to loopback HTTP. Export `COMPANION_API_URL` in the CLI shell to select a different API origin. Use a TLS reverse proxy and an HTTPS origin for remote clients. The CLI reads `CLI_POLL_SECONDS` and `CLI_POLL_INTERVAL` from its environment. All timeout settings in `.env.example` are seconds except `SESSION_HOURS`.

## Queue contract

The existing binary binds to `127.0.0.1:7075`, handles connections serially, reads one UTF-8 line, writes one reply line and closes the socket. Open a fresh connection for each command and terminate each request with LF. The parser trims outer whitespace, splits at the first whitespace and matches command names case-insensitively.

| Request | Response, before the terminating LF |
| --- | --- |
| `ADD <payload>` | `OK ADD <id>` |
| `TAKE` | `OK TAKEN <id> <payload>` or `OK EMPTY` |
| `CONFIRM <id>` | `OK CONFIRMED : <id>, STATUS : true` or `NOT CONFIRMED : <id>, STATUS : false` |
| Invalid request | `ERR empty command`, `ERR unknown command: <command>` or `ERR confirm requires a numeric job ID` |

Queue IDs are unsigned 64-bit integers starting at 100 in fresh storage. The queue accepts an empty ADD and ignores extra TAKE arguments. Compact single-line JSON survives parsing and persistence, including spaces inside the payload. A literal line break ends the command. The adapter sends four UUIDs identifying the application job, user, conversation and originating message. Conversation contents, credentials and model prompts stay out of queue files.

Pending jobs are FIFO. TAKE starts a 10-second lease. The queue checks timeouts when opened and before processing valid commands. Attempts 1 through 3 can be requeued, and expiry of attempt 4 marks the queue job failed. The protocol exposes no attempt token, renewable lease, status lookup or failure notification.

## Recovery and consistency

- A submission transaction creates the user message and application job first. ADD runs after commit. HTTP 202 returns the application job ID. If connection fails before send, HTTP 503 returns the same ID with `unavailable`. Losing the reply returns `uncertain`. The client can poll that ID or reopen the conversation to find its active job.
- Each conversation supports one outstanding job. PostgreSQL row locking, a partial unique index and per-conversation message positions keep concurrent submissions ordered. A second message while one is outstanding returns HTTP 409. Users can continue in a different conversation.
- After `STALLED_SECONDS` without progress, the API reports `stalled`. This is an application inactivity policy. It also covers an API crash between database commit and ADD. The user can explicitly retry the same job with `POST /jobs/{id}/retry`. A duplicate queue entry is possible after an ambiguous ADD.
- The worker validates all four IDs before processing, holds a short database claim and releases database transactions during model and queue calls. It stores the assistant message, job result and updated summary in one commit. A unique reply-to constraint and claim checking protect against concurrent or repeated deliveries. Full history remains in PostgreSQL. The graph sends only bounded recent history, the previous summary, preferences and the current message.
- The default model call has a six-second deadline and one SDK attempt. The worker reserves time for confirmation and skips a late CONFIRM. An expired lease can still overlap another worker because CONFIRM identifies only a queue job. A crash before the database commit can repeat a Gemini call. A crash after commit reuses the saved reply.
- The existing queue rotates its log on record 26. When that event is CONFIRM, REQUEUE or FAILED, it can publish a snapshot before applying the transition. After a queue restart, SQL result deduplication handles a repeated delivery. A missing delivery may need a manual retry after the application reports it stalled.

## Tests

```sh
(cd application && uv run --locked pytest -q)
cargo test --locked --manifest-path cli/Cargo.toml
(cd application && uv run --locked alembic check)
```

The default Python suite runs the migration against isolated SQLite files and uses deterministic model and transport fixtures. For a PostgreSQL and terminal integration run, give a **dedicated test database** user permission to create schemas. Each test creates and removes its own schema. The queue integration builds a fresh copy with a test launcher that binds the real TCP server on a private port. The terminal test uses the system `expect` executable and a pseudo-terminal.

```sh
cargo build --locked --manifest-path cli/Cargo.toml
export TEST_POSTGRES_URL='postgresql+psycopg://companion:your_test_password@127.0.0.1:5432/companion_test'
export TEST_RUST_QUEUE=1
export TEST_CLI_BINARY="$PWD/cli/target/debug/cli"
(cd application && uv run --locked pytest -q)
```

These integration tests drive the real CLI, API, PostgreSQL, TCP queue and LangGraph worker with a deterministic model reply. The Gemini SDK request and response format has its own transport test. To exercise your live model, set the key and model in `.env`, start the four processes and send a message through the terminal.
