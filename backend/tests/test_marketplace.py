"""Tests fuer den Preset-Marketplace (F1, N9: status statt visibility,
Presets per ORM angelegt; Apply/Fork gibt es nicht mehr)."""
import base64
from datetime import datetime, timedelta, timezone

from sqlalchemy import select, update

from app.models import Preset, User
from tests.seed import seed_preset


def _allow_fresh_reporters(monkeypatch) -> None:
    """Mindest-Account-Alter fuer Reports abschalten — die Test-User sind
    frisch angelegt. Der Alters-Gate selbst wird separat getestet."""
    from app.config import settings

    monkeypatch.setattr(settings, "report_min_account_age_hours", 0)


async def _age_account(db_session, user_id: str, hours: int = 48) -> None:
    await db_session.execute(
        update(User)
        .where(User.id == user_id)
        .values(created_at=datetime.now(timezone.utc) - timedelta(hours=hours))
    )
    await db_session.commit()


# ---------- Listing ----------


async def test_marketplace_list_nur_public(client, user_a, user_b, db_session):
    await seed_preset(db_session, user_a["user"]["id"], "public-1")
    await seed_preset(db_session, user_b["user"]["id"], "public-2")
    await seed_preset(db_session, user_a["user"]["id"], "versteckt", status="hidden")
    await seed_preset(db_session, user_a["user"]["id"], "weg", status="withdrawn")

    r = await client.get("/api/v1/marketplace/presets")
    assert r.status_code == 200
    names = {i["name"] for i in r.json()["items"]}
    assert names == {"public-1", "public-2"}


async def test_marketplace_list_filters_by_genre(client, user_a, db_session):
    await seed_preset(db_session, user_a["user"]["id"], "port", genre="portrait")
    await seed_preset(db_session, user_a["user"]["id"], "land", genre="landscape")
    r = await client.get("/api/v1/marketplace/presets?genre=portrait")
    assert r.status_code == 200
    assert [i["name"] for i in r.json()["items"]] == ["port"]


async def test_marketplace_list_filters_by_q(client, user_a, db_session):
    await seed_preset(db_session, user_a["user"]["id"], "warm-look")
    await seed_preset(db_session, user_a["user"]["id"], "cool-tone")
    r = await client.get("/api/v1/marketplace/presets?q=warm")
    assert r.status_code == 200
    assert [i["name"] for i in r.json()["items"]] == ["warm-look"]


async def test_sort_popular_nach_downloads(client, user_a, db_session):
    now = datetime.now(timezone.utc)
    alt = await seed_preset(
        db_session, user_a["user"]["id"], "beliebt", published_at=now - timedelta(days=2)
    )
    await seed_preset(db_session, user_a["user"]["id"], "neu", published_at=now)
    alt.download_count = 5
    await db_session.commit()
    r = await client.get("/api/v1/marketplace/presets?sort=popular")
    assert [i["name"] for i in r.json()["items"]] == ["beliebt", "neu"]
    r2 = await client.get("/api/v1/marketplace/presets")
    assert [i["name"] for i in r2.json()["items"]] == ["neu", "beliebt"]


async def test_marketplace_invalid_cursor_returns_422(client):
    r = await client.get("/api/v1/marketplace/presets?cursor=not-a-cursor")
    assert r.status_code == 422


async def test_marketplace_negative_cursor_returns_422(client):
    cursor = base64.urlsafe_b64encode(b"-1").decode()
    r = await client.get(f"/api/v1/marketplace/presets?cursor={cursor}")
    assert r.status_code == 422


async def test_marketplace_huge_cursor_returns_422(client):
    cursor = base64.urlsafe_b64encode(b"99999999").decode()
    r = await client.get(f"/api/v1/marketplace/presets?cursor={cursor}")
    assert r.status_code == 422


async def test_marketplace_limit_obergrenze(client):
    r = await client.get("/api/v1/marketplace/presets?limit=1000")
    assert r.status_code == 422


