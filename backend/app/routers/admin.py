"""Admin-Router (kleiner MVP).

Endpunkte:
- GET    /admin/users              — Liste mit Aggregaten (paginiert)
- PATCH  /admin/users/{id}         — is_disabled toggle
- GET    /admin/stats              — globale Counts
- GET    /admin/presets/reported   — gemeldete/auto-versteckte Presets
- POST   /admin/presets/{id}/clear-reports — Meldungen verwerfen, hidden
  wieder public (Freigeben); zurueckgezogene Presets nie (409)

Auth: alle Endpoints brauchen die `admin`-Realm-Rolle (siehe
`app.auth.current_admin`). Self-Disable ist erlaubt, aber nicht
sinnvoll — wir blocken's nicht extra, der Admin merkt das beim
naechsten /me sofort.
"""
from __future__ import annotations

from datetime import datetime, timezone
from uuid import UUID

from fastapi import APIRouter, Depends, HTTPException, Query, Response, status
from sqlalchemy import delete, desc, func, select
from sqlalchemy.ext.asyncio import AsyncSession

from app.auth import current_admin
from app.database import get_db
from app.moderation import is_auto_hidden, release_publish_block
from app.models import Preset, PresetDownload, PresetReport, User
from app.schemas import (
    AdminReportedPresetOut,
    AdminReportOut,
    AdminStatsOut,
    AdminUserOut,
    AdminUserPatchIn,
    PresetOut,
)


router = APIRouter()

# Zaehlende Status: zurueckgezogene Presets sind fuer Kontingent, Zaehler und
# Moderation erledigt.
ACTIVE_STATUSES = ("public", "hidden")


# Pagination der Admin-Listen (Audit 2026-11-28): Gesamtzahl im Header
# X-Total-Count, Response bleibt eine Liste. offset begrenzt, sonst laeuft
# ein riesiger Wert in einen int64-Ueberlauf (500).
ADMIN_LIST_LIMIT_DEFAULT = 100
ADMIN_LIST_LIMIT_MAX = 500
ADMIN_LIST_OFFSET_MAX = 100_000


@router.get("/users", response_model=list[AdminUserOut])
async def list_users(
    response: Response,
    limit: int = Query(
        default=ADMIN_LIST_LIMIT_DEFAULT, ge=1, le=ADMIN_LIST_LIMIT_MAX
    ),
    offset: int = Query(default=0, ge=0, le=ADMIN_LIST_OFFSET_MAX),
    _admin: User = Depends(current_admin),
    db: AsyncSession = Depends(get_db),
) -> list[AdminUserOut]:
    # Subqueries fuer User-Aggregate. Korrelierte SELECTs sind hier
    # einfacher zu lesen als ein big GROUP BY und bei <1000 Usern auch
    # performant genug.
    preset_count = (
        select(func.count(Preset.id))
        .where(Preset.user_id == User.id, Preset.status.in_(ACTIVE_STATUSES))
        .correlate(User)
        .scalar_subquery()
    )
    published_count = (
        select(func.count(Preset.id))
        .where(
            Preset.user_id == User.id,
            Preset.status == "public",
        )
        .correlate(User)
        .scalar_subquery()
    )

    total = (await db.execute(select(func.count(User.id)))).scalar_one()
    response.headers["X-Total-Count"] = str(total)
    rows = (
        await db.execute(
            select(
                User,
                preset_count.label("preset_count"),
                published_count.label("published_count"),
            )
            # User.id als Tiebreaker: stabile Reihenfolge ueber Seiten.
            .order_by(desc(User.created_at), User.id)
            .offset(offset)
            .limit(limit)
        )
    ).all()

    return [
        AdminUserOut(
            id=u.id,
            email=u.email,
            handle=u.handle,
            is_disabled=u.is_disabled,
            preset_count=int(p),
            published_preset_count=int(pub),
            created_at=u.created_at,
        )
        for u, p, pub in rows
    ]


@router.patch("/users/{user_id}", response_model=AdminUserOut)
async def patch_user(
    user_id: UUID,
    payload: AdminUserPatchIn,
    admin: User = Depends(current_admin),
    db: AsyncSession = Depends(get_db),
) -> AdminUserOut:
    # Selbst-Sperre verhindern: sonst sperrt sich der (ggf. einzige) Admin
    # versehentlich aus und braucht DB-Zugriff zum Entsperren.
    if user_id == admin.id and payload.is_disabled:
        raise HTTPException(
            status_code=status.HTTP_400_BAD_REQUEST,
            detail="Du kannst dich nicht selbst sperren.",
        )
    user = (
        await db.execute(select(User).where(User.id == user_id))
    ).scalar_one_or_none()
    if user is None:
        raise HTTPException(status_code=404, detail="User nicht gefunden.")

    user.is_disabled = payload.is_disabled
    await db.commit()
    await db.refresh(user)

    # Aggregate fuer den Response erneut holen — wir wollen die UI
    # konsistent halten.
    counts = {
        "preset": int(
            (
                await db.execute(
                    select(func.count(Preset.id)).where(
                        Preset.user_id == user.id,
                        Preset.status.in_(ACTIVE_STATUSES),
                    )
                )
            ).scalar_one()
        ),
        "published": int(
            (
                await db.execute(
                    select(func.count(Preset.id)).where(
                        Preset.user_id == user.id,
                        Preset.status == "public",
                    )
                )
            ).scalar_one()
        ),
    }
    return AdminUserOut(
        id=user.id,
        email=user.email,
        handle=user.handle,
        is_disabled=user.is_disabled,
        preset_count=counts["preset"],
        published_preset_count=counts["published"],
        created_at=user.created_at,
    )


