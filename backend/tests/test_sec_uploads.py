"""Security-Audit 2026-11, B-4 und Hinweise zu Uploads/Loeschen:

- Upload-Policy kurz (300 s) und mit Mindestgroesse nahe der Ankuendigung,
  confirm lehnt deutlich kleinere Objekte ab (Kontingent-Umgehung).
- confirm nur fuer pending (failed -> 409), spaete Staging-Objekte nach
  confirm sofort weg, Janitor raeumt Staging ohne offene Row sofort.
- offset von GET /images begrenzt.
- DELETE /images: Row-Sperre, Soft-State 'failed' committet vor dem
  S3-Delete.
- Janitor: verwaiste Vorschaubilder/Marketplace-Vorschauen.
"""
from __future__ import annotations

import base64
import json
from datetime import datetime, timedelta, timezone
from uuid import UUID, uuid4

import pytest
from sqlalchemy import select, update

from app.models import Image, Preset
from app.storage import ObjectNotFound, get_storage
from tests.images import make_jpeg, upload_image
from tests.s3_upload import post_presigned, upload_via_init


async def _init(client, headers, size: int, filename: str = "q.jpg") -> dict:
    r = await client.post(
        "/api/v1/images",
        headers=headers,
        json={"filename": filename, "contentType": "image/jpeg", "sizeBytes": size},
    )
    assert r.status_code == 201, r.text
    return r.json()


def _policy(init: dict) -> dict:
    return json.loads(base64.b64decode(init["uploadFields"]["policy"]))


def _exists(key: str) -> bool:
    try:
        get_storage().head(key)
        return True
    except ObjectNotFound:
        return False


def _jpeg_bytes(size: int) -> bytes:
    """JPEG-Magic + Fuellbytes in genau dieser Groesse (confirm prueft nur
    Groesse und Anfangsbytes)."""
    head = b"\xff\xd8\xff\xe0"
    return head + b"x" * (size - len(head))


async def _row(db_session, image_id: str) -> Image | None:
    db_session.expire_all()
    return (
        await db_session.execute(select(Image).where(Image.id == UUID(image_id)))
    ).scalar_one_or_none()


# ---------- Upload-Policy ----------


async def test_upload_policy_gilt_hoechstens_300_sekunden(client, user_a):
    init = await _init(client, user_a["headers"], 1024)
    assert init["expiresIn"] <= 300
    expiration = datetime.fromisoformat(_policy(init)["expiration"].replace("Z", "+00:00"))
    assert expiration - datetime.now(timezone.utc) <= timedelta(seconds=305)


async def test_upload_policy_verlangt_mindestgroesse_nahe_der_ankuendigung(client, user_a):
    from app.storage import UPLOAD_SIZE_TOLERANCE_BYTES

    size = 300_000
    init = await _init(client, user_a["headers"], size)
    ranges = [
        c for c in _policy(init)["conditions"]
        if isinstance(c, list) and c[0] == "content-length-range"
    ]
    assert ranges == [["content-length-range", size - UPLOAD_SIZE_TOLERANCE_BYTES, size]]
    # Winziger Body mit derselben Policy: S3 lehnt ab.
    tiny = post_presigned(
        init["uploadUrl"], init["uploadFields"], _jpeg_bytes(100), "image/jpeg"
    )
    assert tiny.status_code == 400, tiny.text
    # Exakte Groesse geht durch.
    upload_via_init(init, _jpeg_bytes(size), "image/jpeg")


async def test_confirm_lehnt_deutlich_kleineres_objekt_ab(client, user_a, db_session):
    """Policy umgangen (Objekt direkt im Staging): confirm prueft selbst."""
    size = 300_000
    init = await _init(client, user_a["headers"], size)
    storage = get_storage()
    staging = init["uploadFields"]["key"]
    storage._client.put_object(Bucket=storage.bucket, Key=staging, Body=_jpeg_bytes(64))

    r = await client.post(
        f"/api/v1/images/{init['id']}/confirm", headers=user_a["headers"]
    )
    assert r.status_code == 400, r.text
    assert "kleiner als angekündigt" in r.json()["detail"]
    assert await _row(db_session, init["id"]) is None
    assert not _exists(staging)


async def test_confirm_akzeptiert_kleine_abweichung(client, user_a):
    init = await _init(client, user_a["headers"], 2000)
    upload_via_init(init, _jpeg_bytes(1500), "image/jpeg")
    r = await client.post(
        f"/api/v1/images/{init['id']}/confirm", headers=user_a["headers"]
    )
    assert r.status_code == 200, r.text
    assert r.json()["sizeBytes"] == 1500


