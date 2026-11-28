"""Sicherheits-Audit 2026-11-28, Gruppe Konten: Re-Authentifizierung fuer
DELETE /me, routenspezifisches Rate-Limit, Pagination-Grenzen (GET /presets,
Admin-Listen) und B-7 (KC-Loesch-Retry vs. erneut angemeldetes Konto)."""
from __future__ import annotations

import secrets
import time
from datetime import timedelta
from uuid import UUID

import jwt
from sqlalchemy import select, update

from app import janitor, keycloak_admin
from app.models import AccountTombstone, Feedback, KeycloakDeletion, User
from app.rate_limit import limiter
from tests.test_review_auth import KID, _claims, rsa_key  # noqa: F401 — Fixture


def _bearer(key, **claims) -> dict[str, str]:
    token = jwt.encode(_claims(**claims), key, algorithm="RS256", headers={"kid": KID})
    return {"Authorization": f"Bearer {token}"}


def _fresh_sub() -> str:
    return f"00000000-0000-0000-0000-{secrets.token_hex(6)}"


# ---------- DELETE /me: Re-Authentifizierung (auth_time) ----------


async def test_delete_me_mit_alter_anmeldung_verlangt_reauth(client, rsa_key, db_session):
    sub = _fresh_sub()
    headers = _bearer(rsa_key, sub=sub, auth_time=int(time.time()) - 600)
    assert (await client.get("/api/v1/auth/me", headers=headers)).status_code == 200

    r = await client.delete("/api/v1/auth/me", headers=headers)
    assert r.status_code == 401, r.text
    body = r.json()
    assert body["code"] == "reauth_required"
    assert "erneut an" in body["detail"]
    assert "insufficient_user_authentication" in r.headers["www-authenticate"]
    # Nichts geloescht: User besteht weiter.
    db_session.expire_all()
    still = (
        await db_session.execute(select(User).where(User.keycloak_sub == sub))
    ).scalar_one_or_none()
    assert still is not None


async def test_delete_me_ohne_auth_time_verlangt_reauth(client, rsa_key):
    headers = _bearer(rsa_key, sub=_fresh_sub())
    r = await client.delete("/api/v1/auth/me", headers=headers)
    assert r.status_code == 401, r.text
    assert r.json()["code"] == "reauth_required"


async def test_delete_me_mit_auth_time_in_der_zukunft_verlangt_reauth(client, rsa_key):
    headers = _bearer(rsa_key, sub=_fresh_sub(), auth_time=int(time.time()) + 3600)
    r = await client.delete("/api/v1/auth/me", headers=headers)
    assert r.status_code == 401, r.text
    assert r.json()["code"] == "reauth_required"


async def test_delete_me_mit_frischer_anmeldung_loescht(client, rsa_key, db_session):
    sub = _fresh_sub()
    headers = _bearer(rsa_key, sub=sub, auth_time=int(time.time()) - 30)
    r = await client.delete("/api/v1/auth/me", headers=headers)
    assert r.status_code == 204, r.text
    db_session.expire_all()
    gone = (
        await db_session.execute(select(User).where(User.keycloak_sub == sub))
    ).scalar_one_or_none()
    assert gone is None


async def test_keycloak_token_enthaelt_auth_time(user_a):
    """Gegenprobe gegen den echten Realm: Keycloak schreibt auth_time ins
    Access-Token (Client-Scope basic) — sonst waere DELETE /me unerreichbar."""
    token = user_a["headers"]["Authorization"].removeprefix("Bearer ")
    claims = jwt.decode(token, options={"verify_signature": False})
    assert isinstance(claims.get("auth_time"), int)


def test_delete_me_hat_eigenes_rate_limit():
    limits = limiter._route_limits.get("app.routers.auth.delete_me")  # noqa: SLF001
    assert limits, "DELETE /me braucht ein routenspezifisches Limit"
    assert any(str(lim.limit) == "5 per 1 hour" for lim in limits)


# ---------- GET /presets: offset-Obergrenze ----------


