"""N9: Melden, Auto-Hide, Zurueckziehen aus hidden, Admin-Freigabe auf
status, Konto (published-presets, Export, Loeschen) und Admin-Stats."""
from __future__ import annotations

import hashlib
import secrets
from datetime import datetime, timedelta, timezone
from uuid import UUID

import pytest
from sqlalchemy import func, select, update

from app.config import settings
from app.models import Preset, PresetDownload, PresetPreview, PresetReport, User
from tests.seed import seed_preset
from tests.test_marketplace_publish import _files

URL = "/api/v1/marketplace/presets"


@pytest.fixture
def reporters(user_b, user_c, make_keycloak_user, monkeypatch) -> list[dict]:
    monkeypatch.setattr(settings, "report_min_account_age_hours", 0)
    dora = make_keycloak_user(f"dora-{secrets.token_hex(4)}@example.com")
    return [user_b["headers"], user_c["headers"], dora["headers"]]


async def _report_all(client, pid, reporters) -> None:
    for headers in reporters:
        r = await client.post(f"{URL}/{pid}/report", headers=headers, json={"reason": "Spam"})
        assert r.status_code == 204, r.text


async def _preset(db_session, pid) -> Preset:
    db_session.expire_all()
    return (await db_session.execute(select(Preset).where(Preset.id == pid))).scalar_one()


async def _user(db_session, info) -> User:
    db_session.expire_all()
    return (
        await db_session.execute(select(User).where(User.id == UUID(info["user"]["id"])))
    ).scalar_one()


async def test_auto_hide_bei_3_meldungen_hidden(client, user_a, reporters, db_session):
    p = await seed_preset(db_session, user_a["user"]["id"], "Melde-mich")
    await _report_all(client, p.id, reporters[:2])
    assert (await _preset(db_session, p.id)).status == "public"
    await _report_all(client, p.id, reporters[2:])
    row = await _preset(db_session, p.id)
    assert row.status == "hidden" and row.report_count == 3
    assert (await client.get(f"{URL}/{p.id}")).status_code == 404
    owner = await _user(db_session, user_a)
    assert owner.publish_blocked_until is not None
    assert owner.publish_blocked_until > datetime.now(timezone.utc)


async def test_report_limit_zaehlt_ueber_presets_je_konto(
    client, user_a, user_b, db_session, monkeypatch
):
    from app.rate_limit import limiter

    monkeypatch.setattr(settings, "report_min_account_age_hours", 0)
    ids = [(await seed_preset(db_session, user_a["user"]["id"], f"L{i}")).id for i in range(6)]
    monkeypatch.setattr(limiter, "enabled", True)
    limiter.reset()
    try:
        codes = [
            (
                await client.post(
                    f"{URL}/{pid}/report", headers=user_b["headers"], json={"reason": "x"}
                )
            ).status_code
            for pid in ids
        ]
        assert codes[:5] == [204] * 5
        assert codes[5] == 429
    finally:
        limiter.reset()


async def test_withdraw_hidden_setzt_sperre(client, user_a, reporters, db_session):
    pid = (await seed_preset(db_session, user_a["user"]["id"], "Versteckt-weg")).id
    await _report_all(client, pid, reporters)
    blocked = (await _user(db_session, user_a)).publish_blocked_until
    assert blocked is not None

    r = await client.delete(f"{URL}/{pid}", headers=user_a["headers"])
    assert r.status_code == 204
    assert (await _preset(db_session, pid)).status == "withdrawn"
    owner = await _user(db_session, user_a)
    assert owner.publish_block_floor == blocked
    assert owner.publish_blocked_until == blocked
    # Zurueckziehen umgeht die Sperre nicht (Handle direkt setzen: PATCH
    # /me/profile ist waehrend der Sperre fuer neue Texte zu).
    await db_session.execute(
        update(User).where(User.id == owner.id).values(handle=f"h{secrets.token_hex(3)}")
    )
    await db_session.commit()
    pub = await client.post(URL, headers=user_a["headers"], files=_files())
    assert pub.status_code == 403
    assert pub.json()["detail"]["code"] == "publish_blocked"


