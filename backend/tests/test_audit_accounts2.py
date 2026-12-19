"""Sicherheits-Audit 2026-11-28, Runde 2, Gruppe Konten: Profil-Aenderung
bei Publish-Sperre und aufgegebene KC-Loeschung (eigener 403-Hinweis)."""
from __future__ import annotations

from datetime import datetime, timedelta, timezone
from uuid import UUID

from sqlalchemy import update

from app import janitor, keycloak_admin
from app.models import AccountTombstone, KeycloakDeletion, User

# ---------- PATCH /me/profile bei Publish-Sperre ----------


async def _sperre_setzen(db_session, user_id: str) -> None:
    await db_session.execute(
        update(User)
        .where(User.id == UUID(user_id))
        .values(publish_blocked_until=datetime.now(timezone.utc) + timedelta(days=30))
    )
    await db_session.commit()


async def test_profil_aenderung_waehrend_publish_sperre_ist_verboten(
    client, user_a, db_session
):
    ok = await client.patch(
        "/api/v1/auth/me/profile",
        headers=user_a["headers"],
        json={"handle": "alt-handle", "bio": "Alte Bio"},
    )
    assert ok.status_code == 200, ok.text
    await _sperre_setzen(db_session, user_a["user"]["id"])

    r = await client.patch(
        "/api/v1/auth/me/profile",
        headers=user_a["headers"],
        json={"handle": "neuer-handle"},
    )
    assert r.status_code == 403, r.text
    assert "Profil" in r.json()["detail"]
    # Final-Review N9 (web#4): seit N9 heisst "zurueckgezogen" freiwillig.
    assert "wegen Meldungen ausgeblendet" in r.json()["detail"]
    assert "zurückgezogen" not in r.json()["detail"]

    r = await client.patch(
        "/api/v1/auth/me/profile", headers=user_a["headers"], json={"bio": "Spam-Link"}
    )
    assert r.status_code == 403, r.text

    profile = (await client.get("/api/v1/auth/me/profile", headers=user_a["headers"])).json()
    assert profile["handle"] == "alt-handle"
    assert profile["bio"] == "Alte Bio"


async def test_profil_leeren_und_unveraendert_speichern_bleibt_bei_sperre_erlaubt(
    client, user_a, db_session
):
    ok = await client.patch(
        "/api/v1/auth/me/profile",
        headers=user_a["headers"],
        json={"handle": "alt-handle", "bio": "Alte Bio"},
    )
    assert ok.status_code == 200, ok.text
    await _sperre_setzen(db_session, user_a["user"]["id"])

    # Unveraendert mitgeschickt (Frontend sendet immer beide Felder): ok.
    same = await client.patch(
        "/api/v1/auth/me/profile",
        headers=user_a["headers"],
        json={"handle": "alt-handle", "bio": None},
    )
    assert same.status_code == 200, same.text
    assert same.json()["bio"] is None

    cleared = await client.patch(
        "/api/v1/auth/me/profile", headers=user_a["headers"], json={"handle": None}
    )
    assert cleared.status_code == 200, cleared.text
    assert cleared.json()["handle"] is None


async def test_profil_aenderung_ohne_sperre_bleibt_erlaubt(client, user_a):
    r = await client.patch(
        "/api/v1/auth/me/profile", headers=user_a["headers"], json={"handle": "frei-handle"}
    )
    assert r.status_code == 200, r.text
    assert r.json()["handle"] == "frei-handle"


# ---------- Aufgegebene KC-Loeschung ----------


async def test_aufgegebene_kc_loeschung_verweist_auf_den_support(
    client, user_a, db_session, monkeypatch
):
    from app.routers import auth as auth_router

    sub = user_a["keycloak_sub"]
    monkeypatch.setattr(keycloak_admin, "is_configured", lambda: True)
    monkeypatch.setattr(auth_router, "kc_attempt_delete", lambda _sub: "503 KC down")
    r = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r.status_code == 204, r.text

    # Grabstein zurueckdatieren (= Token nach der Loeschung) und Retry aufgeben.
    await db_session.execute(
        update(AccountTombstone).values(
            deleted_at=AccountTombstone.deleted_at - timedelta(hours=1)
        )
    )
    await db_session.execute(
        update(KeycloakDeletion)
        .where(KeycloakDeletion.keycloak_sub == sub)
        .values(attempts=janitor.KEYCLOAK_DELETE_MAX_ATTEMPTS)
    )
    await db_session.commit()

    relogin = await client.get("/api/v1/auth/me", headers=user_a["headers"])
    assert relogin.status_code == 403, relogin.text
    detail = relogin.json()["detail"]
    assert "Support" in detail
    assert "später erneut" not in detail


async def test_laufende_kc_loeschung_behaelt_den_warte_hinweis(
    client, user_a, db_session, monkeypatch
):
    from app.routers import auth as auth_router

    monkeypatch.setattr(keycloak_admin, "is_configured", lambda: True)
    monkeypatch.setattr(auth_router, "kc_attempt_delete", lambda _sub: "503 KC down")
    assert (await client.delete("/api/v1/auth/me", headers=user_a["headers"])).status_code == 204
    await db_session.execute(
        update(AccountTombstone).values(
            deleted_at=AccountTombstone.deleted_at - timedelta(hours=1)
        )
    )
    await db_session.commit()

    relogin = await client.get("/api/v1/auth/me", headers=user_a["headers"])
    assert relogin.status_code == 403, relogin.text
    assert "später erneut" in relogin.json()["detail"]


# ---------- Final-Review N9: Handle-Regel im Fehlerformat der App ----------


async def test_ungueltiger_handle_liefert_code_invalid_handle(client, user_a):
    for handle in ("jo", "Manuel", "max mueller", "m\u00fcller", "a" * 41):
        r = await client.patch(
            "/api/v1/auth/me/profile", headers=user_a["headers"], json={"handle": handle}
        )
        assert r.status_code == 422, r.text
        detail = r.json()["detail"]
        assert detail["code"] == "invalid_handle", r.text
        assert "3–40 Zeichen" in detail["message"]


async def test_zu_lange_bio_liefert_code_invalid_bio(client, user_a):
    r = await client.patch(
        "/api/v1/auth/me/profile", headers=user_a["headers"], json={"bio": "x" * 281}
    )
    assert r.status_code == 422, r.text
    assert r.json()["detail"]["code"] == "invalid_bio"


async def test_andere_routen_behalten_validierungsliste(client, user_a):
    r = await client.post(
        "/api/v1/marketplace/presets/00000000-0000-4000-8000-000000000000/report",
        headers=user_a["headers"],
        json={"reason": ""},
    )
    assert r.status_code == 422, r.text
    assert isinstance(r.json()["detail"], list)
