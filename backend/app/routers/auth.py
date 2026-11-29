"""Auth-Router — GET /me, DELETE /me, GET /me/export (siehe ADR-010).

Login/Logout/Refresh/Register laufen ueber den externen Keycloak-Realm.
DELETE/Export sind DSGVO Art. 17 + 20.
"""
import logging
from datetime import date, datetime, timedelta, timezone
from uuid import UUID

from typing import Any

from fastapi import APIRouter, Depends, HTTPException, Request, Response, status
from fastapi.concurrency import run_in_threadpool
from fastapi.responses import JSONResponse
from pydantic import BaseModel, ConfigDict
from sqlalchemy import delete, desc, select, update
from sqlalchemy.exc import IntegrityError
from sqlalchemy.ext.asyncio import AsyncSession

from app.auth import (
    REAUTH_MAX_AGE_SECONDS,
    current_user,
    current_user_allow_disabled,
    current_user_and_claims_allow_disabled,
    has_recent_authentication,
    hash_sub,
)
from app.config import settings
from app.database import get_db
from app.moderation import may_publish
from app import keycloak_admin
from app.janitor import keycloak_retry_delay
from app.keycloak_admin import attempt_delete_user as kc_attempt_delete
from app.models import (
    AccountTombstone,
    Feedback,
    Image,
    ImageEdit,
    KeycloakDeletion,
    Preset,
    PresetApply,
    PresetReport,
    StoragePurge,
    User,
)
from app.rate_limit import limiter
from app.schemas import (
    CAMEL_BASE_CONFIG,
    CAMEL_OUT_CONFIG,
    PresetOut,
    ProfileIn,
    ProfileOut,
    UserOut,
)
from app.storage import StorageService, get_storage


logger = logging.getLogger(__name__)
router = APIRouter()


@router.get("/me", response_model=UserOut)
async def me(user: User = Depends(current_user)) -> UserOut:
    return UserOut.model_validate(user)


@router.get("/me/profile", response_model=ProfileOut)
async def get_profile(user: User = Depends(current_user)) -> ProfileOut:
    return ProfileOut.model_validate(user)


def _normalize_profile_text(value: str | None) -> str | None:
    """Profiltext vergleichbar machen: Rand-Leerzeichen weg, leer -> None."""
    if value is None:
        return None
    stripped = value.strip()
    return stripped or None


@router.patch("/me/profile", response_model=ProfileOut)
async def update_profile(
    payload: ProfileIn,
    user: User = Depends(current_user),
    db: AsyncSession = Depends(get_db),
) -> ProfileOut:
    # PATCH ist partiell: nur tatsaechlich gesendete Felder anfassen, sonst
    # loescht ein PATCH, der z.B. nur bio schickt, stillschweigend den handle
    # (= oeffentlicher Marketplace-Creator-Name). exclude_unset trennt
    # "nicht gesendet" sauber von "explizit auf null gesetzt".
    # Runde 3: vor dem Vergleich normalisieren (strip, leer -> None), damit
    # bio "" als Leeren zaehlt und Rand-Leerzeichen keine Aenderung sind.
    data = {
        field: _normalize_profile_text(value)
        for field, value in payload.model_dump(exclude_unset=True).items()
    }
    # Runde 2: waehrend der Publish-Sperre (Meldungen/Auto-Hide) sind Handle
    # und Bio oeffentlich sichtbar und damit Spam-Flaeche. Leeren und
    # unveraendert Mitschicken bleiben erlaubt, Neues nicht.
    changes_public_text = any(
        data[field] is not None
        and data[field] != _normalize_profile_text(getattr(user, field))
        for field in ("handle", "bio")
        if field in data
    )
    if changes_public_text and not await may_publish(db, user):
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail=(
                "Eines deiner Presets wurde wegen Meldungen zurückgezogen — "
                "bis zur Klärung kannst du dein Profil nicht ändern."
            ),
        )
    if "handle" in data:
        user.handle = data["handle"]
    if "bio" in data:
        user.bio = data["bio"]
    try:
        await db.commit()
    except IntegrityError:
        await db.rollback()
        raise HTTPException(status_code=409, detail="Handle bereits vergeben.")
    await db.refresh(user)
    return ProfileOut.model_validate(user)


@router.get("/me/published-presets", response_model=list[PresetOut])
async def list_published_presets(
    user: User = Depends(current_user),
    db: AsyncSession = Depends(get_db),
) -> list[PresetOut]:
    rows = (
        await db.execute(
            select(Preset)
            .where(Preset.user_id == user.id, Preset.visibility == "public")
            .order_by(desc(Preset.published_at))
        )
    ).scalars().all()
    return [PresetOut.model_validate(p) for p in rows]


