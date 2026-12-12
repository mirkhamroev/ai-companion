from datetime import timedelta
from hashlib import sha256
from secrets import token_urlsafe

from argon2 import PasswordHasher
from argon2.exceptions import VerifyMismatchError
from fastapi import HTTPException
from sqlalchemy import select
from sqlalchemy.exc import IntegrityError

from .database import LoginSession, User, now
from .schemas import SessionToken

passwords = PasswordHasher()
dummy_hash = passwords.hash(token_urlsafe(32))


def register(db, form):
    user = User(
        username=form.username,
        personality=form.personality,
        password_hash=passwords.hash(form.passphrase.get_secret_value()),
    )
    try:
        with db.begin() as session:
            session.add(user)
    except IntegrityError:
        raise HTTPException(409, "Username already registered") from None
    return user


def digest(token):
    return sha256(token.encode()).hexdigest()


def revoke(db, session_id):
    with db.begin() as session:
        session.get(LoginSession, session_id).revoked_at = now()


def profile(db, user_id):
    with db() as session:
        return session.get(User, user_id)


def login(db, form, hours):
    with db() as session:
        user = session.scalar(select(User).where(User.username == form.username))
    try:
        passwords.verify(
            user.password_hash if user else dummy_hash,
            form.passphrase.get_secret_value(),
        )
    except VerifyMismatchError:
        raise HTTPException(401, "Invalid credentials") from None
    if user is None:
        raise HTTPException(401, "Invalid credentials")
    token = token_urlsafe(32)
    expires = now() + timedelta(hours=hours)
    with db.begin() as session:
        session.add(
            LoginSession(user_id=user.id, token_hash=digest(token), expires_at=expires)
        )
    return SessionToken(token=token, expires_at=expires)


def authenticate(db, credentials):
    if credentials:
        with db() as session:
            identity = session.scalar(
                select(LoginSession).where(
                    LoginSession.token_hash == digest(credentials.credentials),
                    LoginSession.expires_at > now(),
                    LoginSession.revoked_at.is_(None),
                )
            )
            if identity:
                return identity
    raise HTTPException(
        401, "Session missing or expired", headers={"WWW-Authenticate": "Bearer"}
    )
