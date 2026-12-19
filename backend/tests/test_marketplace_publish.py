"""N9: Veroeffentlichen und Zurueckziehen aus der App (Multipart, Vorschau
ueber den Dekodier-Subprozess, Fehler als {"detail": {"code", "message"}})."""
from __future__ import annotations

import hashlib
import io
import json
import os
from datetime import datetime, timedelta, timezone
from pathlib import Path
from uuid import UUID

from PIL import Image
from sqlalchemy import select, update

from app.models import Preset, PresetPreview, User
from tests.images import make_jpeg

ROOT = Path(__file__).resolve().parents[2]
FIX = ROOT / "schemas" / "fixtures" / "marketplace"
URL = "/api/v1/marketplace/presets"
RATE_LIMITED = {"detail": {"code": "rate_limited", "message": "Zu viele Anfragen. Bitte versuche es später erneut."}}
TOO_LARGE = {"detail": {"code": "too_large", "message": "Die Anfrage ist zu groß."}}


def _fix(name: str) -> dict:
    return json.loads((FIX / name).read_text())


def _request(**over) -> dict:
    req = _fix("publish-request.json")
    req.update(over)
    return req


def _files(preset: dict | None = None, preview: bytes | None = None) -> dict:
    return {
        "preset": (None, json.dumps(preset or _request()), "application/json"),
        "preview": ("preview.jpg", preview if preview is not None else make_jpeg(), "image/jpeg"),
    }


async def _set_handle(client, info: dict, handle: str | None = None) -> None:
    handle = handle or f"h-{info['user']['id'][:8]}"
    r = await client.patch(
        "/api/v1/auth/me/profile", headers=info["headers"], json={"handle": handle}
    )
    assert r.status_code == 200, r.text


async def _publish(client, info: dict, **kw):
    return await client.post(URL, headers=info["headers"], files=_files(**kw))


async def test_publish_ok_201_und_detail(client, user_a, db_session):
    await _set_handle(client, user_a, "anna-pub")
    r = await _publish(client, user_a)
    assert r.status_code == 201, r.text
    out = r.json()
    req = _fix("publish-request.json")
    assert out["name"] == req["name"]
    assert out["genre"] == req["genre"]
    assert out["description"] == req["description"]
    assert out["author"] == {"displayName": "anna-pub"}
    assert out["groups"] == req["groups"]
    assert out["schemaVersion"] == 1
    assert out["downloads"] == 0
    assert "body" not in out

    det = await client.get(f"{URL}/{out['id']}")
    assert det.status_code == 200
    assert det.json() == out
    prev = await client.get(out["previewUrl"])
    assert prev.status_code == 200
    assert prev.headers["content-type"] == "image/jpeg"
    assert hashlib.sha256(prev.content).hexdigest()[:16] == out["previewUrl"].rsplit("=", 1)[1]

    dl = await client.get(f"{URL}/{out['id']}/download")
    assert dl.status_code == 200
    assert dl.json()["body"] == req["body"]


async def test_publish_ohne_handle_422(client, user_a):
    r = await _publish(client, user_a)
    assert r.status_code == 422
    assert r.json() == {
        "detail": {
            "code": "handle_required",
            "message": "Lege zuerst einen Namen für den Marketplace fest.",
        }
    }


async def test_publish_ohne_konto_401(client):
    r = await client.post(URL, files=_files())
    assert r.status_code == 401


async def test_publish_nicht_jpeg_415(client, user_a):
    await _set_handle(client, user_a)
    buf = io.BytesIO()
    Image.new("RGB", (32, 32), (10, 20, 30)).save(buf, "PNG")
    r = await _publish(client, user_a, preview=buf.getvalue())
    assert r.status_code == 415
    assert r.json()["detail"]["code"] == "preview_not_jpeg"


async def test_publish_kaputtes_jpeg_422(client, user_a):
    await _set_handle(client, user_a)
    r = await _publish(client, user_a, preview=b"\xff\xd8\xff\xe0" + b"\x00" * 100)
    assert r.status_code == 422
    assert r.json()["detail"]["code"] == "preview_invalid"


async def test_publish_ueber_1mib_413(client, user_a):
    await _set_handle(client, user_a)
    big = b"\xff\xd8\xff\xe0" + os.urandom(1024 * 1024 + 10)
    r = await _publish(client, user_a, preview=big)
    assert r.status_code == 413, r.text
    assert r.json() == TOO_LARGE