async def test_confirm_lehnt_failed_row_ab(client, user_a, db_session):
    """failed-Rows (abgebrochenes DELETE) duerfen nicht wieder ready werden —
    das umginge die Kontingentpruefung aus init."""
    init = await _init(client, user_a["headers"], 64)
    upload_via_init(init, _jpeg_bytes(64), "image/jpeg")
    await db_session.execute(
        update(Image).where(Image.id == UUID(init["id"])).values(upload_state="failed")
    )
    await db_session.commit()

    r = await client.post(
        f"/api/v1/images/{init['id']}/confirm", headers=user_a["headers"]
    )
    assert r.status_code == 409, r.text
    row = await _row(db_session, init["id"])
    assert row is not None and row.upload_state == "failed"


async def test_erneutes_confirm_raeumt_spaeten_staging_rest(client, user_a):
    jpeg = _jpeg_bytes(64)
    init = await _init(client, user_a["headers"], len(jpeg))
    upload_via_init(init, jpeg, "image/jpeg")
    ok = await client.post(
        f"/api/v1/images/{init['id']}/confirm", headers=user_a["headers"]
    )
    assert ok.status_code == 200
    # Spaeter POST mit der noch gueltigen Policy.
    upload_via_init(init, jpeg, "image/jpeg")
    staging = init["uploadFields"]["key"]
    assert _exists(staging)

    again = await client.post(
        f"/api/v1/images/{init['id']}/confirm", headers=user_a["headers"]
    )
    assert again.status_code == 200
    assert not _exists(staging)


# ---------- Janitor: Staging ----------


async def _user_row(db_session, user_info):
    from app.models import User

    return (
        await db_session.execute(select(User).where(User.id == UUID(user_info["user"]["id"])))
    ).scalar_one()


async def test_sweep_loescht_frisches_staging_ohne_db_row_sofort(
    client, user_a, db_session
):
    from app.janitor import sweep_stale_staging

    user = await _user_row(db_session, user_a)
    storage = get_storage()
    orphan = storage.make_staging_key(user.id, uuid4())
    storage._client.put_object(Bucket=storage.bucket, Key=orphan, Body=b"x")

    result = await sweep_stale_staging(db_session, storage)

    assert result.deleted == 1
    assert not _exists(orphan)


async def test_sweep_loescht_frischen_staging_rest_eines_bestaetigten_bildes(
    client, user_a, db_session
):
    from app.janitor import sweep_stale_staging

    image_id = await upload_image(client, user_a["headers"])
    storage = get_storage()
    staging = f"{user_a['user']['id']}/staging/{image_id}"
    storage._client.put_object(Bucket=storage.bucket, Key=staging, Body=b"late")

    await sweep_stale_staging(db_session, storage)

    assert not _exists(staging)


async def test_sweep_laesst_staging_offener_uploads_stehen(client, user_a, db_session):
    from app.janitor import sweep_stale_staging

    init = await _init(client, user_a["headers"], 64)
    upload_via_init(init, _jpeg_bytes(64), "image/jpeg")

    result = await sweep_stale_staging(db_session, get_storage())

    assert result.deleted == 0
    assert _exists(init["uploadFields"]["key"])


# ---------- GET /images: offset ----------


@pytest.mark.parametrize("offset", [10_001, 10**19])
async def test_list_images_offset_ist_begrenzt(client, user_a, offset):
    r = await client.get(
        f"/api/v1/images?offset={offset}", headers=user_a["headers"]
    )
    assert r.status_code == 422, r.text


async def test_list_images_offset_an_der_grenze_ist_erlaubt(client, user_a):
    r = await client.get("/api/v1/images?offset=10000", headers=user_a["headers"])
    assert r.status_code == 200, r.text
    assert r.json() == []


# ---------- DELETE /images ----------


