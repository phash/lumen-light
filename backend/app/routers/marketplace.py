"""Preset-Marketplace-Endpunkte (F1).

Sicherheitsmodell:
- Browsen (list + detail) ist OEFFENTLICH (kein current_user) — fuer SEO
  und damit Interessenten Presets ohne Account ansehen koennen. Die
  Responses enthalten keine user-spezifischen Felder.
- Report braucht einen authentifizierten User (current_user) und ist
  ratelimitiert.
- Auto-Hide bei report_count >= 3 setzt das Preset still auf status
  'hidden' und sperrt den Creator fuer weitere Veroeffentlichungen
  (users.publish_blocked_until, app/moderation.py) — Creator-Nachricht
  kommt erst mit SMTP (Backlog).
"""
import base64
import binascii
import logging
from datetime import datetime, timedelta, timezone
from uuid import UUID

from fastapi import APIRouter, Depends, HTTPException, Query, Request, Response, status
from slowapi.util import get_remote_address
from sqlalchemy import desc, func, select
from sqlalchemy.exc import IntegrityError
from sqlalchemy.ext.asyncio import AsyncSession

from app import downloads
from app.auth import current_user
from app.config import settings
from app.database import get_db
from app.moderation import REPORT_AUTOHIDE_THRESHOLD, block_publishing
from app.models import Preset, PresetPreview, PresetReport, User
from app.rate_limit import limiter
from app.schemas import (
    AuthorOut,
    MarketplaceDownloadOut,
    MarketplaceListOut,
    MarketplacePresetOut,
    PresetGenre,
    PresetReportIn,
)


logger = logging.getLogger(__name__)
router = APIRouter()

PAGE_LIMIT_DEFAULT = 24
PAGE_LIMIT_MAX = 60
# Deep-Pagination-Schutz: bei riesigem `cursor` wuerde Postgres linear
# scannen. Bei unrealistisch hohem Offset einfach 422.
MAX_CURSOR_OFFSET = 10_000


def _encode_cursor(offset: int) -> str:
    return base64.urlsafe_b64encode(str(offset).encode()).decode()


def _decode_cursor(cursor: str) -> int:
    try:
        offset = int(base64.urlsafe_b64decode(cursor).decode())
    except (binascii.Error, ValueError, UnicodeDecodeError):
        raise HTTPException(status_code=422, detail="Ungueltiger Cursor.")
    if offset < 0 or offset > MAX_CURSOR_OFFSET:
        raise HTTPException(status_code=422, detail="Cursor-Offset ausserhalb des erlaubten Bereichs.")
    return offset


def _escape_like(term: str) -> str:
    """LIKE-Wildcards im Suchbegriff escapen (ESCAPE '\\'), damit `%`/`_`
    woertlich gesucht werden (kein "alles matchen" per q=%)."""
    return term.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")


def _preview_url(preset_id: UUID, sha: bytes | None) -> str:
    version = sha.hex()[:16] if sha else "0" * 16
    return f"/api/v1/marketplace/presets/{preset_id}/preview.jpg?v={version}"


def _to_out(
    preset: Preset, handle: str | None, sha: bytes | None
) -> MarketplacePresetOut:
    return MarketplacePresetOut(
        id=preset.id,
        name=preset.name,
        genre=preset.genre,  # type: ignore[arg-type]
        description=preset.description,
        author=AuthorOut(display_name=handle or "Anonym"),
        published_at=preset.published_at,
        downloads=preset.download_count,
        schema_version=preset.schema_version,
        groups=list(preset.groups),
        preview_url=_preview_url(preset.id, sha),
    )


@router.get("/presets", response_model=MarketplaceListOut)
@limiter.limit("120/minute")
async def list_marketplace_presets(
    request: Request,
    genre: PresetGenre | None = Query(default=None),
    q: str | None = Query(default=None, max_length=80),
    sort: str = Query(default="new", pattern=r"^(new|popular)$"),
    cursor: str | None = Query(default=None),
    limit: int = Query(default=PAGE_LIMIT_DEFAULT, ge=1, le=PAGE_LIMIT_MAX),
    db: AsyncSession = Depends(get_db),
) -> MarketplaceListOut:
    offset = _decode_cursor(cursor) if cursor else 0
    stmt = (
        select(Preset, User.handle, PresetPreview.sha256)
        .join(User, User.id == Preset.user_id)
        .outerjoin(PresetPreview, PresetPreview.preset_id == Preset.id)
        .where(
            Preset.status == "public",
            # Presets gesperrter Accounts verschwinden aus dem Marketplace.
            User.is_disabled.is_(False),
        )
    )
    if genre is not None:
        stmt = stmt.where(Preset.genre == genre)
    if q:
        stmt = stmt.where(
            Preset.name.ilike(f"%{_escape_like(q)}%", escape="\\")
        )
    if sort == "popular":
        stmt = stmt.order_by(desc(Preset.download_count), desc(Preset.published_at), Preset.id)
    else:
        stmt = stmt.order_by(desc(Preset.published_at), Preset.id)
    stmt = stmt.offset(offset).limit(limit + 1)

    rows = (await db.execute(stmt)).all()
    has_more = len(rows) > limit
    rows = rows[:limit]
    return MarketplaceListOut(
        items=[_to_out(p, handle, sha) for p, handle, sha in rows],
        next_cursor=_encode_cursor(offset + limit) if has_more else None,
    )