async def test_publish_ueber_1mib_chunked_413(client, user_a):
    """Final-Review N9 (server#1): ohne Content-Length (chunked) wirft die
    Body-Limit-Middleware erst beim Lesen im Formular-Parser; die Route darf
    das nicht als 422 invalid_preset verschlucken."""
    await _set_handle(client, user_a)
    grenze = "lumen-grenze-x7"
    kopf = (
        f"--{grenze}\r\n"
        'Content-Disposition: form-data; name="preset"\r\n'
        "Content-Type: application/json\r\n\r\n"
        f"{json.dumps(_request())}\r\n"
        f"--{grenze}\r\n"
        'Content-Disposition: form-data; name="preview"; filename="preview.jpg"\r\n'
        "Content-Type: image/jpeg\r\n\r\n"
    ).encode()

    async def _chunks():
        yield kopf + b"\xff\xd8\xff\xe0"
        for _ in range(20):
            yield os.urandom(65536)
        yield f"\r\n--{grenze}--\r\n".encode()

    r = await client.post(
        URL,
        headers={
            **user_a["headers"],
            "Content-Type": f"multipart/form-data; boundary={grenze}",
        },
        content=_chunks(),
    )
    assert r.status_code == 413, r.text
    assert r.json() == TOO_LARGE


async def test_publish_schema_too_new_422(client, user_a):
    await _set_handle(client, user_a)
    r = await _publish(client, user_a, preset=_request(schemaVersion=2))
    assert r.status_code == 422
    assert r.json() == _fix("error-schema-too-new.json")


async def test_publish_schema_too_new_vor_body_pruefung(client, user_a):
    """Ein neueres Format darf unbekannte Felder haben: trotzdem schema_too_new."""
    await _set_handle(client, user_a)
    req = _request(schemaVersion=2)
    req["body"]["neuesFeld"] = 1
    r = await _publish(client, user_a, preset=req)
    assert r.json() == _fix("error-schema-too-new.json")


async def test_publish_schema_version_nicht_ganzzahlig_422(client, user_a):
    await _set_handle(client, user_a)
    for bad in ("2", 2.0, "1", 1.0, True, None):
        r = await _publish(client, user_a, preset=_request(schemaVersion=bad))
        assert r.status_code == 422, bad
        assert r.json()["detail"]["code"] == "invalid_preset", bad


async def test_publish_unbekannte_gruppe_422(client, user_a):
    await _set_handle(client, user_a)
    r = await _publish(client, user_a, preset=_request(groups=["tone", "raster"]))
    assert r.status_code == 422
    assert r.json()["detail"]["code"] == "unknown_group"


async def test_publish_ungueltiger_body_422(client, user_a):
    await _set_handle(client, user_a)
    req = _request()
    req["body"]["adjustments"]["exposure"] = 99
    r = await _publish(client, user_a, preset=req)
    assert r.status_code == 422
    assert r.json()["detail"]["code"] == "invalid_preset"
    req2 = _request()
    req2["body"]["extra"] = True
    r2 = await _publish(client, user_a, preset=req2)
    assert r2.status_code == 422
    assert r2.json()["detail"]["code"] == "invalid_preset"


async def test_publish_beschreibung_mindestens_10_zeichen(client, user_a):
    await _set_handle(client, user_a)
    r = await _publish(client, user_a, preset=_request(description="   kurz   "))
    assert r.status_code == 422
    assert r.json()["detail"]["code"] == "invalid_preset"


async def test_publish_kaputtes_json_422(client, user_a):
    await _set_handle(client, user_a)
    files = _files()
    files["preset"] = (None, "{kein json", "application/json")
    r = await client.post(URL, headers=user_a["headers"], files=files)
    assert r.status_code == 422
    assert r.json()["detail"]["code"] == "invalid_preset"


async def test_publish_name_doppelt_409(client, user_a):
    await _set_handle(client, user_a)
    assert (await _publish(client, user_a)).status_code == 201
    r = await _publish(client, user_a)
    assert r.status_code == 409
    assert r.json() == _fix("error-name-taken.json")


async def test_publish_name_bei_anderem_konto_frei(client, user_a, user_b):
    await _set_handle(client, user_a)
    await _set_handle(client, user_b)
    assert (await _publish(client, user_a)).status_code == 201
    assert (await _publish(client, user_b)).status_code == 201


async def test_publish_name_nach_withdraw_frei(client, user_a):
    await _set_handle(client, user_a)
    first = await _publish(client, user_a)
    assert first.status_code == 201
    w = await client.delete(f"{URL}/{first.json()['id']}", headers=user_a["headers"])
    assert w.status_code == 204
    again = await _publish(client, user_a)
    assert again.status_code == 201, again.text
    assert again.json()["id"] != first.json()["id"]


async def test_publish_gesperrt_403(client, user_a, db_session):
    await _set_handle(client, user_a)
    await db_session.execute(
        update(User)
        .where(User.id == UUID(user_a["user"]["id"]))
        .values(publish_blocked_until=datetime.now(timezone.utc) + timedelta(days=3))
    )
    await db_session.commit()
    r = await _publish(client, user_a)
    assert r.status_code == 403
    assert r.json()["detail"]["code"] == "publish_blocked"
    assert "wegen Meldungen ausgeblendet" in r.json()["detail"]["message"]
    count = (await db_session.execute(select(Preset.id))).all()
    assert count == []