async def test_suche_escaped_like_wildcards(client, user_a, db_session):
    await seed_preset(db_session, user_a["user"]["id"], "Normaler Look")
    await seed_preset(db_session, user_a["user"]["id"], "100% Kontrast")
    r = await client.get("/api/v1/marketplace/presets?q=%25")
    assert [i["name"] for i in r.json()["items"]] == ["100% Kontrast"]
    r2 = await client.get("/api/v1/marketplace/presets?q=_")
    assert r2.json()["items"] == []


# ---------- Detail ----------


async def test_marketplace_detail_public_without_auth(client, user_a, db_session):
    preset = await seed_preset(db_session, user_a["user"]["id"], "detail-pub")
    r = await client.get(f"/api/v1/marketplace/presets/{preset.id}")
    assert r.status_code == 200, r.text
    body = r.json()
    assert body["name"] == "detail-pub"
    assert "body" not in body and "adjustments" not in body


async def test_marketplace_detail_hidden_404(client, user_a, db_session):
    preset = await seed_preset(db_session, user_a["user"]["id"], "hidden", status="hidden")
    r = await client.get(f"/api/v1/marketplace/presets/{preset.id}")
    assert r.status_code == 404


async def test_apply_und_fork_gibt_es_nicht_mehr(client, user_a, db_session):
    preset = await seed_preset(db_session, user_a["user"]["id"], "alt")
    for path in ("apply", "fork"):
        r = await client.post(
            f"/api/v1/marketplace/presets/{preset.id}/{path}", headers=user_a["headers"]
        )
        assert r.status_code in (404, 405), (path, r.status_code)


async def test_presets_gesperrter_user_verschwinden_aus_marketplace(
    client, user_a, db_session
):
    preset = await seed_preset(db_session, user_a["user"]["id"], "gesperrt-pub")
    await db_session.execute(
        update(User).where(User.id == user_a["user"]["id"]).values(is_disabled=True)
    )
    await db_session.commit()

    listing = await client.get("/api/v1/marketplace/presets")
    assert str(preset.id) not in [i["id"] for i in listing.json()["items"]]
    detail = await client.get(f"/api/v1/marketplace/presets/{preset.id}")
    assert detail.status_code == 404


# ---------- Report + Auto-Hide ----------


async def test_marketplace_report_increments_count(client, user_a, user_b, db_session):
    await _age_account(db_session, user_b["user"]["id"])
    preset = await seed_preset(db_session, user_a["user"]["id"], "report-me")
    pid = preset.id
    r = await client.post(
        f"/api/v1/marketplace/presets/{pid}/report",
        headers=user_b["headers"],
        json={"reason": "Spam"},
    )
    assert r.status_code == 204
    db_session.expire_all()
    row = (await db_session.execute(select(Preset).where(Preset.id == pid))).scalar_one()
    assert row.report_count == 1


async def test_marketplace_auto_hides_after_three_reports(
    client, user_a, user_b, user_c, make_keycloak_user, monkeypatch, db_session
):
    _allow_fresh_reporters(monkeypatch)
    preset = await seed_preset(db_session, user_a["user"]["id"], "hide-me")
    pid = preset.id
    for headers in (
        user_b["headers"],
        user_c["headers"],
        make_keycloak_user("dora@example.com")["headers"],
    ):
        r = await client.post(
            f"/api/v1/marketplace/presets/{pid}/report",
            headers=headers,
            json={"reason": "Spam"},
        )
        assert r.status_code == 204
    detail = await client.get(f"/api/v1/marketplace/presets/{pid}")
    assert detail.status_code == 404
    db_session.expire_all()
    row = (await db_session.execute(select(Preset).where(Preset.id == pid))).scalar_one()
    assert row.status == "hidden"


