"""DSGVO-Endpoints: DELETE /me + GET /me/export."""
from tests.seed import seed_preset


async def test_delete_me_loescht_presets(client, user_a, db_session):
    from sqlalchemy import select

    from app.models import Preset

    await seed_preset(db_session, user_a["user"]["id"], "Weg")
    r = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r.status_code == 204, r.text
    db_session.expire_all()
    rows = (
        await db_session.execute(
            select(Preset).where(Preset.user_id == user_a["user"]["id"])
        )
    ).all()
    assert rows == []


async def test_alter_token_belebt_geloeschten_account_nicht_wieder(
    client, user_a,
):
    """Nach DELETE /me darf ein noch gueltiger (vor der Loeschung
    ausgestellter) Token den Account NICHT per JIT-Provisioning neu anlegen
    (Grabstein: iat <= deleted_at -> 401)."""
    r1 = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r1.status_code == 204

    me_again = await client.get("/api/v1/auth/me", headers=user_a["headers"])
    assert me_again.status_code == 401, me_again.text


async def test_nach_loeschung_neu_ausgestellter_token_darf_provisionieren(
    client, user_a, db_session,
):
    """Ein NACH der Loeschung ausgestellter Token (erneuter Login, falls der
    KC-Account noch existiert) provisioniert einen frischen Account."""
    from datetime import timedelta

    from sqlalchemy import update

    from app.models import AccountTombstone

    r1 = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r1.status_code == 204
    # Loeschung "in die Vergangenheit" verschieben statt auf einen neuen
    # Token (iat-Sekundenaufloesung) zu warten.
    await db_session.execute(
        update(AccountTombstone).values(
            deleted_at=AccountTombstone.deleted_at - timedelta(hours=1)
        )
    )
    await db_session.commit()

    me_again = await client.get("/api/v1/auth/me", headers=user_a["headers"])
    assert me_again.status_code == 200, me_again.text
    assert me_again.json()["id"] != user_a["user"]["id"]
    assert me_again.json()["email"] == user_a["user"]["email"]


async def test_gesperrter_user_bleibt_nach_selbstloeschung_gesperrt(
    client, user_a, db_session,
):
    """Ban-Umgehung: ein gesperrter User loescht sich selbst und loggt sich
    neu ein -> der neu provisionierte Account muss wieder gesperrt sein."""
    from datetime import timedelta
    from uuid import UUID

    from sqlalchemy import select, update

    from app.models import AccountTombstone, User

    await db_session.execute(
        update(User)
        .where(User.id == UUID(user_a["user"]["id"]))
        .values(is_disabled=True)
    )
    await db_session.commit()

    r1 = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r1.status_code == 204
    await db_session.execute(
        update(AccountTombstone).values(
            deleted_at=AccountTombstone.deleted_at - timedelta(hours=1)
        )
    )
    await db_session.commit()

    me_again = await client.get("/api/v1/auth/me", headers=user_a["headers"])
    assert me_again.status_code == 403, me_again.text
    db_session.expire_all()
    revived = (
        await db_session.execute(
            select(User).where(User.email == user_a["user"]["email"])
        )
    ).scalar_one()
    assert revived.is_disabled is True


async def _disable(db_session, user_id: str) -> None:
    from sqlalchemy import update

    from app.models import User

    await db_session.execute(
        update(User).where(User.id == user_id).values(is_disabled=True)
    )
    await db_session.commit()


async def test_gesperrter_user_darf_exportieren(client, user_a, db_session):
    await _disable(db_session, user_a["user"]["id"])
    assert (
        await client.get("/api/v1/auth/me", headers=user_a["headers"])
    ).status_code == 403
    r = await client.get("/api/v1/auth/me/export", headers=user_a["headers"])
    assert r.status_code == 200, r.text


async def test_gesperrter_user_darf_account_loeschen(client, user_a, db_session):
    await _disable(db_session, user_a["user"]["id"])
    r = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r.status_code == 204, r.text


async def test_export_me_enthaelt_presets_und_meldungen_ohne_bilder(
    client, user_a, user_b, db_session, monkeypatch
):
    from app.config import settings

    monkeypatch.setattr(settings, "report_min_account_age_hours", 0)
    await seed_preset(db_session, user_a["user"]["id"], "Export-Preset")
    hidden = await seed_preset(db_session, user_a["user"]["id"], "Versteckt", status="hidden")
    b_pub = await seed_preset(db_session, user_b["user"]["id"], "Fremd")
    rep = await client.post(
        f"/api/v1/marketplace/presets/{b_pub.id}/report",
        headers=user_a["headers"],
        json={"reason": "Export-Meldung"},
    )
    assert rep.status_code == 204, rep.text

    r = await client.get("/api/v1/auth/me/export", headers=user_a["headers"])
    assert r.status_code == 200, r.text
    body = r.json()
    assert "images" not in body and "feedbacks" not in body
    by_name = {p["name"]: p for p in body["presets"]}
    assert set(by_name) == {"Export-Preset", "Versteckt"}
    assert by_name["Versteckt"]["status"] == "hidden"
    assert by_name["Versteckt"]["id"] == str(hidden.id)
    assert by_name["Export-Preset"]["body"]["adjustments"] == {"exposure": 0.0}
    assert by_name["Export-Preset"]["schemaVersion"] == 1
    assert [x["reason"] for x in body["submittedReports"]] == ["Export-Meldung"]
