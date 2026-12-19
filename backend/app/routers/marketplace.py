"""Preset-Marketplace-Endpunkte (F1, N9).

Sicherheitsmodell:
- Browsen (list + detail + Vorschau + Download) ist OEFFENTLICH (kein
  current_user) — fuer SEO und damit Interessenten Presets ohne Account
  ansehen koennen. Die Responses enthalten keine user-spezifischen Felder.
- Veroeffentlichen (Multipart aus der App), Zurueckziehen und Melden
  brauchen einen authentifizierten User (current_user) und sind
  ratelimitiert (je Konto ueber alle Presets, Ruling R3).
- Fehler der Schreib-Endpunkte: {"detail": {"code", "message"}}.
- Auto-Hide bei report_count >= 3 setzt das Preset still auf status
  'hidden' und sperrt den Creator fuer weitere Veroeffentlichungen
  (users.publish_blocked_until, app/moderation.py) — Creator-Nachricht
  kommt erst mit SMTP (Backlog).
"""
import base64
import binascii
import hashlib
import json
import logging
from datetime import datetime, timedelta, timezone
from uuid import UUID

from fastapi import APIRouter, Depends, HTTPException, Query, Request, Response, status
from fastapi.concurrency import run_in_threadpool
from pydantic import ValidationError
from sqlalchemy import delete, desc, func, select
from sqlalchemy.exc import IntegrityError
from sqlalchemy.ext.asyncio import AsyncSession
from starlette.datastructures import UploadFile
from starlette.exceptions import HTTPException as StarletteHTTPException

from app import downloads, previews
from app.auth import current_user
from app.config import settings
from app.database import get_db
from app.moderation import (
    REPORT_AUTOHIDE_THRESHOLD,
    block_publishing,
    is_auto_hidden,
    may_publish,
    pin_publish_block,
)
from app.models import Preset, PresetPreview, PresetReport, User
from app.rate_limit import limiter
from app.schemas import (
    KNOWN_GROUP_KEYS,
    AuthorOut,
    MarketplaceDownloadOut,
    MarketplaceListOut,
    MarketplacePresetOut,
    PresetGenre,
    PresetReportIn,
    PublishIn,
)
from app.wire import PRESET_SCHEMA_VERSION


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
@limiter.shared_limit("300/minute", scope="mp-preview", key_func=downloads.request_client_key)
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
@limiter.shared_limit("60/minute", scope="mp-download", key_func=downloads.request_client_key)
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
# Je Konto ueber alle Presets (scope statt URL, Ruling R3).
@limiter.shared_limit("5/hour", scope="mp-report")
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


# ----- Veroeffentlichen und Zurueckziehen (N9) -----

JPEG_MAGIC = b"\xff\xd8\xff"
# Name eindeutig je Konto unter public + hidden (Index
# uq_presets_user_name_active). Texte = schemas/fixtures/marketplace.
NAME_TAKEN = ("name_taken", "Du hast schon ein Preset mit diesem Namen.")
SCHEMA_TOO_NEW = ("schema_too_new", "Der Server kennt dieses Preset-Format noch nicht.")
HANDLE_REQUIRED = ("handle_required", "Lege zuerst einen Namen für den Marketplace fest.")
PUBLISH_BLOCKED = (
    "publish_blocked",
    "Eines deiner Presets wurde wegen Meldungen ausgeblendet — "
    "bis zur Klärung kannst du keine Presets veröffentlichen.",
)


def _error(status_code: int, code: str, message: str) -> HTTPException:
    return HTTPException(status_code=status_code, detail={"code": code, "message": message})


async def _part_bytes(value: object) -> bytes | None:
    if isinstance(value, UploadFile):
        return await value.read()
    if isinstance(value, str):
        return value.encode("utf-8")
    return None