async def test_presets_offset_ueberlauf_liefert_422(client, user_a):
    r = await client.get(
        "/api/v1/presets?offset=10000000000000000000", headers=user_a["headers"]
    )
    assert r.status_code == 422, r.text


async def test_presets_offset_ueber_maximum_liefert_422(client, user_a):
    r = await client.get("/api/v1/presets?offset=100001", headers=user_a["headers"])
    assert r.status_code == 422, r.text
    ok = await client.get("/api/v1/presets?offset=100000", headers=user_a["headers"])
    assert ok.status_code == 200, ok.text


# ---------- Admin-Listen: Pagination ----------


async def test_admin_users_paginiert_mit_total(client, admin_user, user_a, user_b):
    r = await client.get(
        "/api/v1/admin/users?limit=1&offset=0", headers=admin_user["headers"]
    )
    assert r.status_code == 200, r.text
    total = int(r.headers["x-total-count"])
    assert total >= 3
    assert len(r.json()) == 1
    seen = {r.json()[0]["id"]}
    for offset in range(1, total):
        page = await client.get(
            f"/api/v1/admin/users?limit=1&offset={offset}",
            headers=admin_user["headers"],
        )
        assert page.status_code == 200
        seen.add(page.json()[0]["id"])
    # Stabile Reihenfolge: jede Seite ein anderer User, alle gesehen.
    assert len(seen) == total
    assert {user_a["user"]["id"], user_b["user"]["id"]} <= seen


async def test_admin_users_grenzen(client, admin_user):
    h = admin_user["headers"]
    assert (await client.get("/api/v1/admin/users?limit=501", headers=h)).status_code == 422
    assert (await client.get("/api/v1/admin/users?limit=0", headers=h)).status_code == 422
    assert (
        await client.get("/api/v1/admin/users?offset=10000000000000000000", headers=h)
    ).status_code == 422


async def test_admin_feedback_paginiert_mit_total(client, admin_user, db_session):
    uid = UUID(admin_user["user"]["id"])
    for i in range(3):
        db_session.add(Feedback(user_id=uid, kind="idea", message=f"Idee Nummer {i} mit Text"))
    await db_session.commit()
    h = admin_user["headers"]
    r = await client.get("/api/v1/admin/feedback?limit=2", headers=h)
    assert r.status_code == 200, r.text
    assert int(r.headers["x-total-count"]) == 3
    assert len(r.json()) == 2
    rest = await client.get("/api/v1/admin/feedback?limit=2&offset=2", headers=h)
    assert len(rest.json()) == 1
    ids = {it["id"] for it in r.json()} | {it["id"] for it in rest.json()}
    assert len(ids) == 3
    filtered = await client.get("/api/v1/admin/feedback?status_filter=closed", headers=h)
    assert filtered.headers["x-total-count"] == "0"
    assert (
        await client.get("/api/v1/admin/feedback?offset=10000000000000000000", headers=h)
    ).status_code == 422


# ---------- B-7: KC-Loesch-Retry vs. erneut angemeldetes Konto ----------


async def _tombstone_in_die_vergangenheit(db_session) -> None:
    """Loeschung zurueckdatieren statt auf einen neuen Token (iat in
    Sekunden) zu warten: der vorhandene Token gilt dann als NACH der
    Loeschung ausgestellt (= erneuter Login)."""
    await db_session.execute(
        update(AccountTombstone).values(
            deleted_at=AccountTombstone.deleted_at - timedelta(hours=1)
        )
    )
    await db_session.commit()


async def _kc_row(db_session, sub: str) -> KeycloakDeletion | None:
    db_session.expire_all()
    return (
        await db_session.execute(
            select(KeycloakDeletion).where(KeycloakDeletion.keycloak_sub == sub)
        )
    ).scalar_one_or_none()


async def _app_user(db_session, sub: str) -> User | None:
    db_session.expire_all()
    return (
        await db_session.execute(select(User).where(User.keycloak_sub == sub))
    ).scalar_one_or_none()