async def _load_public_preset(
    db: AsyncSession, preset_id: UUID
) -> tuple[Preset, User]:
    row = (
        await db.execute(
            select(Preset, User)
            .join(User, User.id == Preset.user_id)
            .where(
                Preset.id == preset_id,
                Preset.status == "public",
                User.is_disabled.is_(False),
            )
        )
    ).first()
    if row is None:
        raise HTTPException(status_code=404, detail="Marketplace-Preset nicht gefunden.")
    return row[0], row[1]


async def _preview_sha(db: AsyncSession, preset_id: UUID) -> bytes | None:
    return (
        await db.execute(
            select(PresetPreview.sha256).where(PresetPreview.preset_id == preset_id)
        )
    ).scalar_one_or_none()


@router.get("/presets/{preset_id}", response_model=MarketplacePresetOut)
@limiter.limit("120/minute")
async def get_marketplace_preset(
    request: Request,
    preset_id: UUID,
    db: AsyncSession = Depends(get_db),
) -> MarketplacePresetOut:
    preset, creator = await _load_public_preset(db, preset_id)
    return _to_out(preset, creator.handle, await _preview_sha(db, preset.id))


# Limits gelten je IP ueber alle Presets (scope statt URL als Zaehler-Schluessel).
@router.get("/presets/{preset_id}/preview.jpg")
@limiter.shared_limit("300/minute", scope="mp-preview", key_func=get_remote_address)
async def get_marketplace_preview(
    request: Request,
    preset_id: UUID,
    db: AsyncSession = Depends(get_db),
) -> Response:
    row = (
        await db.execute(
            select(PresetPreview.jpeg, PresetPreview.sha256)
            .join(Preset, Preset.id == PresetPreview.preset_id)
            .join(User, User.id == Preset.user_id)
            .where(
                PresetPreview.preset_id == preset_id,
                Preset.status == "public",
                User.is_disabled.is_(False),
            )
        )
    ).first()
    if row is None:
        raise HTTPException(status_code=404, detail="Vorschau nicht gefunden.")
    jpeg, sha = row
    etag = f'"{bytes(sha).hex()}"'
    headers = {
        "Cache-Control": "public, max-age=31536000, immutable",
        "ETag": etag,
    }
    if request.headers.get("if-none-match") == etag:
        return Response(status_code=304, headers=headers)
    return Response(content=bytes(jpeg), media_type="image/jpeg", headers=headers)


@router.get("/presets/{preset_id}/download", response_model=MarketplaceDownloadOut)
@limiter.shared_limit("60/minute", scope="mp-download", key_func=get_remote_address)
async def download_marketplace_preset(
    request: Request,
    preset_id: UUID,
    db: AsyncSession = Depends(get_db),
) -> MarketplaceDownloadOut:
    preset, creator = await _load_public_preset(db, preset_id)
    ip = request.client.host if request.client else "unknown"
    await downloads.record(db, preset.id, ip, datetime.now(timezone.utc).date())
    await db.refresh(preset)
    out = _to_out(preset, creator.handle, await _preview_sha(db, preset.id))
    return MarketplaceDownloadOut(**out.model_dump(), body=preset.body)


@router.post(
    "/presets/{preset_id}/report",
    status_code=status.HTTP_204_NO_CONTENT,
)
@limiter.limit("5/hour")
async def report_marketplace_preset(
    request: Request,
    preset_id: UUID,
    payload: PresetReportIn,
    user: User = Depends(current_user),
    db: AsyncSession = Depends(get_db),
) -> None:
    preset, _ = await _load_public_preset(db, preset_id)
    # Eigene Presets melden ist sinnlos (und wuerde den eigenen Report-Count
    # aufblaehen) -> still ignorieren.
    if preset.user_id == user.id:
        return None
    # Mindest-Account-Alter: sonst verstecken drei frisch angelegte Wegwerf-
    # Accounts jedes beliebige Preset (Auto-Hide ab 3 Meldungen).
    min_age = timedelta(hours=settings.report_min_account_age_hours)
    if datetime.now(timezone.utc) - user.created_at < min_age:
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail=(
                "Dein Konto ist noch zu neu, um Presets zu melden — "
                "bitte versuche es später erneut."
            ),
        )
    report = PresetReport(
        preset_id=preset.id,
        reporter_user_id=user.id,
        reason=payload.reason,
    )
    db.add(report)
    try:
        await db.commit()
    except IntegrityError:
        await db.rollback()
        raise HTTPException(status_code=409, detail="Du hast dieses Preset bereits gemeldet.")

    # Auto-Hide-Trigger. Die Preset-Row sperren (FOR UPDATE), bevor wir den
    # denormalisierten report_count read-modify-write aktualisieren — sonst
    # ueberschreiben zwei parallele Reports verschiedener Reporter den Counter
    # mit einem veralteten Snapshot (Lost-Update), und die Auto-Hide-Schwelle
    # kann verpasst werden, obwohl genug echte Reports existieren.
    locked = (
        await db.execute(
            select(Preset).where(Preset.id == preset.id).with_for_update()
        )
    ).scalar_one()
    count = (
        await db.execute(
            select(func.count())
            .select_from(PresetReport)
            .where(PresetReport.preset_id == locked.id)
        )
    ).scalar_one()
    locked.report_count = int(count)
    if count >= REPORT_AUTOHIDE_THRESHOLD and locked.status == "public":
        locked.status = "hidden"
        # L3: Sperre am Creator, nicht am Preset.
        await block_publishing(db, locked.user_id)
        logger.warning(
            "preset %s auto-hidden after %d reports", locked.id, count
        )
    await db.commit()
