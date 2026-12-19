"""Review 2026-11 r2: Moderation — Auto-Hide setzt status 'hidden' und
sperrt den Creator, clear-reports hebt die Sperre auf (N9: status statt
visibility; Zurueckziehen folgt mit dem Publish-Endpunkt)."""
from __future__ import annotations

import secrets
from datetime import datetime, timedelta, timezone
from uuid import UUID

import pytest
from sqlalchemy import select, update

from app.config import settings
from app.models import Preset, User
from tests.seed import seed_preset


async def _user_row(db_session, info) -> User:
    db_session.expire_all()
    return (
        await db_session.execute(select(User).where(User.id == UUID(info["user"]["id"])))
    ).scalar_one()


async def _preset_row(db_session, preset_id) -> Preset:
    db_session.expire_all()
    return (
        await db_session.execute(select(Preset).where(Preset.id == preset_id))
    ).scalar_one()


async def _auto_hide(client, preset_id, reporters: list[dict]) -> None:
    for headers in reporters:
        r = await client.post(
            f"/api/v1/marketplace/presets/{preset_id}/report",
            headers=headers,
            json={"reason": "Spam"},
        )
        assert r.status_code == 204, r.text


@pytest.fixture
def reporters(user_b, user_c, make_keycloak_user, monkeypatch) -> list[dict]:
    monkeypatch.setattr(settings, "report_min_account_age_hours", 0)
    dora = make_keycloak_user(f"dora-{secrets.token_hex(4)}@example.com")
    return [user_b["headers"], user_c["headers"], dora["headers"]]


async def test_auto_hide_setzt_status_hidden_und_sperre(
    client, user_a, reporters, db_session
):
    preset = await seed_preset(db_session, user_a["user"]["id"], "Hide-Sperre")
    pid = preset.id
    before = datetime.now(timezone.utc)
    await _auto_hide(client, pid, reporters)

    row = await _preset_row(db_session, pid)
    assert row.status == "hidden"
    assert row.report_count == 3
    owner = await _user_row(db_session, user_a)
    assert owner.publish_blocked_until is not None
    assert owner.publish_blocked_until > before + timedelta(days=settings.publish_block_days - 1)
    # Versteckt -> nicht mehr im Marketplace.
    assert (await client.get(f"/api/v1/marketplace/presets/{pid}")).status_code == 404


async def test_clear_reports_hebt_sperre_auf(
    client, user_a, reporters, admin_user, db_session
):
    preset = await seed_preset(db_session, user_a["user"]["id"], "Hide-Clear")
    pid = preset.id
    await _auto_hide(client, pid, reporters)
    c = await client.post(
        f"/api/v1/admin/presets/{pid}/clear-reports", headers=admin_user["headers"]
    )
    assert c.status_code == 200, c.text
    assert c.json()["reportCount"] == 0
    assert (await _user_row(db_session, user_a)).publish_blocked_until is None


async def test_clear_reports_behaelt_sperre_bei_weiterem_versteckten_preset(
    client, user_a, admin_user, db_session
):
    uid = user_a["user"]["id"]
    first = await seed_preset(db_session, uid, "Versteckt-1", status="hidden")
    second = await seed_preset(db_session, uid, "Versteckt-2", status="hidden")
    first.report_count = 3
    second.report_count = 3
    await db_session.execute(
        update(User)
        .where(User.id == UUID(uid))
        .values(publish_blocked_until=datetime.now(timezone.utc) + timedelta(days=5))
    )
    await db_session.commit()
    c = await client.post(
        f"/api/v1/admin/presets/{first.id}/clear-reports", headers=admin_user["headers"]
    )
    assert c.status_code == 200, c.text
    assert (await _user_row(db_session, user_a)).publish_blocked_until is not None


async def test_abgelaufene_sperre_blockiert_solange_preset_versteckt_ist(
    client, user_a, reporters, db_session
):
    """Timer abgelaufen, Moderation aber offen: oeffentliche Profiltexte
    bleiben gesperrt (may_publish)."""
    preset = await seed_preset(db_session, user_a["user"]["id"], "Noch-Versteckt")
    await _auto_hide(client, preset.id, reporters)
    await db_session.execute(
        update(User)
        .where(User.id == UUID(user_a["user"]["id"]))
        .values(publish_blocked_until=datetime.now(timezone.utc) - timedelta(minutes=1))
    )
    await db_session.commit()
    r = await client.patch(
        "/api/v1/auth/me/profile", headers=user_a["headers"], json={"bio": "Neue Bio"}
    )
    assert r.status_code == 403, r.text