# ----- DSGVO Art. 17 (Loeschung) -----

REAUTH_REQUIRED_CODE = "reauth_required"
_REAUTH_DETAIL = "Bitte melde dich erneut an, um dein Konto zu löschen."
# RFC 9470 (Step-up): Header-Werte muessen latin-1 sein -> ASCII-Text.
_REAUTH_WWW_AUTHENTICATE = (
    'Bearer error="insufficient_user_authentication", '
    'error_description="Recent authentication required", '
    f'max_age="{REAUTH_MAX_AGE_SECONDS}"'
)


@router.delete(
    "/me", status_code=status.HTTP_204_NO_CONTENT, response_model=None
)
# Eigenes, enges Limit: irreversible Aktion. Reicht fuer den 401-Reauth-
# Umweg plus Wiederholungen nach Fehlern.
@limiter.limit("5/hour")
async def delete_me(
    request: Request,
    # Auch gesperrte Accounts duerfen ihre Daten loeschen (Art. 17).
    resolved: tuple[User, dict[str, Any]] = Depends(
        current_user_and_claims_allow_disabled
    ),
    db: AsyncSession = Depends(get_db),
    storage: StorageService = Depends(get_storage),
) -> Response | None:
    """Loescht alle Daten des aktuellen Users.

    0. Re-Authentifizierung: die letzte interaktive Anmeldung (auth_time)
       muss juenger als REAUTH_MAX_AGE_SECONDS sein, sonst 401 mit
       ``code: "reauth_required"`` — ein liegengebliebener oder geklauter
       Token allein reicht nicht fuer die irreversible Loeschung. Die SPA
       meldet dann per prompt=login neu an und setzt die Loeschung fort.

    Danach _delete_account (Schritte 1-3).
    """
    user, claims = resolved
    if not has_recent_authentication(claims):
        return JSONResponse(
            status_code=status.HTTP_401_UNAUTHORIZED,
            content={"detail": _REAUTH_DETAIL, "code": REAUTH_REQUIRED_CODE},
            headers={"WWW-Authenticate": _REAUTH_WWW_AUTHENTICATE},
        )
    await _delete_account(user, db, storage)
    return None


async def _delete_account(
    user: User, db: AsyncSession, storage: StorageService
) -> None:
    """Loescht alle Daten des Users:

    1. DB zuerst, in EINER Transaktion: User (Cascade presets/images/
       image_edits; feedback/preset_reports werden per SET NULL
       anonymisiert), Grabstein (SHA-256(sub) + deleted_at, verhindert JIT-
       Wiederbelebung durch noch gueltige Tokens) und eine Purge-Vormerkung
       fuer den S3-Prefix <user_id>/ (storage_purges, not_before = jetzt +
       Upload-Policy-Gueltigkeit + Puffer). Scheitert der Commit, ist in S3
       noch nichts geloescht -> kein User ohne Objekte.
    2. Sofort-Purge aller Objekte unter <user_id>/ (best effort). Die
       Vormerkung bleibt trotzdem stehen: eine noch gueltige Upload-Policy
       kann nach der Loeschung ein Staging-Objekt nachschieben; der Janitor
       purgt den Prefix nach Ablauf von not_before erneut und loescht die
       Vormerkung erst dann.
    3. Keycloak-Account via Admin-API loeschen (Service-Account, falls
       konfiguriert). Die Loeschung ist in Schritt 1 in keycloak_deletions
       vorgemerkt (gleiche Transaktion wie der Grabstein): Erfolg -> Row weg;
       Fehler -> attempts/last_error, der Janitor wiederholt mit Backoff. Ein
       KC-Ausfall liefert dem Client trotzdem 204 (App-Daten sind weg).
    """
    prefix = f"{user.id}/"
    keycloak_sub = user.keycloak_sub
    # Admin-Sperre ueberlebt die Loeschung (sonst Ban-Umgehung: gesperrter
    # User loescht sich und provisioniert per Re-Login frisch).
    banned = user.is_disabled
    now = datetime.now(timezone.utc)
    await db.delete(user)
    # Grabstein in derselben Transaktion wie die Loeschung. merge statt add:
    # erneutes Loeschen nach Re-Provisionierung aktualisiert deleted_at.
    await db.merge(
        AccountTombstone(
            sub_hash=hash_sub(keycloak_sub),
            deleted_at=now,
            banned=banned,
        )
    )
    # KC-Loeschung vormerken (M2): ueberlebt einen Crash/KC-Ausfall nach
    # dem Commit, der Janitor arbeitet die Row ab.
    await db.merge(
        KeycloakDeletion(
            keycloak_sub=keycloak_sub,
            attempts=0,
            last_error=None,
            next_attempt_at=now,
        )
    )
    purge = await db.merge(
        StoragePurge(
            prefix=prefix,
            attempts=0,
            last_error=None,
            not_before=now
            + timedelta(
                seconds=settings.presigned_url_expires_in
                + settings.janitor_grace_seconds
            ),
        )
    )
    await db.commit()

    try:
        # boto3 ist synchron/blockierend -> Threadpool.
        await run_in_threadpool(storage.delete_prefix, prefix)
    except Exception as exc:  # noqa: BLE001 — Vormerkung existiert bereits
        logger.warning("delete_me: S3-Purge fuer %s fehlgeschlagen: %s", prefix, exc)
        try:
            purge.attempts = 1
            purge.last_error = str(exc)[:500]
            await db.commit()
        except Exception:  # noqa: BLE001 — Diagnose-Info, nicht kritisch
            await db.rollback()

    # Erst nach erfolgreichem App-Cleanup den KC-Account abraeumen.
    # Ohne Service-Account (Dev) bleibt die Vormerkung fuer den Janitor
    # stehen, bis die Credentials gesetzt sind.
    if keycloak_admin.is_configured():
        await _delete_keycloak_account(db, keycloak_sub)


