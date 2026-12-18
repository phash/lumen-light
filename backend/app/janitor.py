"""Janitor — periodische Aufraeum-Tasks.

- `prune_retention()` (Review 2026-11): Marketplace-Meldungen nach Ablauf
  der Retention-Frist loeschen (DSGVO Speicherbegrenzung).
- `retry_keycloak_deletions()` (Review 2026-11 r2): ausstehende KC-Account-
  Loeschungen aus DELETE /me mit exponentiellem Backoff wiederholen.

Robustheit: Kandidaten werden per FOR UPDATE SKIP LOCKED gesperrt (kein
Wettlauf mit einem parallelen Janitor-Lauf), geloescht wird per
DELETE ... WHERE.

Alle Funktionen sind async und werden von `backend/scripts/janitor.py`
(Cron) aufgerufen.
"""
from __future__ import annotations

import asyncio
import logging
from collections.abc import Callable
from dataclasses import dataclass
from datetime import datetime, timedelta, timezone

from sqlalchemy import delete, func, select, update
from sqlalchemy.ext.asyncio import AsyncSession

from app import keycloak_admin
from app.config import settings
from app.moderation import REPORT_AUTOHIDE_THRESHOLD
from app.models import KeycloakDeletion, Preset, PresetDownload, PresetReport


logger = logging.getLogger(__name__)

__all__ = [
    "REPORT_AUTOHIDE_THRESHOLD",
    "KEYCLOAK_DELETE_MAX_ATTEMPTS",
    "keycloak_retry_delay",
    "prune_retention",
    "retry_keycloak_deletions",
]


# Obergrenze pro Lauf — haelt Sperren und Laufzeit klein, Rest im naechsten Lauf.
BATCH_SIZE = 500


@dataclass
class RetentionResult:
    reports_deleted: int
    downloads_deleted: int = 0


async def prune_retention(
    db: AsyncSession, *, now: datetime | None = None
) -> RetentionResult:
    """DSGVO-Speicherbegrenzung.

    Marketplace-Meldungen (aelter als report_retention_days) nur bei
    NICHT-oeffentlichen Presets unterhalb der Auto-Hide-Schwelle. Begruendung:
    - Die Meldung dient als Dedupe (eine pro Reporter+Preset). Wuerde sie bei
      einem oeffentlichen Preset geloescht, koennte derselbe User erneut
      melden und report_count stiege durch denselben Reporter.
    - Versteckte und zurueckgezogene Presets koennen nicht gemeldet werden.
    - Auto-versteckte Presets (report_count >= Schwelle) behalten ihre
      Meldungen als Moderationsgrundlage, bis der Admin sie verwirft
      (clear-reports loescht sie) oder das Konto geloescht wird (Cascade).
    presets.report_count bleibt als denormalisierter Moderationsstand
    unveraendert."""
    current = now or datetime.now(timezone.utc)
    prunable_presets = select(Preset.id).where(
        Preset.status != "public",
        Preset.report_count < REPORT_AUTOHIDE_THRESHOLD,
    )
    rep = await db.execute(
        delete(PresetReport).where(
            PresetReport.created_at
            < current - timedelta(days=settings.report_retention_days),
            PresetReport.preset_id.in_(prunable_presets),
        ).execution_options(synchronize_session="fetch")
    )
    # Download-Dedupe-Zeilen brauchen nur den laufenden Tag (Salz lebt 26 h).
    dl = await db.execute(
        delete(PresetDownload).where(
            PresetDownload.day < current.date() - timedelta(days=2)
        )
    )
    await db.commit()
    return RetentionResult(
        reports_deleted=int(rep.rowcount or 0),  # type: ignore[attr-defined]
        downloads_deleted=int(dl.rowcount or 0),  # type: ignore[attr-defined]
    )


# ----- Keycloak-Loeschungen (M2) -----

# Danach gibt der Janitor auf (Row bleibt fuer manuelle Nacharbeit stehen
# und wird in der Statistik als givenUp gezaehlt -> Alerting).
KEYCLOAK_DELETE_MAX_ATTEMPTS = 50
_KC_BACKOFF_BASE = timedelta(minutes=1)
_KC_BACKOFF_MAX = timedelta(hours=24)


def keycloak_retry_delay(attempts: int) -> timedelta:
    """Exponentieller Backoff nach `attempts` Fehlversuchen: 1, 2, 4, ...
    Minuten, gedeckelt auf 24 h."""
    exponent = max(attempts - 1, 0)
    if exponent >= 20:
        return _KC_BACKOFF_MAX
    return min(_KC_BACKOFF_BASE * (2**exponent), _KC_BACKOFF_MAX)


@dataclass
class KeycloakRetryResult:
    configured: bool
    candidates: int
    deleted: int
    errors: int
    given_up: int


async def retry_keycloak_deletions(
    db: AsyncSession,
    *,
    now: datetime | None = None,
    attempt: Callable[[str], str | None] | None = None,
) -> KeycloakRetryResult:
    """Faellige Vormerkungen (next_attempt_at <= now, attempts < Maximum)
    erneut gegen die KC-Admin-API loeschen. Erfolg (204/404) -> Row weg;
    Fehler -> attempts+1, last_error, next_attempt_at per Backoff. Ohne
    konfigurierten Service-Account bleibt alles stehen."""
    current = now or datetime.now(timezone.utc)
    given_up = int(
        (
            await db.execute(
                select(func.count())
                .select_from(KeycloakDeletion)
                .where(KeycloakDeletion.attempts >= KEYCLOAK_DELETE_MAX_ATTEMPTS)
            )
        ).scalar_one()
    )
    if not keycloak_admin.is_configured():
        return KeycloakRetryResult(False, 0, 0, 0, given_up)
    run = attempt or keycloak_admin.attempt_delete_user
    rows = list(
        (
            await db.execute(
                select(KeycloakDeletion)
                .where(
                    KeycloakDeletion.next_attempt_at <= current,
                    KeycloakDeletion.attempts < KEYCLOAK_DELETE_MAX_ATTEMPTS,
                )
                .order_by(KeycloakDeletion.next_attempt_at)
                .limit(BATCH_SIZE)
                .with_for_update(skip_locked=True)
            )
        ).scalars().all()
    )
    deleted = 0
    errors = 0
    for row in rows:
        sub = row.keycloak_sub
        try:
            # Blockierendes httpx -> Thread, damit der Loop frei bleibt.
            error = await asyncio.to_thread(run, sub)
        except Exception as exc:  # noqa: BLE001 — naechster Lauf
            error = f"{type(exc).__name__}: {exc}"
        cond = KeycloakDeletion.keycloak_sub == sub
        if error is None:
            await db.execute(
                delete(KeycloakDeletion)
                .where(cond)
                .execution_options(synchronize_session="fetch")
            )
            deleted += 1
            continue
        attempts = row.attempts + 1
        await db.execute(
            update(KeycloakDeletion)
            .where(cond)
            .values(
                attempts=attempts,
                last_error=error[:500],
                next_attempt_at=current + keycloak_retry_delay(attempts),
            )
            .execution_options(synchronize_session="fetch")
        )
        errors += 1
        if attempts >= KEYCLOAK_DELETE_MAX_ATTEMPTS:
            given_up += 1
            logger.error("KC-Loeschung nach %d Versuchen aufgegeben", attempts)
    await db.commit()
    return KeycloakRetryResult(True, len(rows), deleted, errors, given_up)
