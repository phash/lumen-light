"""Migration 017_desktop_split (N9): Server schrumpft auf Marketplace + Download.

Laeuft je Test in einer frischen Datenbank im selben Postgres-Container
(nicht in der Session-DB, die schon auf head steht). Alembic-env nutzt
asyncio.run -> die Tests sind synchron und fahren ihre DB-Zugriffe selbst
per asyncio.run.
"""
from __future__ import annotations

import asyncio
import secrets
from datetime import datetime, timedelta, timezone
from uuid import uuid4

import pytest
from alembic import command
from alembic.config import Config
from sqlalchemy import text
from sqlalchemy.ext.asyncio import create_async_engine

REV_016 = "016_review_2026_11_r3"
REV_017 = "017_desktop_split"


def _cfg() -> Config:
    return Config("alembic.ini")


async def _exec(url: str, sql: str, params: dict | None = None, *, autocommit: bool = False):
    eng = create_async_engine(
        url, isolation_level="AUTOCOMMIT" if autocommit else "READ COMMITTED"
    )
    try:
        async with eng.begin() as conn:
            res = await conn.execute(text(sql), params or {})
            try:
                return res.fetchall()
            except Exception:  # noqa: BLE001 — Statement ohne Ergebnis
                return None
    finally:
        await eng.dispose()


@pytest.fixture
def fresh_db(database_url: str, _migrated_db: None, monkeypatch: pytest.MonkeyPatch) -> str:
    """Leere Datenbank; Alembic zeigt per MIGRATION_DATABASE_URL darauf."""
    name = f"mig017_{secrets.token_hex(4)}"
    asyncio.run(_exec(database_url, f'CREATE DATABASE "{name}"', autocommit=True))
    base, _, _ = database_url.rpartition("/")
    url = f"{base}/{name}"
    monkeypatch.setenv("MIGRATION_DATABASE_URL", url)
    yield url
    monkeypatch.delenv("MIGRATION_DATABASE_URL", raising=False)
    asyncio.run(
        _exec(database_url, f'DROP DATABASE IF EXISTS "{name}" WITH (FORCE)', autocommit=True)
    )


async def _seed_016(url: str) -> tuple[str, datetime]:
    user_id = str(uuid4())
    blocked = datetime.now(timezone.utc).replace(microsecond=0) + timedelta(days=7)
    private_id, public_id, image_id = str(uuid4()), str(uuid4()), str(uuid4())
    eng = create_async_engine(url)
    try:
        async with eng.begin() as conn:
            await conn.execute(
                text(
                    "INSERT INTO users (id, keycloak_sub, email, publish_blocked_until) "
                    "VALUES (:id, :sub, 'mig@example.com', :blocked)"
                ),
                {"id": user_id, "sub": f"sub-{user_id}", "blocked": blocked},
            )
            await conn.execute(
                text(
                    "INSERT INTO images (id, user_id, bucket_key, original_filename, "
                    "content_type, upload_state) VALUES (:id, :uid, :key, 'a.jpg', "
                    "'image/jpeg', 'ready')"
                ),
                {"id": image_id, "uid": user_id, "key": f"{user_id}/originals/{image_id}"},
            )
            await conn.execute(
                text(
                    "INSERT INTO image_edits (image_id, state) "
                    "VALUES (:id, '{\"adjustments\": {}}'::jsonb)"
                ),
                {"id": image_id},
            )
            await conn.execute(
                text(
                    "INSERT INTO presets (id, user_id, name, adjustments) "
                    "VALUES (:id, :uid, 'Privat', '{}'::jsonb)"
                ),
                {"id": private_id, "uid": user_id},
            )
            await conn.execute(
                text(
                    "INSERT INTO presets (id, user_id, name, adjustments, visibility, "
                    "genre, description, preview_image_id, preview_key, published_at) "
                    "VALUES (:id, :uid, 'Oeffentlich', '{}'::jsonb, 'public', 'other', "
                    "'Eine Beschreibung', :img, 'k.jpg', now())"
                ),
                {"id": public_id, "uid": user_id, "img": image_id},
            )
            await conn.execute(
                text(
                    "INSERT INTO feedbacks (id, user_id, kind, message) "
                    "VALUES (:id, :uid, 'idea', 'Mehr Presets bitte')"
                ),
                {"id": str(uuid4()), "uid": user_id},
            )
            await conn.execute(
                text(
                    "INSERT INTO preset_reports (id, preset_id, reporter_user_id, reason) "
                    "VALUES (:id, :pid, :uid, 'Spam')"
                ),
                {"id": str(uuid4()), "pid": public_id, "uid": user_id},
            )
    finally:
        await eng.dispose()
    return user_id, blocked


async def _tables(url: str) -> set[str]:
    rows = await _exec(
        url, "SELECT table_name FROM information_schema.tables WHERE table_schema='public'"
    )
    return {r[0] for r in rows or []}


async def _columns(url: str, table: str) -> set[str]:
    rows = await _exec(
        url,
        "SELECT column_name FROM information_schema.columns "
        "WHERE table_schema='public' AND table_name=:t",
        {"t": table},
    )
    return {r[0] for r in rows or []}


def test_migration_017_loescht_alles_ausser_nutzern(fresh_db: str) -> None:
    command.upgrade(_cfg(), REV_016)
    user_id, blocked = asyncio.run(_seed_016(fresh_db))

    command.upgrade(_cfg(), REV_017)

    tables = asyncio.run(_tables(fresh_db))
    for gone in ("images", "image_edits", "storage_purges", "preset_applies", "feedbacks"):
        assert gone not in tables, gone
    for kept in (
        "users",
        "presets",
        "preset_reports",
        "keycloak_deletions",
        "account_tombstones",
        "preset_previews",
        "preset_downloads",
    ):
        assert kept in tables, kept

    count = asyncio.run(_exec(fresh_db, "SELECT count(*) FROM presets"))
    assert count is not None and count[0][0] == 0

    users = asyncio.run(
        _exec(fresh_db, "SELECT id::text, publish_blocked_until FROM users")
    )
    assert users is not None and len(users) == 1
    assert users[0][0] == user_id
    assert users[0][1] == blocked

    cols = asyncio.run(_columns(fresh_db, "presets"))
    for col in ("status", "body", "schema_version", "groups", "download_count"):
        assert col in cols, col
    for col in (
        "visibility",
        "preview_image_id",
        "preview_key",
        "apply_count",
        "adjustments",
        "masks",
        "geometry",
    ):
        assert col not in cols, col

    reports = asyncio.run(_exec(fresh_db, "SELECT count(*) FROM preset_reports"))
    assert reports is not None and reports[0][0] == 0

    idx = asyncio.run(
        _exec(
            fresh_db,
            "SELECT indexdef FROM pg_indexes "
            "WHERE tablename='presets' AND indexname='uq_presets_user_name_active'",
        )
    )
    assert idx is not None and len(idx) == 1
    indexdef = idx[0][0]
    assert "UNIQUE" in indexdef
    assert "WHERE" in indexdef and "withdrawn" in indexdef


def test_migration_017_downgrade_wirft(fresh_db: str) -> None:
    command.upgrade(_cfg(), REV_017)
    with pytest.raises(NotImplementedError):
        command.downgrade(_cfg(), REV_016)
