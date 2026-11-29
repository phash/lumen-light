"""Janitor-Skript: Postgres-Advisory-Lock gegen Parallel-Laeufe (Security-Runde 3).

Haelt ein anderer Lauf den Lock (Cron + Probelauf, zweiter Host), endet das
Skript ohne Arbeit mit Exit 75 (EX_TEMPFAIL); deployment/janitor.sh wertet
das als "uebersprungen" (kein Alarm).
"""
from __future__ import annotations

import json

from sqlalchemy import text


def _fake_steps(monkeypatch, janitor_script, called: list[str]) -> None:
    async def _step(*_a, **_kw):
        called.append("lauf")
        return None

    monkeypatch.setattr(janitor_script, "_steps", lambda _ttl: [("pending", _step)])

    class _Session:
        async def __aenter__(self):
            return self

        async def __aexit__(self, *_a):
            return None

        async def rollback(self):
            return None

    monkeypatch.setattr(janitor_script, "AsyncSessionLocal", lambda: _Session())


async def _try_lock(conn) -> bool:
    from scripts import janitor as janitor_script

    got = (
        await conn.execute(
            text("SELECT pg_try_advisory_lock(:k)"), {"k": janitor_script.JANITOR_LOCK_KEY}
        )
    ).scalar_one()
    await conn.commit()
    return bool(got)


async def _unlock(conn) -> None:
    from scripts import janitor as janitor_script

    await conn.execute(
        text("SELECT pg_advisory_unlock(:k)"), {"k": janitor_script.JANITOR_LOCK_KEY}
    )
    await conn.commit()


async def test_janitor_ueberspringt_bei_gehaltenem_lock(engine, monkeypatch, capsys):
    from scripts import janitor as janitor_script

    called: list[str] = []
    _fake_steps(monkeypatch, janitor_script, called)
    async with engine.connect() as holder:
        assert await _try_lock(holder)
        try:
            rc = await janitor_script._run_locked(30, engine)
        finally:
            await _unlock(holder)

    assert rc == janitor_script.EX_SKIPPED == 75
    assert called == []
    out = json.loads(capsys.readouterr().out.strip().splitlines()[-1])
    assert out["skipped"] == "lock"
    assert out["errors"] == {}


async def test_janitor_laeuft_mit_freiem_lock_und_gibt_ihn_frei(engine, monkeypatch, capsys):
    from scripts import janitor as janitor_script

    called: list[str] = []
    _fake_steps(monkeypatch, janitor_script, called)

    rc = await janitor_script._run_locked(30, engine)

    assert rc == 0
    assert called == ["lauf"]
    out = json.loads(capsys.readouterr().out.strip().splitlines()[-1])
    assert "skipped" not in out
    # Lock nach dem Lauf wieder frei (session-level, sonst blockiert er den
    # naechsten Cron-Lauf bis zum Verbindungsende).
    async with engine.connect() as other:
        assert await _try_lock(other)
        await _unlock(other)


async def test_janitor_gibt_lock_auch_bei_fehler_frei(engine, monkeypatch, capsys):
    from scripts import janitor as janitor_script

    async def _run_boom(_ttl):
        raise RuntimeError("kaputt")

    monkeypatch.setattr(janitor_script, "_run", _run_boom)
    try:
        await janitor_script._run_locked(30, engine)
    except RuntimeError:
        pass
    else:  # pragma: no cover
        raise AssertionError("RuntimeError erwartet")
    async with engine.connect() as other:
        assert await _try_lock(other)
        await _unlock(other)