async def _delete_keycloak_account(db: AsyncSession, keycloak_sub: str) -> None:
    """Sofortversuch der KC-Loeschung. Wirft nie: der App-Teil ist bereits
    committet, der Client bekommt in jedem Fall 204."""
    try:
        # Bis zu zwei blockierende httpx-Roundtrips (Token + DELETE, zusammen
        # bis 15 s) -> Threadpool.
        error = await run_in_threadpool(kc_attempt_delete, keycloak_sub)
    except Exception as exc:  # noqa: BLE001 — nach Commit kein 500
        error = f"{type(exc).__name__}: {exc}"[:500]
    cond = KeycloakDeletion.keycloak_sub == keycloak_sub
    try:
        if error is None:
            await db.execute(delete(KeycloakDeletion).where(cond))
        else:
            logger.warning(
                "delete_me: KC-Loeschung fehlgeschlagen, Janitor wiederholt: %s", error
            )
            await db.execute(
                update(KeycloakDeletion)
                .where(cond)
                .values(
                    attempts=1,
                    last_error=error[:500],
                    next_attempt_at=datetime.now(timezone.utc) + keycloak_retry_delay(1),
                )
            )
        await db.commit()
    except Exception as exc:  # noqa: BLE001 — Vormerkung existiert bereits
        logger.warning("delete_me: KC-Vormerkung nicht aktualisiert: %s", exc)
        await db.rollback()


# ----- DSGVO Art. 15 + 20 (Auskunft + Datenuebertragbarkeit) -----

class ImageExport(BaseModel):
    model_config = CAMEL_OUT_CONFIG
    id: UUID
    original_filename: str
    content_type: str
    size_bytes: int | None
    upload_state: str
    created_at: datetime
    confirmed_at: datetime | None
    download_url: str
    download_url_expires_in: int
    # H2b: Lighttable-Metadaten (vom User vergeben).
    rating: int = 0
    color_label: str | None = None
    flag: str = "none"
    # Persistierter Editor-Bearbeitungsstand (C1) — User-erzeugter Inhalt,
    # gehoert in einen vollstaendigen Art.-15/20-Export. None, wenn das Bild
    # nie im Editor bearbeitet/gespeichert wurde.
    edit_state: dict | None = None


class PresetExport(BaseModel):
    """Vollstaendiger Preset-Snapshot inkl. Marketplace-Metadaten —
    DSGVO Art. 20 Datenuebertragbarkeit."""
    model_config = CAMEL_OUT_CONFIG
    id: UUID
    name: str
    adjustments: dict
    masks: list
    # Crop/Straighten/Lens-Geometrie ist User-erzeugter Inhalt (Migration
    # 009) und gehoert in den Export.
    geometry: dict | None
    visibility: str
    genre: str | None
    description: str | None
    preview_image_id: UUID | None
    published_at: datetime | None
    apply_count: int
    report_count: int
    created_at: datetime
    updated_at: datetime


class ReportExport(BaseModel):
    """Eine vom User abgegebene Marketplace-Meldung. Selbst abgegebene
    Reports sind Auskunfts-pflichtig (Art. 15) — der Reason-Text ist
    User-Inhalt."""
    model_config = CAMEL_OUT_CONFIG
    id: UUID
    preset_id: UUID
    reason: str
    created_at: datetime


