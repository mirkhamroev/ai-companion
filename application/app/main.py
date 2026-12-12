from typing import Annotated
from uuid import UUID

from fastapi import Depends, FastAPI, Request, Response
from fastapi.exceptions import RequestValidationError
from fastapi.responses import JSONResponse
from fastapi.security import HTTPAuthorizationCredentials, HTTPBearer
from sqlalchemy import text
from sqlalchemy.exc import SQLAlchemyError

from . import auth
from . import repository as repo
from .config import Settings
from .database import LoginSession, connect
from .queue_client import QueueClient
from .schemas import (
    ConversationView,
    JobView,
    Login,
    MessageView,
    NewConversation,
    NewMessage,
    Profile,
    Registration,
    SessionToken,
)


def create_app(settings=None, db=None, queue=None):
    settings = settings or Settings()
    db = db or connect(settings.database_url)
    queue = queue or QueueClient(settings)
    api = FastAPI(title="AI Companion")

    def identity(
        credentials: Annotated[
            HTTPAuthorizationCredentials | None, Depends(HTTPBearer(auto_error=False))
        ],
    ):
        return auth.authenticate(db, credentials)

    CurrentSession = Annotated[LoginSession, Depends(identity)]

    @api.exception_handler(RequestValidationError)
    async def invalid_request(request: Request, exc: RequestValidationError):
        # FastAPI's default validation body echoes invalid inputs, including passphrases.
        return JSONResponse({"detail": "Invalid request fields"}, status_code=422)

    @api.exception_handler(SQLAlchemyError)
    async def database_error(request: Request, exc: SQLAlchemyError):
        return JSONResponse({"detail": "Database unavailable"}, status_code=503)

    @api.get("/health")
    def health():
        return {"status": "ok"}

    @api.get("/ready")
    def ready():
        with db() as session:
            session.execute(text("SELECT id FROM users LIMIT 1"))
        return {"status": "ready"}

    @api.post("/auth/register", response_model=Profile, status_code=201)
    def register(form: Registration):
        return auth.register(db, form)

    @api.post("/auth/login", response_model=SessionToken)
    def login(form: Login):
        return auth.login(db, form, settings.session_hours)

    @api.post("/auth/logout", status_code=204)
    def logout(who: CurrentSession):
        auth.revoke(db, who.id)
        return Response(status_code=204)

    @api.get("/users/me", response_model=Profile)
    def me(who: CurrentSession):
        return auth.profile(db, who.user_id)

    @api.post("/conversations", response_model=ConversationView, status_code=201)
    def new_chat(form: NewConversation, who: CurrentSession):
        return repo.create_conversation(db, who.user_id, form.title)

    @api.get("/conversations", response_model=list[ConversationView])
    def chats(who: CurrentSession):
        return repo.list_conversations(db, who.user_id)

    @api.get("/conversations/{cid}/messages", response_model=list[MessageView])
    def history(cid: UUID, who: CurrentSession):
        return repo.history(db, who.user_id, cid)

    @api.get("/conversations/{cid}/active-job", response_model=JobView | None)
    def active_job(cid: UUID, who: CurrentSession):
        with db() as session:
            repo.conversation(session, who.user_id, cid)
            job = repo.open_job(session, cid)
            return repo.view(job, settings) if job else None

    def submit(payload, response):
        job = repo.dispatch(db, queue, payload, settings)
        if job.status in ("unavailable", "uncertain"):
            response.status_code = 503
        return job

    @api.post(
        "/conversations/{cid}/messages",
        response_model=JobView,
        status_code=202,
        responses={503: {"model": JobView}},
    )
    def send(cid: UUID, form: NewMessage, response: Response, who: CurrentSession):
        return submit(
            repo.prepare_message(db, who.user_id, cid, form.content), response
        )

    @api.get("/jobs/{jid}", response_model=JobView)
    def status(jid: UUID, who: CurrentSession):
        with db() as session:
            return repo.view(repo.owned_job(session, who.user_id, jid), settings)

    @api.post(
        "/jobs/{jid}/retry",
        response_model=JobView,
        status_code=202,
        responses={503: {"model": JobView}},
    )
    def retry(jid: UUID, response: Response, who: CurrentSession):
        return submit(repo.prepare_retry(db, who.user_id, jid, settings), response)

    return api


app = create_app()