async def test_withdraw_public_setzt_keine_sperre(client, user_a, db_session):
    p = await seed_preset(db_session, user_a["user"]["id"], "Einfach-weg")
    r = await client.delete(f"{URL}/{p.id}", headers=user_a["headers"])
    assert r.status_code == 204
    owner = await _user(db_session, user_a)
    assert owner.publish_blocked_until is None and owner.publish_block_floor is None


async def test_withdraw_endgueltig_admin_kann_nicht_freigeben(
    client, admin_user, user_a, reporters, db_session
):
    p = await seed_preset(db_session, user_a["user"]["id"], "Endgueltig")
    await _report_all(client, p.id, reporters)
    assert (await client.delete(f"{URL}/{p.id}", headers=user_a["headers"])).status_code == 204

    listed = await client.get("/api/v1/admin/presets/reported", headers=admin_user["headers"])
    assert listed.status_code == 200
    assert str(p.id) not in [e["id"] for e in listed.json()]

    r = await client.post(
        f"/api/v1/admin/presets/{p.id}/clear-reports", headers=admin_user["headers"]
    )
    assert r.status_code == 409
    assert r.json()["detail"]["code"] == "withdrawn"
    assert (await _preset(db_session, p.id)).status == "withdrawn"
    stats = (await client.get("/api/v1/admin/stats", headers=admin_user["headers"])).json()
    assert stats["reportOpenCount"] == 0


async def test_admin_freigeben_public(client, admin_user, user_a, reporters, db_session):
    p = await seed_preset(db_session, user_a["user"]["id"], "Zu-Unrecht")
    await _report_all(client, p.id, reporters)
    listed = await client.get("/api/v1/admin/presets/reported", headers=admin_user["headers"])
    entry = next(e for e in listed.json() if e["id"] == str(p.id))
    assert entry["status"] == "hidden" and entry["reportCount"] == 3

    r = await client.post(
        f"/api/v1/admin/presets/{p.id}/clear-reports", headers=admin_user["headers"]
    )
    assert r.status_code == 200, r.text
    assert r.json()["status"] == "public" and r.json()["reportCount"] == 0
    assert (await client.get(f"{URL}/{p.id}")).status_code == 200
    owner = await _user(db_session, user_a)
    assert owner.publish_blocked_until is None


async def test_admin_dauerhaft_verstecken_bleibt_hidden(
    client, admin_user, user_a, reporters, db_session
):
    """Ohne Freigabe bleibt hidden (kein eigener Endpunkt, wie heute)."""
    p = await seed_preset(db_session, user_a["user"]["id"], "Bleibt-weg")
    await _report_all(client, p.id, reporters)
    assert (await _preset(db_session, p.id)).status == "hidden"
    assert (await client.get(f"{URL}/{p.id}")).status_code == 404


async def test_published_presets_public_und_hidden(client, user_a, db_session):
    uid = user_a["user"]["id"]
    pub = await seed_preset(db_session, uid, "pub")
    await seed_preset(db_session, uid, "versteckt", status="hidden")
    weg = await seed_preset(db_session, uid, "weg")
    assert (await client.delete(f"{URL}/{weg.id}", headers=user_a["headers"])).status_code == 204
    r = await client.get("/api/v1/auth/me/published-presets", headers=user_a["headers"])
    assert r.status_code == 200
    by_name = {p["name"]: p for p in r.json()}
    assert set(by_name) == {"pub", "versteckt"}
    assert by_name["pub"]["id"] == str(pub.id)
    assert by_name["versteckt"]["status"] == "hidden"


async def test_export_ohne_bilder(client, user_a, db_session):
    uid = user_a["user"]["id"]
    mit = await seed_preset(db_session, uid, "Mit-Vorschau", with_preview=True)
    await seed_preset(db_session, uid, "Ohne-Vorschau")
    sha = (
        await db_session.execute(
            select(PresetPreview.sha256).where(PresetPreview.preset_id == mit.id)
        )
    ).scalar_one()
    r = await client.get("/api/v1/auth/me/export", headers=user_a["headers"])
    assert r.status_code == 200, r.text
    body = r.json()
    for key in ("images", "imageEdits", "feedbacks", "thumbnails"):
        assert key not in body
    by_name = {p["name"]: p for p in body["presets"]}
    assert by_name["Mit-Vorschau"]["previewSha256"] == bytes(sha).hex()
    assert by_name["Ohne-Vorschau"]["previewSha256"] is None
    for p in body["presets"]:
        assert "previewKey" not in p and "previewImageId" not in p


