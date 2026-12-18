"""Review 2026-11: Rate-Limit greift wirklich, gesperrte Konten schreiben
nicht (N9: nur noch Marketplace- und Konto-Routen)."""
from __future__ import annotations

from uuid import UUID, uuid4

from sqlalchemy import update

from app.models import User
from tests.seed import seed_preset


# ---------- Rate-Limit greift wirklich ----------


async def test_rate_limit_feuert_bei_der_sechsten_meldung(client, user_a, monkeypatch):
    from app.rate_limit import limiter

    monkeypatch.setattr(limiter, "enabled", True)
    limiter.reset()
    try:
        # JWK-Cache waermen, damit alle Calls im selben User-Bucket landen.
        assert (await client.get("/api/v1/auth/me", headers=user_a["headers"])).status_code == 200
        codes = []
        # slowapi zaehlt Routen-Limits je URL (key_style "url"): dieselbe ID.
        # (Nur Routen ohne scope=...; Download/Vorschau zaehlen je IP ueber alle IDs.)
        unknown = uuid4()
        for _ in range(6):
            r = await client.post(
                f"/api/v1/marketplace/presets/{unknown}/report",
                headers=user_a["headers"],
                json={"reason": "Rate-Limit-Test"},
            )
            codes.append(r.status_code)
        # Unbekannte Presets -> 404, das Limit zaehlt trotzdem mit.
        assert codes[:5] == [404] * 5
        assert codes[5] == 429
    finally:
        limiter.reset()


# ---------- Sperre ----------


async def test_gesperrter_user_kann_nicht_schreiben(client, user_a, user_b, db_session):
    pub = await seed_preset(db_session, user_a["user"]["id"], "PubSperre")
    await db_session.execute(
        update(User).where(User.id == UUID(user_b["user"]["id"])).values(is_disabled=True)
    )
    await db_session.commit()

    h = user_b["headers"]
    r1 = await client.post(
        f"/api/v1/marketplace/presets/{pub.id}/report", headers=h, json={"reason": "x"}
    )
    r2 = await client.patch("/api/v1/auth/me/profile", headers=h, json={"bio": "neu"})
    assert [r1.status_code, r2.status_code] == [403] * 2
