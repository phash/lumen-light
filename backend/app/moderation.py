"""Marketplace-Moderation: Auto-Hide-Schwelle und Publish-Sperre.

Eigenes Modul (statt in routers/marketplace.py), damit Janitor, Admin- und
Preset-Router die Konstanten/Helfer ohne Router-Zirkularimporte nutzen.
"""
from __future__ import annotations

from datetime import datetime, timedelta, timezone
from uuid import UUID

from sqlalchemy import and_, case, func, select, update
from sqlalchemy.ext.asyncio import AsyncSession

from app.config import settings
from app.models import Preset, User


REPORT_AUTOHIDE_THRESHOLD = 3


def is_publish_blocked(user: User, *, now: datetime | None = None) -> bool:
    """True, solange users.publish_blocked_until in der Zukunft liegt."""
    until = user.publish_blocked_until
    return until is not None and until > (now or datetime.now(timezone.utc))


async def block_publishing(
    db: AsyncSession, user_id: UUID, *, now: datetime | None = None
) -> None:
    """Publish-Sperre nach Auto-Hide setzen (L3). Haengt am User, nicht am
    Preset: Loeschen/Umbenennen des versteckten Presets hebt sie nicht auf.
    Eine laengere bestehende Sperre wird nicht verkuerzt."""
    until = (now or datetime.now(timezone.utc)) + timedelta(
        days=settings.publish_block_days
    )
    await db.execute(
        update(User)
        .where(User.id == user_id)
        .values(
            publish_blocked_until=func.greatest(
                func.coalesce(User.publish_blocked_until, until), until
            )
        )
        .execution_options(synchronize_session=False)
    )


async def has_auto_hidden_preset(db: AsyncSession, user_id: UUID) -> bool:
    """True, solange ein eigenes Preset wegen Meldungen versteckt ist und
    die Moderation (clear-reports) noch aussteht."""
    hit = (
        await db.execute(
            select(Preset.id)
            .where(
                Preset.user_id == user_id,
                Preset.visibility != "public",
                Preset.report_count >= REPORT_AUTOHIDE_THRESHOLD,
            )
            .limit(1)
        )
    ).scalar_one_or_none()
    return hit is not None


async def may_publish(db: AsyncSession, user: User) -> bool:
    """Gesperrt, solange der Timer laeuft ODER ein eigenes Preset noch
    auto-versteckt ist — der Timer allein darf eine offene Moderation
    nicht aufheben."""
    if is_publish_blocked(user):
        return False
    return not await has_auto_hidden_preset(db, user.id)


def is_auto_hidden(preset: Preset) -> bool:
    """Preset ist wegen Meldungen versteckt (Moderation steht aus)."""
    return (
        preset.visibility != "public"
        and preset.report_count >= REPORT_AUTOHIDE_THRESHOLD
    )


async def pin_publish_block(db: AsyncSession, user_id: UUID) -> None:
    """Vor dem Loeschen eines auto-versteckten Presets: dessen Meldungen
    kann kein Admin mehr verwerfen, also wird die laufende Sperre zur
    Untergrenze (publish_block_floor), die clear-reports anderer Presets
    nicht unterschreitet."""
    await db.execute(
        update(User)
        .where(User.id == user_id, User.publish_blocked_until.is_not(None))
        .values(
            publish_block_floor=func.greatest(
                func.coalesce(User.publish_block_floor, User.publish_blocked_until),
                User.publish_blocked_until,
            )
        )
        .execution_options(synchronize_session=False)
    )


async def release_publish_block(db: AsyncSession, user_id: UUID) -> None:
    """Sperre aufheben (Admin hat Meldungen verworfen) — aber nur, wenn
    kein weiteres eigenes Preset mehr auto-versteckt ist, und nie unter die
    Untergrenze aus geloeschten auto-versteckten Presets (noch in der
    Zukunft -> Sperre laeuft bis dahin weiter)."""
    if await has_auto_hidden_preset(db, user_id):
        return
    now = datetime.now(timezone.utc)
    floor_active = and_(
        User.publish_block_floor.is_not(None), User.publish_block_floor > now
    )
    await db.execute(
        update(User)
        .where(User.id == user_id)
        .values(
            publish_blocked_until=case(
                (floor_active, User.publish_block_floor), else_=None
            ),
            publish_block_floor=case(
                (floor_active, User.publish_block_floor), else_=None
            ),
        )
        .execution_options(synchronize_session=False)
    )