async def test_delete_me_loescht_presets_vorschauen_downloads(client, user_a, db_session):
    uid = user_a["user"]["id"]
    p = await seed_preset(db_session, uid, "Weg", with_preview=True)
    assert (await client.get(f"{URL}/{p.id}/download")).status_code == 200
    assert (
        await db_session.execute(
            select(func.count()).select_from(PresetDownload).where(PresetDownload.preset_id == p.id)
        )
    ).scalar_one() == 1

    r = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r.status_code == 204, r.text
    db_session.expire_all()
    for model, col in (
        (Preset, Preset.id),
        (PresetPreview, PresetPreview.preset_id),
        (PresetDownload, PresetDownload.preset_id),
    ):
        n = (
            await db_session.execute(select(func.count()).select_from(model).where(col == p.id))
        ).scalar_one()
        assert n == 0, model.__name__


async def test_admin_stats_downloads(client, admin_user, user_a, db_session):
    uid = user_a["user"]["id"]
    a = await seed_preset(db_session, uid, "A")
    b = await seed_preset(db_session, uid, "B")
    await seed_preset(db_session, uid, "H", status="hidden")
    await seed_preset(db_session, uid, "W", status="withdrawn")
    assert (await client.get(f"{URL}/{a.id}/download")).status_code == 200
    assert (await client.get(f"{URL}/{b.id}/download")).status_code == 200
    # Download von gestern zaehlt gesamt, nicht heute.
    yesterday = datetime.now(timezone.utc).date() - timedelta(days=1)
    db_session.add(
        PresetDownload(preset_id=a.id, client_hash=hashlib.sha256(b"x").digest(), day=yesterday)
    )
    await db_session.execute(
        update(Preset).where(Preset.id == a.id).values(download_count=Preset.download_count + 1)
    )
    await db_session.commit()

    r = await client.get("/api/v1/admin/stats", headers=admin_user["headers"])
    assert r.status_code == 200, r.text
    s = r.json()
    assert s["presetsByStatus"] == {"public": 2, "hidden": 1, "withdrawn": 1}
    assert s["presetCount"] == 3
    assert s["presetPublishedCount"] == 2
    assert s["downloadsTotal"] == 3
    assert s["downloadsToday"] == 2
    assert s["userCount"] >= 2


async def test_admin_user_zaehler_ohne_withdrawn(client, admin_user, user_a, db_session):
    uid = user_a["user"]["id"]
    await seed_preset(db_session, uid, "P")
    await seed_preset(db_session, uid, "H", status="hidden")
    await seed_preset(db_session, uid, "W", status="withdrawn")
    r = await client.get("/api/v1/admin/users", headers=admin_user["headers"])
    entry = next(u for u in r.json() if u["id"] == uid)
    assert entry["presetCount"] == 2
    assert entry["publishedPresetCount"] == 1

    patched = await client.patch(
        f"/api/v1/admin/users/{uid}", headers=admin_user["headers"], json={"isDisabled": False}
    )
    assert patched.json()["presetCount"] == 2
    assert patched.json()["publishedPresetCount"] == 1


async def test_meldungen_auf_withdrawn_nicht_offen(client, admin_user, user_a, db_session):
    p = await seed_preset(db_session, user_a["user"]["id"], "Alt", status="withdrawn")
    db_session.add(PresetReport(preset_id=p.id, reason="Spam"))
    await db_session.execute(update(Preset).where(Preset.id == p.id).values(report_count=1))
    await db_session.commit()
    stats = (await client.get("/api/v1/admin/stats", headers=admin_user["headers"])).json()
    assert stats["reportOpenCount"] == 0