async def test_relogin_waehrend_ausstehender_kc_loeschung_legt_kein_konto_an(
    client, user_a, db_session, monkeypatch
):
    """Regressionstest B-7: Loeschen, KC-Fehler, Re-Login, Janitor-Retry.
    Solange die KC-Loeschung aussteht, wird nicht neu provisioniert — der
    Janitor kann danach kein aktives Konto mit neuen Daten verwaisen."""
    from app.routers import auth as auth_router

    sub = user_a["keycloak_sub"]
    monkeypatch.setattr(keycloak_admin, "is_configured", lambda: True)
    monkeypatch.setattr(auth_router, "kc_attempt_delete", lambda _sub: "401 secret rotiert")
    r = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r.status_code == 204, r.text
    assert await _kc_row(db_session, sub) is not None

    await _tombstone_in_die_vergangenheit(db_session)
    relogin = await client.get("/api/v1/auth/me", headers=user_a["headers"])
    assert relogin.status_code == 403, relogin.text
    assert "Löschung" in relogin.json()["detail"]
    assert await _app_user(db_session, sub) is None
    # Auch Schreib-Routen provisionieren nicht (keine verwaisten Uploads).
    up = await client.post(
        "/api/v1/images",
        headers=user_a["headers"],
        json={"filename": "neu.jpg", "contentType": "image/jpeg", "sizeBytes": 1024},
    )
    assert up.status_code == 403, up.text
    assert await _app_user(db_session, sub) is None

    # Janitor holt die KC-Loeschung nach; es gibt kein aktives App-Konto,
    # das dabei verwaisen koennte.
    await db_session.execute(
        update(KeycloakDeletion)
        .where(KeycloakDeletion.keycloak_sub == sub)
        .values(next_attempt_at=KeycloakDeletion.next_attempt_at - timedelta(days=1))
    )
    await db_session.commit()
    calls: list[str] = []
    res = await janitor.retry_keycloak_deletions(
        db_session, attempt=lambda s: calls.append(s) or None
    )
    assert sub in calls
    assert res.deleted >= 1
    assert await _kc_row(db_session, sub) is None
    assert await _app_user(db_session, sub) is None


async def test_relogin_ohne_kc_service_account_storniert_vormerkung(
    client, user_a, db_session, monkeypatch
):
    """Ohne Service-Account kann die KC-Loeschung nie laufen. Ein erneuter
    Login provisioniert dann frisch und storniert die Vormerkung — sonst
    loescht der Janitor das aktive Konto, sobald die Credentials spaeter
    gesetzt werden."""
    sub = user_a["keycloak_sub"]
    monkeypatch.setattr(keycloak_admin, "is_configured", lambda: False)
    r = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r.status_code == 204, r.text
    assert await _kc_row(db_session, sub) is not None

    await _tombstone_in_die_vergangenheit(db_session)
    relogin = await client.get("/api/v1/auth/me", headers=user_a["headers"])
    assert relogin.status_code == 200, relogin.text
    assert await _kc_row(db_session, sub) is None

    # Credentials werden nachgetragen: der Janitor fasst das Konto nicht an.
    monkeypatch.setattr(keycloak_admin, "is_configured", lambda: True)
    calls: list[str] = []
    await janitor.retry_keycloak_deletions(
        db_session, attempt=lambda s: calls.append(s) or None
    )
    assert sub not in calls
    assert await _app_user(db_session, sub) is not None


async def test_alter_token_bleibt_trotz_vormerkung_abgewiesen(
    client, user_a, db_session, monkeypatch
):
    """Die Storno-Logik darf den Grabstein nicht aushebeln: ein vor der
    Loeschung ausgestellter Token bleibt 401, die Vormerkung bleibt stehen."""
    sub = user_a["keycloak_sub"]
    monkeypatch.setattr(keycloak_admin, "is_configured", lambda: False)
    r = await client.delete("/api/v1/auth/me", headers=user_a["headers"])
    assert r.status_code == 204
    again = await client.get("/api/v1/auth/me", headers=user_a["headers"])
    assert again.status_code == 401, again.text
    assert await _kc_row(db_session, sub) is not None
