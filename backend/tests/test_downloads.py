"""Download, Zaehlung, Salz, Rate-Limits (N9)."""
from datetime import date, datetime, timedelta, timezone

from sqlalchemy import select, text

from app import downloads
from app.janitor import prune_retention
from app.models import Preset, PresetDownload
from tests.seed import seed_preset


async def _count(db_session, pid) -> int:
    await db_session.commit()
    db_session.expire_all()
    return (await db_session.get(Preset, pid)).download_count


async def test_download_liefert_body_und_zaehlt(client, user_a, db_session):
    p = await seed_preset(db_session, user_a["user"]["id"], "d", with_preview=True)
    r = await client.get(f"/api/v1/marketplace/presets/{p.id}/download")
    assert r.status_code == 200
    j = r.json()
    assert j["body"] == p.body
    assert j["downloads"] == 1
    assert await _count(db_session, p.id) == 1


async def test_download_gleiche_ip_gleicher_tag_zaehlt_einmal(client, user_a, db_session):
    p = await seed_preset(db_session, user_a["user"]["id"], "d2")
    for _ in range(3):
        assert (await client.get(f"/api/v1/marketplace/presets/{p.id}/download")).status_code == 200
    assert await _count(db_session, p.id) == 1


async def test_download_anderer_tag_zaehlt_neu(db_session, user_a):
    p = await seed_preset(db_session, user_a["user"]["id"], "d3")
    day = date(2026, 12, 1)
    assert await downloads.record(db_session, p.id, "1.2.3.4", day) is True
    assert await downloads.record(db_session, p.id, "1.2.3.4", day) is False
    assert await downloads.record(db_session, p.id, "1.2.3.4", day + timedelta(days=1)) is True
    assert await downloads.record(db_session, p.id, "5.6.7.8", day) is True
    assert await _count(db_session, p.id) == 3


async def test_salt_nie_in_postgres(db_session, user_a):
    p = await seed_preset(db_session, user_a["user"]["id"], "salt")
    day = date(2026, 12, 2)
    await downloads.record(db_session, p.id, "9.9.9.9", day)
    salt = downloads.daily_salt(day)
    assert len(salt) == 32
    assert downloads.daily_salt(day) == salt
    cols = (
        await db_session.execute(
            text(
                "SELECT table_name, column_name FROM information_schema.columns "
                "WHERE table_schema='public' AND data_type='bytea'"
            )
        )
    ).all()
    assert cols
    for table, col in cols:
        for (v,) in (await db_session.execute(text(f'SELECT "{col}" FROM "{table}"'))).all():
            assert v is None or salt not in bytes(v)
    stored = (await db_session.execute(select(PresetDownload.client_hash))).scalar_one()
    assert bytes(stored) == downloads.client_hash("9.9.9.9", day)
    assert bytes(stored) != salt


async def test_download_withdrawn_404(client, user_a, db_session):
    uid = user_a["user"]["id"]
    for st in ("withdrawn", "hidden"):
        p = await seed_preset(db_session, uid, f"w-{st}", status=st)
        assert (await client.get(f"/api/v1/marketplace/presets/{p.id}/download")).status_code == 404


async def test_janitor_loescht_download_zeilen_aelter_2_tage(db_session, user_a):
    p = await seed_preset(db_session, user_a["user"]["id"], "jan")
    now = datetime(2026, 12, 18, 12, tzinfo=timezone.utc)
    await downloads.record(db_session, p.id, "1.1.1.1", date(2026, 12, 15))
    await downloads.record(db_session, p.id, "1.1.1.1", date(2026, 12, 16))
    await downloads.record(db_session, p.id, "1.1.1.1", date(2026, 12, 18))
    res = await prune_retention(db_session, now=now)
    assert res.downloads_deleted == 1
    days = (await db_session.execute(select(PresetDownload.day))).scalars().all()
    assert sorted(days) == [date(2026, 12, 16), date(2026, 12, 18)]


async def _limit_on(monkeypatch):
    from app.rate_limit import limiter

    monkeypatch.setattr(limiter, "enabled", True)
    limiter.reset()
    return limiter


async def test_download_limit_zaehlt_ueber_presets_je_ip(client, user_a, db_session, monkeypatch):
    limiter = await _limit_on(monkeypatch)
    try:
        ids = [
            (await seed_preset(db_session, user_a["user"]["id"], f"r{i}")).id for i in range(3)
        ]
        codes = []
        for i in range(61):
            r = await client.get(f"/api/v1/marketplace/presets/{ids[i % 3]}/download")
            codes.append(r.status_code)
        assert codes[:60] == [200] * 60
        assert codes[60] == 429
    finally:
        limiter.reset()


async def test_vorschau_limit_zaehlt_ueber_presets_je_ip(client, user_a, db_session, monkeypatch):
    limiter = await _limit_on(monkeypatch)
    try:
        ids = [
            (await seed_preset(db_session, user_a["user"]["id"], f"p{i}", with_preview=True)).id
            for i in range(3)
        ]
        codes = []
        for i in range(301):
            r = await client.get(f"/api/v1/marketplace/presets/{ids[i % 3]}/preview.jpg")
            codes.append(r.status_code)
        assert codes[:300] == [200] * 300
        assert codes[300] == 429
    finally:
        limiter.reset()
