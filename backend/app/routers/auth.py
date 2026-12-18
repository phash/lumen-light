"""Auth-Router — GET /me, DELETE /me, GET /me/export (siehe ADR-010).

Login/Logout/Refresh/Register laufen ueber den externen Keycloak-Realm.
DELETE/Export sind DSGVO Art. 17 + 20.
"""
import logging
from datetime import datetime, timezone
from uuid import UUID

from typing import Any

from fastapi import APIRouter, Depends, HTTPException, Request, Response, status
from fastapi.concurrency import run_in_threadpool
from fastapi.responses import JSONResponse
from pydantic import BaseModel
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
from app.database import get_db
from app.moderation import may_publish
from app import keycloak_admin
from app.janitor import keycloak_retry_delay
from app.keycloak_admin import attempt_delete_user as kc_attempt_delete
from app.models import (
    AccountTombstone,
    KeycloakDeletion,
    Preset,
    PresetPreview,
    PresetReport,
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
            .where(
                Preset.user_id == user.id,
                Preset.status.in_(("public", "hidden")),
            )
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
    await _delete_account(user, db)
    return None


async def _delete_account(user: User, db: AsyncSession) -> None:
    """Loescht alle Daten des Users:

    1. In EINER Transaktion: User (Cascade presets inkl. Vorschauen und
       Download-Zeilen; preset_reports werden per SET NULL anonymisiert),
       Grabstein (SHA-256(sub) + deleted_at, verhindert JIT-Wiederbelebung
       durch noch gueltige Tokens) und die Vormerkung der Keycloak-Loeschung.
    2. Keycloak-Account via Admin-API loeschen (Service-Account, falls
       konfiguriert). Erfolg -> Vormerkung weg; Fehler -> attempts/last_error,
       der Janitor wiederholt mit Backoff. Ein KC-Ausfall liefert dem Client
       trotzdem 204 (App-Daten sind weg).
    """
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
    await db.commit()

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

class PresetExport(BaseModel):
    """Vollstaendiger Snapshot eines eigenen Marketplace-Presets —
    DSGVO Art. 20 Datenuebertragbarkeit."""
    model_config = CAMEL_OUT_CONFIG
    id: UUID
    name: str
    status: str
    genre: str | None
    description: str | None
    schema_version: int
    groups: list[str]
    body: dict
    download_count: int
    report_count: int
    published_at: datetime
    created_at: datetime
    updated_at: datetime
    # SHA-256 (hex) des gespeicherten Vorschau-JPEGs, None ohne Vorschau.
    # Die Vorschau selbst ist oeffentlich und liegt nicht im Export.
    preview_sha256: str | None = None


class ReportExport(BaseModel):
    """Eine vom User abgegebene Marketplace-Meldung. Selbst abgegebene
    Reports sind Auskunfts-pflichtig (Art. 15) — der Reason-Text ist
    User-Inhalt."""
    model_config = CAMEL_OUT_CONFIG
    id: UUID
    preset_id: UUID
    reason: str
    created_at: datetime


class MeExport(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    id: UUID
    email: str  # str statt EmailStr — siehe UserOut/AdminUserOut
    handle: str | None
    bio: str | None
    created_at: datetime
    presets: list[PresetExport]
    submitted_reports: list[ReportExport]


@router.get("/me/export", response_model=MeExport)
@limiter.limit("10/minute")
async def export_me(
    request: Request,
    # Auch gesperrte Accounts behalten ihr Auskunftsrecht (Art. 15/20).
    user: User = Depends(current_user_allow_disabled),
    db: AsyncSession = Depends(get_db),
) -> MeExport:
    """Komplett-Export aller User-Daten in einem JSON: Profil, eigene
    Marketplace-Presets (alle Status) und die selbst abgegebenen Meldungen
    (DSGVO Art. 15 + 20)."""
    presets_result = await db.execute(
        select(Preset, PresetPreview.sha256)
        .outerjoin(PresetPreview, PresetPreview.preset_id == Preset.id)
        .where(Preset.user_id == user.id)
        .order_by(Preset.name, Preset.published_at)
    )
    presets = [
        PresetExport.model_validate(p).model_copy(
            update={"preview_sha256": bytes(sha).hex() if sha is not None else None}
        )
        for p, sha in presets_result.all()
    ]

    reports_result = await db.execute(
        select(PresetReport)
        .where(PresetReport.reporter_user_id == user.id)
        .order_by(PresetReport.created_at)
    )
    reports = [ReportExport.model_validate(r) for r in reports_result.scalars().all()]

    return MeExport(
        id=user.id,
        email=user.email,
        handle=user.handle,
        bio=user.bio,
        created_at=user.created_at,
        presets=presets,
        submitted_reports=reports,
    )
