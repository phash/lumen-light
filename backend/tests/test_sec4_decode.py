"""Security-Audit 2026-11, Runde 4 (decode4): killpg-Reihenfolge.

killpg(pid) ist nur sicher, solange der Gruppenleader noch nicht geerntet
ist (Zombie haelt PID und PGID fest). Nach dem Reap kann die PID neu
vergeben sein -> SIGKILL an eine fremde Prozessgruppe. Der Dekodierer
wartet daher mit waitid(WNOWAIT), killt die Gruppe und erntet erst danach.
"""
from __future__ import annotations

import os
import sys

import pytest

from app import previews
from tests.images import decode_thumbs, make_jpeg


def _record_order(monkeypatch) -> list[tuple[str, int]]:
    """Protokolliert killpg- und Reap-Aufrufe (waitpid mit Ergebnis-PID)."""
    events: list[tuple[str, int]] = []
    real_killpg = os.killpg
    real_waitpid = os.waitpid

    def killpg(pgid: int, sig: int) -> None:
        events.append(("killpg", pgid))
        real_killpg(pgid, sig)

    def waitpid(pid: int, options: int) -> tuple[int, int]:
        res = real_waitpid(pid, options)
        if res[0] != 0:
            events.append(("reap", res[0]))
        return res

    monkeypatch.setattr(os, "killpg", killpg)
    monkeypatch.setattr(os, "waitpid", waitpid)
    return events


def _assert_killpg_before_reap(events: list[tuple[str, int]]) -> None:
    kills = [i for i, (kind, _) in enumerate(events) if kind == "killpg"]
    reaps = [i for i, (kind, _) in enumerate(events) if kind == "reap"]
    assert kills, f"killpg fehlt: {events}"
    assert reaps, f"Reap fehlt: {events}"
    # Kein killpg nach dem Reap derselben PID.
    for i in kills:
        pid = events[i][1]
        assert all(j > i for j in reaps if events[j][1] == pid), events


def test_killpg_vor_dem_reap_bei_normalem_exit(monkeypatch):
    fake = [
        sys.executable,
        "-c",
        "import sys; sys.stdin.buffer.read();"
        "sys.stderr.write('nein'); sys.exit(3)",
    ]
    monkeypatch.setattr(previews, "_worker_command", lambda: fake)
    events = _record_order(monkeypatch)
    with pytest.raises(previews.PreviewError, match="nein"):
        previews.render_preview(make_jpeg(16, 16))
    _assert_killpg_before_reap(events)


def test_killpg_vor_dem_reap_bei_erfolg(monkeypatch):
    events = _record_order(monkeypatch)
    small, large = decode_thumbs(make_jpeg(32, 24))
    assert small[:3] == large[:3] == b"\xff\xd8\xff"
    _assert_killpg_before_reap(events)


def test_killpg_vor_dem_reap_bei_zeitueberschreitung(monkeypatch):
    fake = [sys.executable, "-c", "import time; time.sleep(30)"]
    monkeypatch.setattr(previews, "_worker_command", lambda: fake)
    monkeypatch.setattr(previews, "DECODE_TIMEOUT_SECONDS", 1.0)
    events = _record_order(monkeypatch)
    with pytest.raises(previews.PreviewError, match="zu lange"):
        previews.render_preview(make_jpeg(16, 16))
    _assert_killpg_before_reap(events)


def test_signal_exit_kommt_aus_dem_spaeten_reap(monkeypatch):
    fake = [
        sys.executable,
        "-c",
        "import os, signal, sys; sys.stdin.buffer.read();"
        "os.kill(os.getpid(), signal.SIGSEGV)",
    ]
    monkeypatch.setattr(previews, "_worker_command", lambda: fake)
    with pytest.raises(previews.PreviewError, match="Signal 11"):
        previews.render_preview(make_jpeg(16, 16))
