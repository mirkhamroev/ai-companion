from pathlib import Path

from pydantic import Field, SecretStr
from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    model_config = SettingsConfigDict(
        env_file=Path(__file__).resolve().parents[2] / ".env", extra="ignore"
    )
    database_url: str = "postgresql+psycopg://localhost/companion"
    queue_host: str = "127.0.0.1"
    queue_port: int = Field(7075, ge=1, le=65535)
    queue_timeout: float = Field(1.0, gt=0, le=3)
    gemini_api_key: SecretStr | None = None
    gemini_model: str = "gemini-3.5-flash"
    gemini_timeout: float = Field(6, gt=0, le=7)
    session_hours: int = Field(24, gt=0)
    poll_interval: float = Field(0.75, ge=0.05, le=10)
    stalled_seconds: int = Field(120, ge=45)
    history_limit: int = Field(12, ge=1, le=100)
    summary_chars: int = Field(1500, ge=100, le=8000)