def _parse_publish(raw: bytes) -> PublishIn:
    """Teil `preset` pruefen: erst die Schema-Version (ein neueres Format darf
    unbekannte Felder tragen), dann Version 1 ueber die Pydantic-Modelle."""
    invalid = (422, "invalid_preset", "Preset ungültig.")
    try:
        data = json.loads(raw)
    except (ValueError, UnicodeDecodeError):
        raise _error(*invalid)
    if not isinstance(data, dict):
        raise _error(*invalid)
    version = data.get("schemaVersion", data.get("schema_version"))
    # Streng ganzzahlig: "2" oder 2.0 duerfen weder die Vorpruefung umgehen
    # noch von Pydantic still umgewandelt werden.
    if not isinstance(version, int) or isinstance(version, bool):
        raise _error(422, "invalid_preset", "Preset ungültig: schemaVersion.")
    if version > PRESET_SCHEMA_VERSION:
        raise _error(422, *SCHEMA_TOO_NEW)
    try:
        payload = PublishIn.model_validate(data)
    except ValidationError as exc:
        first = exc.errors()[0]
        where = ".".join(str(x) for x in first.get("loc", ()))
        raise _error(422, "invalid_preset", f"Preset ungültig: {where}.")
    unknown = [g for g in payload.groups if g not in KNOWN_GROUP_KEYS]
    if unknown:
        raise _error(422, "unknown_group", f"Unbekannte Gruppe: {unknown[0]}.")
    return payload


async def _lock_user(db: AsyncSession, user: User) -> None:
    """User-Zeile sperren: Kontingent- und Namenspruefung race-frei."""
    await db.execute(select(User.id).where(User.id == user.id).with_for_update())


async def _check_quota_and_name(db: AsyncSession, user: User, name: str) -> None:
    active = (Preset.user_id == user.id, Preset.status.in_(("public", "hidden")))
    count = (
        await db.execute(select(func.count()).select_from(Preset).where(*active))
    ).scalar_one()
    if count >= settings.max_user_presets:
        raise _error(
            409,
            "quota_exceeded",
            f"Maximale Anzahl veröffentlichter Presets ({settings.max_user_presets}) "
            "erreicht — ziehe nicht mehr benötigte Presets zurück.",
        )
    taken = (
        await db.execute(select(Preset.id).where(*active, Preset.name == name).limit(1))
    ).scalar_one_or_none()
    if taken is not None:
        raise _error(409, *NAME_TAKEN)


