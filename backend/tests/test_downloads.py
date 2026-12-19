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


async def test_download_zaehler_aendert_updated_at_nicht(db_session, user_a):
    """Final-Review N9 (server#2): updated_at ist Inhalts-/Moderationszeit,
    ein gezaehlter Download aendert sie nicht."""
    from sqlalchemy import update

    pid = (await seed_preset(db_session, user_a["user"]["id"], "d-upd")).id
    alt = datetime(2020, 1, 2, 3, 4, 5, tzinfo=timezone.utc)
    await db_session.execute(update(Preset).where(Preset.id == pid).values(updated_at=alt))
    await db_session.commit()
    assert await downloads.record(db_session, pid, "1.2.3.4", date(2026, 12, 1)) is True
    db_session.expire_all()
    row = await db_session.get(Preset, pid)
    assert row.download_count == 1
    assert row.updated_at == alt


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
        assert r.json() == {"detail": {"code": "rate_limited", "message": "Zu viele Anfragen. Bitte versuche es später erneut."}}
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


def test_daily_salt_thread_sicher_bei_neuem_tag(monkeypatch):
    import threading

    monkeypatch.setattr(downloads, "_redis_uri", lambda: None)
    downloads._memory_salts.clear()
    downloads._memory_salts[date(2026, 1, 1)] = (b"x" * 32, 0.0)
    downloads._memory_salts[date(2026, 1, 2)] = (b"y" * 32, 0.0)
    day = date(2026, 6, 1)
    results, errors = [], []
    barrier = threading.Barrier(16)

    def work():
        try:
            barrier.wait()
            results.append(downloads.daily_salt(day))
        except Exception as exc:  # noqa: BLE001
            errors.append(exc)

    threads = [threading.Thread(target=work) for _ in range(16)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    assert errors == []
    assert len(results) == 16 and len(set(results)) == 1


class _FakeRedis:
    calls: list = []
    stored: dict = {}
    other_process_value = None
    pttl_ms = 93_600_000

    @classmethod
    def from_url(cls, uri, **kw):
        return cls()

    def set(self, key, value, nx=False, ex=None):
        _FakeRedis.calls.append(("set", key, nx, ex))
        if nx and key not in _FakeRedis.stored:
            _FakeRedis.stored[key] = _FakeRedis.other_process_value or value
        return True

    def get(self, key):
        _FakeRedis.calls.append(("get", key))
        return _FakeRedis.stored.get(key)

    def pttl(self, key):
        _FakeRedis.calls.append(("pttl", key))
        return _FakeRedis.pttl_ms

    def close(self):
        pass


def test_daily_salt_redis_wird_je_tag_gecacht(monkeypatch):
    monkeypatch.setattr(downloads, "_redis_uri", lambda: "redis://x/0")
    monkeypatch.setattr(downloads.redis, "Redis", _FakeRedis)
    downloads._redis_salts.clear()
    _FakeRedis.calls, _FakeRedis.stored = [], {}
    _FakeRedis.other_process_value = b"z" * 32  # anderer Prozess war zuerst
    day = date(2026, 7, 1)
    salt = downloads.daily_salt(day)
    key = "lumen:dl-salt:2026-07-01"
    assert salt == b"z" * 32  # GET gewinnt
    assert _FakeRedis.calls[0] == ("set", key, True, 93600)
    assert _FakeRedis.calls[1] == ("get", key)
    n = len(_FakeRedis.calls)
    assert downloads.daily_salt(day) == salt
    assert len(_FakeRedis.calls) == n  # kein weiterer Redis-Zugriff
    downloads._redis_salts.clear()


class _Clock:
    def __init__(self, t: float) -> None:
        self.t = t

    def __call__(self) -> float:
        return self.t


def test_memory_salt_verfaellt_nach_26_stunden(monkeypatch):
    clock = _Clock(1_000_000.0)
    monkeypatch.setattr(downloads, "_now", clock)
    monkeypatch.setattr(downloads, "_redis_uri", lambda: None)
    downloads._memory_salts.clear()
    day = date(2026, 8, 1)
    salt = downloads.daily_salt(day)
    clock.t += downloads.SALT_TTL_SECONDS - 1
    assert downloads.daily_salt(day) == salt
    clock.t += 2  # 26 h + 1 s nach dem Erzeugen
    assert downloads.daily_salt(day) != salt
    downloads._memory_salts.clear()


def test_memory_salt_prune_entfernt_abgelaufene(monkeypatch):
    clock = _Clock(5_000_000.0)
    monkeypatch.setattr(downloads, "_now", clock)
    monkeypatch.setattr(downloads, "_redis_uri", lambda: None)
    downloads._memory_salts.clear()
    old_day, new_day = date(2026, 8, 2), date(2026, 8, 3)
    downloads._memory_salts[new_day] = (b"n" * 32, clock.t - downloads.SALT_TTL_SECONDS - 1)
    downloads._memory_salts[old_day] = (b"o" * 32, clock.t)
    downloads.daily_salt(new_day)
    # alter Tag und abgelaufener Eintrag sind weg, nur der neue Salz bleibt
    assert list(downloads._memory_salts) == [new_day]
    assert downloads._memory_salts[new_day][0] != b"n" * 32
    downloads._memory_salts.clear()


def test_redis_salt_cache_folgt_der_redis_ttl(monkeypatch):
    clock = _Clock(2_000_000.0)
    monkeypatch.setattr(downloads, "_now", clock)
    monkeypatch.setattr(downloads, "_redis_uri", lambda: "redis://x/0")
    monkeypatch.setattr(downloads.redis, "Redis", _FakeRedis)
    downloads._redis_salts.clear()
    _FakeRedis.calls, _FakeRedis.stored = [], {}
    _FakeRedis.other_process_value = None
    _FakeRedis.pttl_ms = 3_600_000  # anderer Prozess hat den Salz vor 25 h gesetzt
    day = date(2026, 8, 4)
    salt = downloads.daily_salt(day)
    n = len(_FakeRedis.calls)
    clock.t += 3599
    assert downloads.daily_salt(day) == salt
    assert len(_FakeRedis.calls) == n  # noch aus dem Prozess-Cache
    clock.t += 2
    _FakeRedis.stored.clear()  # Redis hat den Schluessel verfallen lassen
    _FakeRedis.pttl_ms = 93_600_000
    assert downloads.daily_salt(day) != salt
    assert len(_FakeRedis.calls) > n  # neu aus Redis geholt
    downloads._redis_salts.clear()
    _FakeRedis.pttl_ms = 93_600_000


def test_client_key_normalisierung():
    assert downloads.client_key("1.2.3.4") == "1.2.3.4"
    assert downloads.client_key("::ffff:1.2.3.4") == "1.2.3.4"
    a = downloads.client_key("2001:db8:1:2:aaaa::1")
    assert a == downloads.client_key("2001:db8:1:2:bbbb::9")
    assert a != downloads.client_key("2001:db8:1:3::1")
    assert downloads.client_key("") == ""
    assert downloads.client_key("kein-ip") == "kein-ip"


async def test_ipv6_gleiches_64_zaehlt_einmal_anderes_getrennt(db_session, user_a):
    p = await seed_preset(db_session, user_a["user"]["id"], "v6")
    day = date(2026, 12, 3)
    assert await downloads.record(db_session, p.id, "2001:db8:1:2::1", day) is True
    assert await downloads.record(db_session, p.id, "2001:db8:1:2:ffff::7", day) is False
    assert await downloads.record(db_session, p.id, "2001:db8:1:3::1", day) is True
    assert await downloads.record(db_session, p.id, "", day) is True
    assert await downloads.record(db_session, p.id, "muell", day) is True
    assert await _count(db_session, p.id) == 4


async def test_ipv6_limit_bucket_je_64(user_a, db_session, monkeypatch):
    import httpx
    from app.database import get_db
    from app.main import app

    limiter = await _limit_on(monkeypatch)

    async def _db():
        yield db_session

    app.dependency_overrides[get_db] = _db
    try:
        p = await seed_preset(db_session, user_a["user"]["id"], "v6l")
        url = f"/api/v1/marketplace/presets/{p.id}/download"

        async def hit(ip):
            t = httpx.ASGITransport(app=app, client=(ip, 1234))
            async with httpx.AsyncClient(transport=t, base_url="http://t") as c:
                return (await c.get(url)).status_code

        for i in range(60):
            assert await hit(f"2001:db8:1:2::{i + 1:x}") == 200
        assert await hit("2001:db8:1:2:ffff::1") == 429  # gleiches /64
        assert await hit("2001:db8:1:9::1") == 200  # anderes /64
    finally:
        app.dependency_overrides.pop(get_db, None)
        limiter.reset()
