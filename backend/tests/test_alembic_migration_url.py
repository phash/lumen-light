"""Alembic nutzt MIGRATION_DATABASE_URL (Rolle lumen_migrator), wenn gesetzt.

In Prod hat die Laufzeit-Rolle lumen_app nur DML-Rechte; Migrationen laufen
per deploy.sh als lumen_migrator. Ohne die Variable bleibt alles wie bisher
(settings.database_url, Dev + Tests).
"""
from __future__ import annotations

import pytest
from alembic import command
from alembic.config import Config
from sqlalchemy.exc import DBAPIError

_UNREACHABLE = "postgresql+asyncpg://nobody:nopw@127.0.0.1:1/nodb"


def _cfg() -> Config:
    return Config("alembic.ini")


def test_migration_url_hat_vorrang_vor_database_url(
    database_url: str, _migrated_db: None, monkeypatch: pytest.MonkeyPatch
) -> None:
    from app import config

    # Laufzeit-URL zeigt ins Leere: gelingt der Lauf, kam die Migrations-URL zum Zug.
    monkeypatch.setattr(config.settings, "database_url", _UNREACHABLE)
    monkeypatch.setenv("MIGRATION_DATABASE_URL", database_url)
    command.upgrade(_cfg(), "head")


def test_ohne_migration_url_gilt_database_url(
    database_url: str, _migrated_db: None, monkeypatch: pytest.MonkeyPatch
) -> None:
    from app import config

    monkeypatch.delenv("MIGRATION_DATABASE_URL", raising=False)
    monkeypatch.setattr(config.settings, "database_url", _UNREACHABLE)
    with pytest.raises((OSError, DBAPIError)):
        command.upgrade(_cfg(), "head")


def test_leere_migration_url_wird_ignoriert(
    database_url: str, _migrated_db: None, monkeypatch: pytest.MonkeyPatch
) -> None:
    from app import config

    monkeypatch.setenv("MIGRATION_DATABASE_URL", "")
    monkeypatch.setattr(config.settings, "database_url", database_url)
    command.upgrade(_cfg(), "head")
