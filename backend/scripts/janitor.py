"""CLI-Entry fuer den Janitor (Retention, KC-Loeschungen).

Aufruf via Cron im Production-Stack:

    docker compose -f docker-compose.prod.yml exec -T api \
        python -m scripts.janitor

Liest dieselben DB-Settings wie die FastAPI-App. Jeder Schritt laeuft
isoliert in eigener Session: ein Crash in einem Schritt (z.B.
DB-Konflikt) bricht die uebrigen nicht ab, landet aber unter "errors" in
der JSON-Statistik und fuehrt zu Exit-Code 1 (Cron-Alerting).

Parallel-Laeufe (Cron + Probelauf in deploy.sh, zweiter Host, haengender
Lauf nach Host-Timeout) verhindert ein Postgres-Advisory-Lock auf
Session-Ebene (pg_try_advisory_lock). Ist er gehalten, endet das Skript
ohne Arbeit mit Exit 75 (EX_TEMPFAIL) und {"skipped": "lock"};
deployment/janitor.sh wertet das als "uebersprungen" (kein Alarm). Der Lock
endet spaetestens mit der Verbindung (Prozess-Ende, Timeout-Kill).
"""
from __future__ import annotations

import asyncio
import json
import sys
from collections.abc import Awaitable, Callable
from typing import Any

from sqlalchemy import text
from sqlalchemy.ext.asyncio import AsyncEngine, AsyncSession

from app.database import AsyncSessionLocal, engine
from app.janitor import prune_retention, retry_keycloak_deletions


# Fester Schluessel fuer pg_try_advisory_lock (bigint), nur vom Janitor genutzt.
JANITOR_LOCK_KEY = 0x4C756D656E4A6E  # "LumenJn"
# Exit-Code "uebersprungen, Lock gehalten" (sysexits EX_TEMPFAIL).
EX_SKIPPED = 75


Step = Callable[[AsyncSession], Awaitable[dict[str, Any] | None]]


def _steps() -> list[tuple[str, Step]]:
    async def retention(db: AsyncSession) -> dict[str, Any]:
        r = await prune_retention(db)
        return {"reportsDeleted": r.reports_deleted}

    async def keycloak(db: AsyncSession) -> dict[str, Any]:
        r = await retry_keycloak_deletions(db)
        return {
            "keycloakConfigured": r.configured,
            "keycloakCandidates": r.candidates,
            "keycloakDeleted": r.deleted,
            "keycloakErrors": r.errors,
            "keycloakGivenUp": r.given_up,
        }

    return [
        ("retention", retention),
        ("keycloak", keycloak),
    ]


async def _run() -> int:
    stats: dict[str, Any] = {}
    errors: dict[str, str] = {}
    for name, step in _steps():
        async with AsyncSessionLocal() as db:
            try:
                result = await step(db)
            except Exception as exc:  # noqa: BLE001 — Schritt isolieren
                errors[name] = f"{type(exc).__name__}: {exc}"[:500]
                try:
                    await db.rollback()
                except Exception:  # noqa: BLE001
                    pass
                continue
        if result:
            stats.update(result)
    stats["errors"] = errors
    print(json.dumps(stats))
    return 1 if errors else 0


async def _run_locked(eng: AsyncEngine | None = None) -> int:
    """_run unter dem Advisory-Lock; gehaltener Lock = EX_SKIPPED ohne Arbeit.

    Eigene Verbindung fuer den Lock, die Schritte nutzen ihre Sessions aus
    dem Pool. Nach dem Lock-Erwerb wird committet: der Lock ist
    session-level und ueberlebt das Transaktionsende, die Verbindung haengt
    aber nicht "idle in transaction".
    """
    async with (eng or engine).connect() as conn:
        got = (
            await conn.execute(
                text("SELECT pg_try_advisory_lock(:k)"), {"k": JANITOR_LOCK_KEY}
            )
        ).scalar_one()
        await conn.commit()
        if not got:
            print(json.dumps({"skipped": "lock", "errors": {}}))
            return EX_SKIPPED
        try:
            return await _run()
        finally:
            await conn.execute(
                text("SELECT pg_advisory_unlock(:k)"), {"k": JANITOR_LOCK_KEY}
            )
            await conn.commit()


async def _main() -> int:
    try:
        return await _run_locked()
    finally:
        await engine.dispose()


def main() -> int:
    # Frueheres Argument TTL_MINUTES (Upload-Cleanup) wird ignoriert, damit
    # alte Cron-Zeilen weiterlaufen.
    return asyncio.run(_main())


if __name__ == "__main__":
    sys.exit(main())