async def test_marketplace_report_404_fuer_nicht_oeffentliches_preset(
    client, user_a, user_b, db_session, monkeypatch
):
    _allow_fresh_reporters(monkeypatch)
    for status in ("hidden", "withdrawn"):
        preset = await seed_preset(
            db_session, user_a["user"]["id"], f"nicht-{status}", status=status
        )
        r = await client.post(
            f"/api/v1/marketplace/presets/{preset.id}/report",
            headers=user_b["headers"],
            json={"reason": "Spam"},
        )
        assert r.status_code == 404, status


async def test_marketplace_double_report_returns_409(client, user_a, user_b, db_session):
    await _age_account(db_session, user_b["user"]["id"])
    preset = await seed_preset(db_session, user_a["user"]["id"], "dup-report")
    r1 = await client.post(
        f"/api/v1/marketplace/presets/{preset.id}/report",
        headers=user_b["headers"],
        json={"reason": "Spam"},
    )
    assert r1.status_code == 204
    r2 = await client.post(
        f"/api/v1/marketplace/presets/{preset.id}/report",
        headers=user_b["headers"],
        json={"reason": "Nochmal"},
    )
    assert r2.status_code == 409


async def test_report_von_zu_neuem_account_wird_abgelehnt(client, user_a, user_b, db_session):
    preset = await seed_preset(db_session, user_a["user"]["id"], "neu-report")
    r = await client.post(
        f"/api/v1/marketplace/presets/{preset.id}/report",
        headers=user_b["headers"],
        json={"reason": "Spam"},
    )
    assert r.status_code == 403, r.text


async def test_report_auf_eigenes_preset_wird_ignoriert(client, user_a, db_session):
    await _age_account(db_session, user_a["user"]["id"])
    preset = await seed_preset(db_session, user_a["user"]["id"], "selbst")
    pid = preset.id
    r = await client.post(
        f"/api/v1/marketplace/presets/{pid}/report",
        headers=user_a["headers"],
        json={"reason": "Spam"},
    )
    assert r.status_code == 204
    db_session.expire_all()
    row = (await db_session.execute(select(Preset).where(Preset.id == pid))).scalar_one()
    assert row.report_count == 0


# ---------- Profil + published-presets ----------


async def test_get_and_patch_profile(client, user_a):
    r0 = await client.get("/api/v1/auth/me/profile", headers=user_a["headers"])
    assert r0.status_code == 200
    assert r0.json()["handle"] is None

    r1 = await client.patch(
        "/api/v1/auth/me/profile",
        headers=user_a["headers"],
        json={"handle": "anna", "bio": "Photographer"},
    )
    assert r1.status_code == 200
    assert r1.json()["handle"] == "anna"
    assert r1.json()["bio"] == "Photographer"


async def test_patch_profile_handle_collision_returns_409(client, user_a, user_b):
    await client.patch(
        "/api/v1/auth/me/profile", headers=user_a["headers"], json={"handle": "shared"}
    )
    r = await client.patch(
        "/api/v1/auth/me/profile", headers=user_b["headers"], json={"handle": "shared"}
    )
    assert r.status_code == 409


async def test_patch_profile_invalid_handle_returns_422(client, user_a):
    r = await client.patch(
        "/api/v1/auth/me/profile",
        headers=user_a["headers"],
        json={"handle": "Anna Schmidt"},  # Leerzeichen + Grossbuchstaben
    )
    assert r.status_code == 422


async def test_published_presets_public_und_hidden(client, user_a, db_session):
    uid = user_a["user"]["id"]
    await seed_preset(db_session, uid, "pub-1")
    await seed_preset(db_session, uid, "versteckt-1", status="hidden")
    await seed_preset(db_session, uid, "weg-1", status="withdrawn")
    r = await client.get("/api/v1/auth/me/published-presets", headers=user_a["headers"])
    assert r.status_code == 200
    assert {p["name"] for p in r.json()} == {"pub-1", "versteckt-1"}