@router.post(
    "/presets",
    response_model=MarketplacePresetOut,
    status_code=status.HTTP_201_CREATED,
)
# 10 je Stunde und Konto (Schluessel = verifizierter sub, sonst IP).
@limiter.shared_limit("10/hour", scope="mp-publish")
async def publish_marketplace_preset(
    request: Request,
    user: User = Depends(current_user),
    db: AsyncSession = Depends(get_db),
) -> MarketplacePresetOut:
    """Veroeffentlichen aus der App: Multipart mit Teil `preset` (JSON,
    PublishIn) und Teil `preview` (JPEG). Die Vorschau wird nur im
    Dekodier-Subprozess neu kodiert (max. 1600 px, ohne Metadaten) und in
    derselben Transaktion wie das Preset gespeichert."""
    if not user.handle:
        raise _error(422, *HANDLE_REQUIRED)
    if not await may_publish(db, user):
        raise _error(403, *PUBLISH_BLOCKED)

    try:
        form = await request.form(max_files=2, max_fields=2)
    except StarletteHTTPException:
        # Body-Limit (413 too_large, Starlette-HTTPException, nicht die von
        # FastAPI) wirft beim Lesen ohne Content-Length aus receive(); nicht
        # als kaputten Body verschlucken.
        raise
    except Exception:  # noqa: BLE001 — kaputter Multipart-Body
        raise _error(422, "invalid_preset", "Anfrage ungültig.")
    raw_preset = await _part_bytes(form.get("preset"))
    raw_preview = await _part_bytes(form.get("preview"))
    if raw_preset is None or raw_preview is None:
        raise _error(422, "invalid_preset", "Teil „preset“ oder „preview“ fehlt.")
    payload = _parse_publish(raw_preset)
    if not raw_preview.startswith(JPEG_MAGIC):
        raise _error(415, "preview_not_jpeg", "Das Vorschaubild muss ein JPEG sein.")

    # Billige Pruefungen vor dem teuren Neu-Kodieren; nach dem Kodieren unter
    # Zeilensperre noch einmal (parallele Requests).
    await _check_quota_and_name(db, user, payload.name)
    # Transaktion vor dem Neu-Kodieren (bis zu 30 s Subprozess) beenden, sonst
    # haelt die Verbindung "idle in transaction". Bisher nur gelesen; commit
    # statt rollback, weil expire_on_commit=False die geladenen Objekte
    # (user) nicht verwirft.
    await db.commit()
    try:
        jpeg, width, height = await run_in_threadpool(previews.build_preview, raw_preview)
    except previews.PreviewBusy:
        raise _error(503, "preview_busy", previews.BUSY_PREVIEW_DETAIL)
    except previews.PreviewError:
        raise _error(422, "preview_invalid", previews.INVALID_PREVIEW_DETAIL)

    await _lock_user(db, user)
    await _check_quota_and_name(db, user, payload.name)
    preset = Preset(
        user_id=user.id,
        name=payload.name,
        status="public",
        genre=payload.genre,
        description=payload.description,
        # Nur gesendete Felder speichern: der Download liefert den Body so
        # zurueck, wie die App ihn geschickt hat (validiert, camelCase).
        body=payload.body.model_dump(mode="json", by_alias=True, exclude_unset=True),
        schema_version=payload.schema_version,
        groups=list(dict.fromkeys(payload.groups)),
        published_at=datetime.now(timezone.utc),
    )
    db.add(preset)
    try:
        await db.flush()
        sha = hashlib.sha256(jpeg).digest()
        db.add(
            PresetPreview(
                preset_id=preset.id, jpeg=jpeg, sha256=sha, width=width, height=height
            )
        )
        await db.commit()
    except IntegrityError:
        await db.rollback()
        raise _error(409, *NAME_TAKEN)
    await db.refresh(preset)
    return _to_out(preset, user.handle, sha)


@router.delete("/presets/{preset_id}", status_code=status.HTTP_204_NO_CONTENT)
@limiter.limit("60/minute")
async def withdraw_marketplace_preset(
    request: Request,
    preset_id: UUID,
    user: User = Depends(current_user),
    db: AsyncSession = Depends(get_db),
) -> None:
    """Zurueckziehen (endgueltig, status 'withdrawn'). Geht aus public und
    hidden. Aus einem auto-versteckten Preset wird die laufende Sperre zur
    Untergrenze (pin_publish_block): verstecken -> zurueckziehen -> neu
    veroeffentlichen umgeht keine Meldungen. Wiederholtes Zurueckziehen
    ist ein No-op (204)."""
    preset = (
        await db.execute(
            select(Preset)
            .where(Preset.id == preset_id, Preset.user_id == user.id)
            .with_for_update()
        )
    ).scalar_one_or_none()
    if preset is None:
        raise _error(404, "not_found", "Preset nicht gefunden.")
    if preset.status == "withdrawn":
        return None
    if is_auto_hidden(preset):
        await pin_publish_block(db, user.id)
    preset.status = "withdrawn"
    # Datensparsamkeit (Final-Review N9, web#3): die Vorschau wird nicht mehr
    # gebraucht. Name, Beschreibung und Einstellungen bleiben fuer Moderation
    # und Publish-Sperre bis zur Kontoloeschung (Datenschutz 5a und 6).
    await db.execute(delete(PresetPreview).where(PresetPreview.preset_id == preset.id))
    await db.commit()
    return None
