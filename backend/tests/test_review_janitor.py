"""Janitor: Retention der Meldungen und Schritt-Isolation im Skript."""
from __future__ import annotations

from datetime import datetime, timedelta, timezone
from uuid import UUID

from sqlalchemy import select

from app.janitor import prune_retention
from app.models import PresetReport
from tests.seed import seed_preset


async def test_retention_loescht_alte_meldungen(db_session, user_a):
    old = datetime.now(timezone.utc) - timedelta(days=400)
    fresh = datetime.now(timezone.utc) - timedelta(days=10)
    preset = await seed_preset(
        db_session, user_a["user"]["id"], "Gemeldet", status="withdrawn"
    )
    rep_old = PresetReport(preset_id=preset.id, reporter_user_id=None, reason="alt")
    rep_fresh = PresetReport(
        preset_id=preset.id, reporter_user_id=UUID(user_a["user"]["id"]), reason="frisch"
    )
    db_session.add_all([rep_old, rep_fresh])
    await db_session.flush()
    rep_old.created_at = old
    rep_fresh.created_at = fresh
    await db_session.flush()

    result = await prune_retention(db_session)

    assert result.reports_deleted >= 1
    remaining_rep = {
        r.id for r in (await db_session.execute(select(PresetReport))).scalars().all()
    }
    assert rep_old.id not in remaining_rep
    assert rep_fresh.id in remaining_rep


async def test_janitor_skript_isoliert_fehlerhafte_schritte(monkeypatch, capsys):
    """L16: ein crashender Schritt bricht den Lauf nicht ab — die uebrigen
    Schritte laufen, der Fehler steht in der JSON-Statistik."""
    import json

    from scripts import janitor as janitor_script

    called: list[str] = []

    async def _boom(*_a, **_kw):
        raise RuntimeError("kaputt")

    def _ok(name: str):
        async def _step(*_a, **_kw):
            called.append(name)
            return None

        return _step

    steps = [
        ("retention", _boom),
        ("keycloak", _ok("keycloak")),
    ]
    monkeypatch.setattr(janitor_script, "_steps", lambda: steps)

    class _Session:
        async def __aenter__(self):
            return self

        async def __aexit__(self, *_a):
            return None

        async def rollback(self):
            return None

    monkeypatch.setattr(janitor_script, "AsyncSessionLocal", lambda: _Session())
    rc = await janitor_script._run()
    out = json.loads(capsys.readouterr().out.strip().splitlines()[-1])
    assert rc == 1
    assert called == ["keycloak"]
    assert "kaputt" in out["errors"]["retention"]


def test_janitor_skript_hat_nur_retention_und_keycloak():
    from scripts import janitor as janitor_script

    assert [name for name, _ in janitor_script._steps()] == ["retention", "keycloak"]
