"""Marketplace lesen: Liste, Detail, Vorschau (N9, Wire-Format)."""
import hashlib
from datetime import datetime, timedelta, timezone
from uuid import uuid4

from sqlalchemy import update

from app.models import Preset, PresetPreview, User
from tests.seed import seed_preset


async def test_liste_nur_public(client, user_a, db_session):
    uid = user_a["user"]["id"]
    await seed_preset(db_session, uid, "offen")
    await seed_preset(db_session, uid, "versteckt", status="hidden")
    await seed_preset(db_session, uid, "weg", status="withdrawn")
    r = await client.get("/api/v1/marketplace/presets")
    assert [i["name"] for i in r.json()["items"]] == ["offen"]


async def test_sort_popular_nach_downloads_dann_neu(client, user_a, db_session):
    uid = user_a["user"]["id"]
    now = datetime.now(timezone.utc)
    a = await seed_preset(db_session, uid, "a", published_at=now - timedelta(days=3))
    b = await seed_preset(db_session, uid, "b", published_at=now - timedelta(days=2))
    c = await seed_preset(db_session, uid, "c", published_at=now - timedelta(days=1))
    await db_session.execute(update(Preset).where(Preset.id == a.id).values(download_count=7))
    await db_session.execute(update(Preset).where(Preset.id == b.id).values(download_count=2))
    await db_session.execute(update(Preset).where(Preset.id == c.id).values(download_count=2))
    await db_session.commit()
    r = await client.get("/api/v1/marketplace/presets?sort=popular")
    assert [i["name"] for i in r.json()["items"]] == ["a", "c", "b"]


async def test_liste_wire_felder_und_author(client, user_a, db_session):
    uid = user_a["user"]["id"]
    p = await seed_preset(db_session, uid, "x", with_preview=True)
    item = (await client.get("/api/v1/marketplace/presets")).json()["items"][0]
    assert item["author"] == {"displayName": "Anonym"}
    assert item["downloads"] == 0
    assert item["schemaVersion"] == 1
    assert item["groups"] == ["tone"]
    sha = hashlib.sha256(
        (await db_session.get(PresetPreview, p.id)).jpeg
    ).hexdigest()[:16]
    assert item["previewUrl"] == f"/api/v1/marketplace/presets/{p.id}/preview.jpg?v={sha}"
    assert "body" not in item
    await db_session.execute(update(User).where(User.id == uid).values(handle="manuel"))
    await db_session.commit()
    item = (await client.get(f"/api/v1/marketplace/presets/{p.id}")).json()
    assert item["author"] == {"displayName": "manuel"}


async def test_detail_hidden_404(client, user_a, db_session):
    uid = user_a["user"]["id"]
    for st in ("hidden", "withdrawn"):
        p = await seed_preset(db_session, uid, f"n-{st}", status=st, with_preview=True)
        assert (await client.get(f"/api/v1/marketplace/presets/{p.id}")).status_code == 404
        assert (await client.get(f"/api/v1/marketplace/presets/{p.id}/preview.jpg")).status_code == 404


async def test_vorschau_cache_header(client, user_a, db_session):
    p = await seed_preset(db_session, user_a["user"]["id"], "v", with_preview=True)
    row = await db_session.get(PresetPreview, p.id)
    r = await client.get(f"/api/v1/marketplace/presets/{p.id}/preview.jpg")
    assert r.status_code == 200
    assert r.headers["content-type"] == "image/jpeg"
    assert r.headers["cache-control"] == "public, max-age=31536000, immutable"
    assert r.headers["etag"].strip('"') == hashlib.sha256(row.jpeg).hexdigest()
    assert r.content == row.jpeg
    r2 = await client.get(
        f"/api/v1/marketplace/presets/{p.id}/preview.jpg",
        headers={"If-None-Match": r.headers["etag"]},
    )
    assert r2.status_code == 304


async def test_vorschau_unbekannt_404(client):
    r = await client.get(f"/api/v1/marketplace/presets/{uuid4()}/preview.jpg")
    assert r.status_code == 404