async def test_delete_committet_soft_state_vor_dem_s3_delete(
    client, user_a, db_session, monkeypatch
):
    """Erst 'failed' committen, dann S3 loeschen: scheitert danach der
    finale Commit, bleibt keine 'ready'-Row ohne Original, sondern eine
    'failed'-Row, die der Janitor wegraeumt."""
    image_id = await upload_image(client, user_a["headers"])
    storage = get_storage()
    events: list[str] = []
    real_commit = db_session.commit
    real_delete = storage.delete

    async def _commit():
        events.append("commit")
        await real_commit()

    def _delete(key: str) -> None:
        events.append(f"s3:{key.split('/')[1]}")
        real_delete(key)

    monkeypatch.setattr(db_session, "commit", _commit)
    monkeypatch.setattr(storage, "delete", _delete)

    r = await client.delete(f"/api/v1/images/{image_id}", headers=user_a["headers"])
    assert r.status_code == 204, r.text
    s3 = events.index("s3:originals")
    assert events.index("commit") < s3
    assert "commit" in events[s3:]
    monkeypatch.undo()
    assert await _row(db_session, image_id) is None


async def test_delete_mit_fehlendem_finalen_commit_hinterlaesst_failed_row(
    client, user_a, db_session, monkeypatch
):
    image_id = await upload_image(client, user_a["headers"])
    real_commit = db_session.commit
    calls = {"n": 0}

    async def _commit():
        calls["n"] += 1
        if calls["n"] >= 2:
            raise RuntimeError("DB weg")
        await real_commit()

    monkeypatch.setattr(db_session, "commit", _commit)
    with pytest.raises(RuntimeError):
        await client.delete(f"/api/v1/images/{image_id}", headers=user_a["headers"])
    monkeypatch.undo()
    await db_session.rollback()
    row = await _row(db_session, image_id)
    assert row is not None
    assert row.upload_state == "failed"


# ---------- Janitor: verwaiste Derivate ----------


async def test_janitor_loescht_verwaiste_vorschaubilder_und_vorschauen(
    client, user_a, db_session
):
    from app.janitor import sweep_orphan_derivatives

    user = await _user_row(db_session, user_a)
    storage = get_storage()
    image_id = await upload_image(client, user_a["headers"])
    # Referenzierter Satz bleibt.
    thumb, preview = storage.make_thumb_keys(user.id, UUID(image_id))
    for key in (thumb, preview):
        storage.put_bytes(key, make_jpeg(8, 8), "image/jpeg")
    await db_session.execute(
        update(Image)
        .where(Image.id == UUID(image_id))
        .values(thumb_key=thumb, preview_key=preview)
    )
    # Verwaist: Satz eines geloeschten Bildes + Marketplace-Vorschau ohne Preset.
    orphan_thumbs = storage.make_thumb_keys(user.id, uuid4())
    orphan_preview = storage.make_preview_key(user.id, uuid4())
    for key in (*orphan_thumbs, orphan_preview):
        storage.put_bytes(key, make_jpeg(8, 8), "image/jpeg")
    await db_session.commit()

    later = datetime.now(timezone.utc) + timedelta(hours=2)
    result = await sweep_orphan_derivatives(db_session, storage, now=later)

    assert result.deleted == 3
    assert _exists(thumb) and _exists(preview)
    for key in (*orphan_thumbs, orphan_preview):
        assert not _exists(key)


async def test_janitor_laesst_frische_derivate_stehen(client, user_a, db_session):
    """Ein Vorschaubild-Upload schreibt S3 vor dem Commit — frische,
    (noch) unreferenzierte Objekte bleiben stehen."""
    from app.janitor import sweep_orphan_derivatives

    user = await _user_row(db_session, user_a)
    storage = get_storage()
    fresh = storage.make_thumb_keys(user.id, uuid4())[0]
    storage.put_bytes(fresh, make_jpeg(8, 8), "image/jpeg")

    result = await sweep_orphan_derivatives(db_session, storage)

    assert result.deleted == 0
    assert _exists(fresh)


async def test_janitor_laesst_referenzierte_marketplace_vorschau_stehen(
    client, user_a, db_session
):
    from app.janitor import sweep_orphan_derivatives
    from tests.test_review_preview import _preset_body

    image_id = await upload_image(client, user_a["headers"])
    r = await client.post(
        "/api/v1/presets", headers=user_a["headers"], json=_preset_body("Orph", image_id)
    )
    assert r.status_code == 201, r.text
    preset = (
        await db_session.execute(select(Preset).where(Preset.id == UUID(r.json()["id"])))
    ).scalar_one()
    assert preset.preview_key

    later = datetime.now(timezone.utc) + timedelta(hours=2)
    await sweep_orphan_derivatives(db_session, get_storage(), now=later)

    assert _exists(preset.preview_key)