async def test_publish_kontingent_zaehlt_public_und_hidden(
    client, user_a, db_session, monkeypatch
):
    from app.config import settings
    from tests.seed import seed_preset

    monkeypatch.setattr(settings, "max_user_presets", 2)
    await _set_handle(client, user_a)
    uid = user_a["user"]["id"]
    await seed_preset(db_session, uid, "eins")
    await seed_preset(db_session, uid, "weg", status="withdrawn")
    await seed_preset(db_session, uid, "zwei", status="hidden")
    r = await _publish(client, user_a)
    assert r.status_code == 409
    assert r.json()["detail"]["code"] == "quota_exceeded"


async def _limit_on(monkeypatch):
    from app.rate_limit import limiter

    monkeypatch.setattr(limiter, "enabled", True)
    limiter.reset()
    return limiter


async def test_publish_rate_10_pro_stunde(client, user_a, user_b, monkeypatch):
    await _set_handle(client, user_a)
    await _set_handle(client, user_b)
    limiter = await _limit_on(monkeypatch)
    try:
        responses = [
            await _publish(client, user_a, preset=_request(name=f"Rate {i}")) for i in range(11)
        ]
        codes = [r.status_code for r in responses]
        assert codes[:10] == [201] * 10
        assert codes[10] == 429
        assert responses[10].json() == RATE_LIMITED
        # Anderes Konto hat ein eigenes Kontingent.
        other = await _publish(client, user_b, preset=_request(name="Rate b"))
        assert other.status_code == 201
    finally:
        limiter.reset()


async def test_vorschau_neu_kodiert_ohne_exif_max_1600(client, user_a, db_session):
    await _set_handle(client, user_a)
    src = make_jpeg(2400, 1200, with_metadata=True)
    r = await _publish(client, user_a, preview=src)
    assert r.status_code == 201, r.text
    pid = UUID(r.json()["id"])
    row = (
        await db_session.execute(select(PresetPreview).where(PresetPreview.preset_id == pid))
    ).scalar_one()
    assert (row.width, row.height) == (1600, 800)
    assert row.sha256 == hashlib.sha256(row.jpeg).digest()
    jpeg = bytes(row.jpeg)
    assert jpeg != src
    assert b"GeheimeKamera" not in jpeg and b"Max Mustermann" not in jpeg
    assert b"Exif" not in jpeg and b"fake-icc" not in jpeg
    img = Image.open(io.BytesIO(jpeg))
    assert img.format == "JPEG" and img.size == (1600, 800)
    assert not img.info.get("exif") and not img.info.get("icc_profile")


async def test_withdraw_nur_autor(client, user_a, user_b, db_session):
    await _set_handle(client, user_a)
    pid = (await _publish(client, user_a)).json()["id"]
    r = await client.delete(f"{URL}/{pid}", headers=user_b["headers"])
    assert r.status_code == 404
    assert (await client.delete(f"{URL}/{pid}")).status_code == 401
    assert (await client.get(f"{URL}/{pid}")).status_code == 200

    ok = await client.delete(f"{URL}/{pid}", headers=user_a["headers"])
    assert ok.status_code == 204
    for path in ("", "/download", "/preview.jpg"):
        assert (await client.get(f"{URL}/{pid}{path}")).status_code == 404, path
    row = await db_session.get(Preset, UUID(pid))
    await db_session.refresh(row)
    assert row.status == "withdrawn"
    # Final-Review N9 (web#3, Datensparsamkeit): die Vorschau ist geloescht;
    # Name, Beschreibung und Einstellungen bleiben fuer die Moderation.
    vorschau = (
        await db_session.execute(
            select(PresetPreview.preset_id).where(PresetPreview.preset_id == UUID(pid))
        )
    ).scalar_one_or_none()
    assert vorschau is None
    assert row.name and row.body
    # Zweites Zurueckziehen aendert nichts (App darf wiederholen).
    again = await client.delete(f"{URL}/{pid}", headers=user_a["headers"])
    assert again.status_code == 204


async def test_groups_konstante_gleich_edit_groups_json():
    from app.schemas import KNOWN_GROUP_KEYS

    path = ROOT / "schemas" / "edit-groups.json"
    keys = tuple(g["key"] for g in json.loads(path.read_text()))
    assert KNOWN_GROUP_KEYS == keys
    assert KNOWN_GROUP_KEYS == (
        "tone", "color", "hsl", "curve", "detail", "masks", "crop", "lens",
    )
