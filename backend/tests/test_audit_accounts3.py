"""Sicherheits-Audit 2026-11, Runde 3, Gruppe Konten: Aenderungserkennung
in PATCH /me/profile normalisiert (strip, leer -> None) vor dem Vergleich."""
from __future__ import annotations

from datetime import datetime, timedelta, timezone
from uuid import UUID

from sqlalchemy import update

from app.models import User


async def _profil_mit_sperre(client, user_a, db_session) -> None:
    ok = await client.patch(
        "/api/v1/auth/me/profile",
        headers=user_a["headers"],
        json={"handle": "alt-handle", "bio": "Alte Bio"},
    )
    assert ok.status_code == 200, ok.text
    await db_session.execute(
        update(User)
        .where(User.id == UUID(user_a["user"]["id"]))
        .values(publish_blocked_until=datetime.now(timezone.utc) + timedelta(days=30))
    )
    await db_session.commit()


async def test_leere_bio_zaehlt_bei_sperre_als_leeren(client, user_a, db_session):
    await _profil_mit_sperre(client, user_a, db_session)
    r = await client.patch(
        "/api/v1/auth/me/profile",
        headers=user_a["headers"],
        json={"handle": "alt-handle", "bio": ""},
    )
    assert r.status_code == 200, r.text
    assert r.json()["bio"] is None


async def test_bio_nur_aus_leerzeichen_zaehlt_als_leeren(client, user_a, db_session):
    await _profil_mit_sperre(client, user_a, db_session)
    r = await client.patch(
        "/api/v1/auth/me/profile", headers=user_a["headers"], json={"bio": "   "}
    )
    assert r.status_code == 200, r.text
    assert r.json()["bio"] is None


async def test_bio_mit_rand_leerzeichen_ist_unveraendert(client, user_a, db_session):
    await _profil_mit_sperre(client, user_a, db_session)
    r = await client.patch(
        "/api/v1/auth/me/profile",
        headers=user_a["headers"],
        json={"handle": "alt-handle", "bio": "  Alte Bio \n"},
    )
    assert r.status_code == 200, r.text
    assert r.json()["bio"] == "Alte Bio"


async def test_neue_bio_mit_leerzeichen_bleibt_bei_sperre_verboten(
    client, user_a, db_session
):
    await _profil_mit_sperre(client, user_a, db_session)
    r = await client.patch(
        "/api/v1/auth/me/profile", headers=user_a["headers"], json={"bio": "  Spam  "}
    )
    assert r.status_code == 403, r.text


async def test_leere_bio_ohne_sperre_loescht(client, user_a):
    ok = await client.patch(
        "/api/v1/auth/me/profile", headers=user_a["headers"], json={"bio": "Text"}
    )
    assert ok.status_code == 200, ok.text
    r = await client.patch(
        "/api/v1/auth/me/profile", headers=user_a["headers"], json={"bio": ""}
    )
    assert r.status_code == 200, r.text
    assert r.json()["bio"] is None