class FeedbackExport(BaseModel):
    """Vom User abgegebenes Feedback. Der Message-Text ist freier User-Inhalt
    und auskunfts-/uebertragbarkeitspflichtig (Art. 15 + 20) — und bleibt bei
    Loeschung nur anonymisiert erhalten, ist also gerade vorher exportwichtig."""
    model_config = CAMEL_OUT_CONFIG
    id: UUID
    kind: str
    message: str
    page: str | None
    status: str
    created_at: datetime


class ApplyExport(BaseModel):
    """Apply-Dedupe-Eintrag (Marketplace): welches Preset der User an
    welchem Tag angewendet hat. Der Janitor loescht Eintraege vor dem
    aktuellen Tag, der Export enthaelt also hoechstens den heutigen Stand."""
    model_config = CAMEL_OUT_CONFIG
    preset_id: UUID
    day: date


class MeExport(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    id: UUID
    email: str  # str statt EmailStr — siehe UserOut/AdminUserOut
    handle: str | None
    bio: str | None
    created_at: datetime
    presets: list[PresetExport]
    images: list[ImageExport]
    submitted_reports: list[ReportExport]
    feedbacks: list[FeedbackExport]
    marketplace_applies: list[ApplyExport] = []


@router.get("/me/export", response_model=MeExport)
@limiter.limit("10/minute")
async def export_me(
    request: Request,
    # Auch gesperrte Accounts behalten ihr Auskunftsrecht (Art. 15/20).
    user: User = Depends(current_user_allow_disabled),
    db: AsyncSession = Depends(get_db),
    storage: StorageService = Depends(get_storage),
) -> MeExport:
    """Komplett-Export aller User-Daten in einem JSON. Fuer jedes Bild
    wird ein frischer Pre-Signed-Download-URL beigelegt (gueltig laut
    settings.presigned_url_expires_in). Inklusive Marketplace-Metadaten
    auf Preset-Ebene und der vom User selbst abgegebenen Meldungen
    (DSGVO Art. 15 + 20)."""
    presets_result = await db.execute(
        select(Preset).where(Preset.user_id == user.id).order_by(Preset.name)
    )
    presets = [PresetExport.model_validate(p) for p in presets_result.scalars().all()]

    images_result = await db.execute(
        select(Image).where(Image.user_id == user.id).order_by(Image.created_at)
    )
    image_rows = images_result.scalars().all()

    # Edit-States der eigenen Bilder in einer Query (image_id -> state).
    edits_by_image: dict[UUID, dict] = {}
    if image_rows:
        edit_rows = await db.execute(
            select(ImageEdit).where(
                ImageEdit.image_id.in_([img.id for img in image_rows])
            )
        )
        edits_by_image = {e.image_id: e.state for e in edit_rows.scalars().all()}

    images: list[ImageExport] = []
    for img in image_rows:
        url, expires = storage.presign_get(img.bucket_key, attachment=True)
        images.append(ImageExport(
            id=img.id,
            original_filename=img.original_filename,
            content_type=img.content_type,
            size_bytes=img.size_bytes,
            upload_state=img.upload_state,
            created_at=img.created_at,
            confirmed_at=img.confirmed_at,
            download_url=url,
            download_url_expires_in=expires,
            rating=img.rating,
            color_label=img.color_label,
            flag=img.flag,
            edit_state=edits_by_image.get(img.id),
        ))

    reports_result = await db.execute(
        select(PresetReport)
        .where(PresetReport.reporter_user_id == user.id)
        .order_by(PresetReport.created_at)
    )
    reports = [ReportExport.model_validate(r) for r in reports_result.scalars().all()]

    feedback_result = await db.execute(
        select(Feedback)
        .where(Feedback.user_id == user.id)
        .order_by(Feedback.created_at)
    )
    feedbacks = [
        FeedbackExport.model_validate(f) for f in feedback_result.scalars().all()
    ]

    applies_result = await db.execute(
        select(PresetApply)
        .where(PresetApply.user_id == user.id)
        .order_by(PresetApply.day, PresetApply.preset_id)
    )
    applies = [ApplyExport.model_validate(a) for a in applies_result.scalars().all()]

    return MeExport(
        id=user.id,
        email=user.email,
        handle=user.handle,
        bio=user.bio,
        created_at=user.created_at,
        presets=presets,
        images=images,
        submitted_reports=reports,
        feedbacks=feedbacks,
        marketplace_applies=applies,
    )