@router.get("/stats", response_model=AdminStatsOut)
async def get_stats(
    _admin: User = Depends(current_admin),
    db: AsyncSession = Depends(get_db),
) -> AdminStatsOut:
    user_total = (
        await db.execute(select(func.count(User.id)))
    ).scalar_one()
    user_disabled = (
        await db.execute(select(func.count(User.id)).where(User.is_disabled.is_(True)))
    ).scalar_one()
    by_status = {"public": 0, "hidden": 0, "withdrawn": 0}
    for st, n in (
        await db.execute(select(Preset.status, func.count(Preset.id)).group_by(Preset.status))
    ).all():
        by_status[st] = int(n)
    downloads_total = (
        await db.execute(select(func.coalesce(func.sum(Preset.download_count), 0)))
    ).scalar_one()
    downloads_today = (
        await db.execute(
            select(func.count())
            .select_from(PresetDownload)
            .where(PresetDownload.day == datetime.now(timezone.utc).date())
        )
    ).scalar_one()
    report_open = (
        await db.execute(
            select(func.count(PresetReport.id))
            .join(Preset, Preset.id == PresetReport.preset_id)
            .where(Preset.status.in_(ACTIVE_STATUSES))
        )
    ).scalar_one()

    return AdminStatsOut(
        user_count=int(user_total),
        user_disabled_count=int(user_disabled),
        preset_count=by_status["public"] + by_status["hidden"],
        preset_published_count=by_status["public"],
        presets_by_status=by_status,
        downloads_total=int(downloads_total),
        downloads_today=int(downloads_today),
        report_open_count=int(report_open),
    )


# ----- Moderation (gemeldete Presets) -----


@router.get("/presets/reported", response_model=list[AdminReportedPresetOut])
async def list_reported_presets(
    _admin: User = Depends(current_admin),
    db: AsyncSession = Depends(get_db),
) -> list[AdminReportedPresetOut]:
    """Alle nicht zurueckgezogenen Presets mit mindestens einer Meldung —
    inkl. der per Auto-Hide versteckten (status 'hidden'). Grundlage fuer
    die Freigabe-Entscheidung. Meldungen auf zurueckgezogenen Presets gelten
    als erledigt. Ohne Reporter-Identitaet (nur Grund + Zeitpunkt)."""
    rows = (
        await db.execute(
            select(Preset, User.email, User.is_disabled)
            .join(User, User.id == Preset.user_id)
            .where(Preset.report_count > 0, Preset.status.in_(ACTIVE_STATUSES))
            .order_by(desc(Preset.report_count), desc(Preset.updated_at))
            .limit(200)
        )
    ).all()
    ids = [p.id for p, _, _ in rows]
    reports: dict[UUID, list[AdminReportOut]] = {i: [] for i in ids}
    if ids:
        for r in (
            await db.execute(
                select(PresetReport)
                .where(PresetReport.preset_id.in_(ids))
                .order_by(PresetReport.created_at)
            )
        ).scalars():
            reports[r.preset_id].append(
                AdminReportOut(reason=r.reason, created_at=r.created_at)
            )
    return [
        AdminReportedPresetOut(
            id=p.id,
            name=p.name,
            description=p.description,
            genre=p.genre,
            status=p.status,
            report_count=p.report_count,
            owner_id=p.user_id,
            owner_email=email,
            owner_is_disabled=disabled,
            updated_at=p.updated_at,
            reports=reports[p.id],
        )
        for p, email, disabled in rows
    ]


@router.post("/presets/{preset_id}/clear-reports", response_model=PresetOut)
async def clear_preset_reports(
    preset_id: UUID,
    _admin: User = Depends(current_admin),
    db: AsyncSession = Depends(get_db),
) -> PresetOut:
    """Freigeben: Meldungen eines (faelschlich) gemeldeten Presets verwerfen,
    report_count auf 0 und ein verstecktes Preset wieder 'public'. War es
    auto-versteckt, wird die Publish-Sperre des Creators aufgehoben, sofern
    kein weiteres seiner Presets auto-versteckt ist — hoechstens bis zur
    Untergrenze aus zurueckgezogenen auto-versteckten Presets
    (publish_block_floor). Zurueckgezogene Presets sind endgueltig (409)."""
    preset = (
        await db.execute(
            select(Preset).where(Preset.id == preset_id).with_for_update()
        )
    ).scalar_one_or_none()
    if preset is None:
        raise HTTPException(status_code=404, detail="Preset nicht gefunden.")
    if preset.status == "withdrawn":
        raise HTTPException(
            status_code=status.HTTP_409_CONFLICT,
            detail={
                "code": "withdrawn",
                "message": "Das Preset wurde vom Autor zurückgezogen und kann nicht freigegeben werden.",
            },
        )
    # Nur ein Freispruch fuer GENAU das Preset, das die Sperre ausgeloest
    # hat, hebt sie auf — eine verworfene Einzelmeldung auf einem anderen
    # (oeffentlichen) Preset nicht.
    was_auto_hidden = is_auto_hidden(preset)
    await db.execute(delete(PresetReport).where(PresetReport.preset_id == preset.id))
    preset.report_count = 0
    preset.status = "public"
    await db.flush()
    if was_auto_hidden:
        await release_publish_block(db, preset.user_id)
    await db.commit()
    await db.refresh(preset)
    return PresetOut.model_validate(preset)
