"""DELETE /me: vollstaendige DB-Bereinigung und Anonymisierung (N9: ohne
Bilder, Edits, Feedback und Storage-Purge)."""
from __future__ import annotations

import hashlib
from datetime import date
from uuid import UUID

import pytest
from sqlalchemy import select

from app.models import Preset, PresetDownload, PresetPreview, PresetReport
from tests.seed import seed_preset


async def test_delete_me_entfernt_alle_rows_und_anonymisiert(
    client, user_a, user_b, db_session, monkeypatch
):
    from app.config import settings

    monkeypatch.setattr(settings, "report_min_account_age_hours", 0)
    uid = UUID(user_a["user"]["id"])

    pub = await seed_preset(db_session, uid, "Oeffentlich-A", with_preview=True)
    pub_id = pub.id
    db_session.add(
        PresetDownload(
            preset_id=pub_id, client_hash=hashlib.sha256(b"ip").digest(), day=date.today()
        )
    )
    await db_session.commit()
    b_pub = await seed_preset(db_session, user_b["user"]["id"], "Oeffentlich-B")
    b_pub_id = b_pub.id
    rep = await client.post(
        f"/api/v1/marketplace/presets/{b_pub_id}/report",
        headers=user_a["headers"],
        json={"reason": "Bleibt anonym erhalten"},
    )
    assert rep.status_code == 204, rep.text

    r = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r.status_code == 204, r.text

    db_session.expire_all()
    assert (await db_session.execute(select(Preset).where(Preset.user_id == uid))).first() is None
    assert (
        await db_session.execute(select(PresetPreview).where(PresetPreview.preset_id == pub_id))
    ).first() is None
    assert (
        await db_session.execute(select(PresetDownload).where(PresetDownload.preset_id == pub_id))
    ).first() is None
    reports = (
        await db_session.execute(
            select(PresetReport).where(PresetReport.preset_id == b_pub_id)
        )
    ).scalars().all()
    assert len(reports) == 1 and reports[0].reporter_user_id is None

    gone = await client.get(f"/api/v1/marketplace/presets/{pub_id}")
    assert gone.status_code == 404
    listing = await client.get("/api/v1/marketplace/presets")
    assert str(pub_id) not in [i["id"] for i in listing.json()["items"]]


async def test_db_fehler_beim_loeschen_laesst_daten_unberuehrt(
    client, user_a, db_session, monkeypatch
):
    """Scheitert der Commit, bleibt alles stehen (eine Transaktion)."""
    pub = await seed_preset(db_session, user_a["user"]["id"], "Bleibt")
    pub_id = pub.id

    async def _boom() -> None:
        raise RuntimeError("DB down")

    real_commit = db_session.commit
    monkeypatch.setattr(db_session, "commit", _boom)
    with pytest.raises(RuntimeError):
        await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    monkeypatch.setattr(db_session, "commit", real_commit)
    await db_session.rollback()
    assert (
        await db_session.execute(select(Preset).where(Preset.id == pub_id))
    ).scalar_one_or_none() is not None
