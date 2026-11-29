"""Security-Audit 2026-11: Edit-State mit Revision statt „last write wins".

GET liefert `revision` (+ ETag), PUT verlangt die erwartete Revision
(`?revision=` oder `If-Match`) und antwortet bei Abweichung mit 409. Ein
veralteter Tab ueberschreibt so weder ein zweites Geraet noch Batch-Apply.
"""
from __future__ import annotations

import pytest

from tests.images import upload_image
from tests.test_review_preview import ZERO_ADJ


STATE_A = {"adjustments": {"exposure": 0.1}}
STATE_B = {"adjustments": {"exposure": 0.9}}


def _edit_url(image_id: str, revision: int | None = None) -> str:
    url = f"/api/v1/images/{image_id}/edit"
    return url if revision is None else f"{url}?revision={revision}"


async def test_erster_put_mit_revision_0_legt_revision_1_an(client, user_a):
    image_id = await upload_image(client, user_a["headers"])
    put = await client.put(_edit_url(image_id, 0), headers=user_a["headers"], json=STATE_A)
    assert put.status_code == 200, put.text
    assert put.json() == {"revision": 1}
    assert put.headers["etag"] == '"1"'

    got = await client.get(_edit_url(image_id), headers=user_a["headers"])
    assert got.status_code == 200
    assert got.json()["revision"] == 1
    assert got.headers["etag"] == '"1"'


async def test_put_ohne_revision_gibt_428(client, user_a):
    image_id = await upload_image(client, user_a["headers"])
    put = await client.put(_edit_url(image_id), headers=user_a["headers"], json=STATE_A)
    assert put.status_code == 428, put.text


async def test_put_mit_aktueller_revision_zaehlt_hoch(client, user_a):
    image_id = await upload_image(client, user_a["headers"])
    await client.put(_edit_url(image_id, 0), headers=user_a["headers"], json=STATE_A)
    put = await client.put(_edit_url(image_id, 1), headers=user_a["headers"], json=STATE_B)
    assert put.status_code == 200, put.text
    assert put.json()["revision"] == 2
    got = await client.get(_edit_url(image_id), headers=user_a["headers"])
    assert got.json()["adjustments"]["exposure"] == 0.9


async def test_veralteter_put_gibt_409_und_aendert_nichts(client, user_a):
    image_id = await upload_image(client, user_a["headers"])
    await client.put(_edit_url(image_id, 0), headers=user_a["headers"], json=STATE_A)
    await client.put(_edit_url(image_id, 1), headers=user_a["headers"], json=STATE_A)
    # Zweiter Tab kennt noch Revision 1.
    stale = await client.put(_edit_url(image_id, 1), headers=user_a["headers"], json=STATE_B)
    assert stale.status_code == 409, stale.text
    assert stale.headers["etag"] == '"2"'
    got = await client.get(_edit_url(image_id), headers=user_a["headers"])
    assert got.json()["adjustments"]["exposure"] == 0.1
    assert got.json()["revision"] == 2


async def test_revision_0_bei_vorhandenem_stand_gibt_409(client, user_a):
    image_id = await upload_image(client, user_a["headers"])
    await client.put(_edit_url(image_id, 0), headers=user_a["headers"], json=STATE_A)
    again = await client.put(_edit_url(image_id, 0), headers=user_a["headers"], json=STATE_B)
    assert again.status_code == 409, again.text


async def test_if_match_header_wird_akzeptiert(client, user_a):
    image_id = await upload_image(client, user_a["headers"])
    first = await client.put(
        _edit_url(image_id), headers={**user_a["headers"], "If-Match": '"0"'}, json=STATE_A
    )
    assert first.status_code == 200, first.text
    second = await client.put(
        _edit_url(image_id), headers={**user_a["headers"], "If-Match": 'W/"1"'}, json=STATE_B
    )
    assert second.status_code == 200, second.text
    stale = await client.put(
        _edit_url(image_id), headers={**user_a["headers"], "If-Match": '"1"'}, json=STATE_A
    )
    assert stale.status_code == 409


async def test_ungueltiger_if_match_gibt_400(client, user_a):
    image_id = await upload_image(client, user_a["headers"])
    r = await client.put(
        _edit_url(image_id), headers={**user_a["headers"], "If-Match": "*"}, json=STATE_A
    )
    assert r.status_code == 400, r.text


async def test_batch_apply_zaehlt_revision_hoch(client, user_a):
    """Batch-Apply aendert den Stand -> ein Tab mit alter Revision bekommt
    409 statt das Ergebnis zu ueberschreiben."""
    image_id = await upload_image(client, user_a["headers"])
    fresh = await upload_image(client, user_a["headers"])
    await client.put(_edit_url(image_id, 0), headers=user_a["headers"], json=STATE_A)
    preset = await client.post(
        "/api/v1/presets",
        headers=user_a["headers"],
        json={"name": "Rev", "adjustments": {**ZERO_ADJ, "exposure": 0.5}},
    )
    assert preset.status_code == 201, preset.text
    applied = await client.post(
        f"/api/v1/presets/{preset.json()['id']}/apply",
        headers=user_a["headers"],
        json={"imageIds": [image_id, fresh], "groups": ["tone"]},
    )
    assert applied.status_code == 200, applied.text

    got = await client.get(_edit_url(image_id), headers=user_a["headers"])
    assert got.json()["revision"] == 2
    # Neu angelegter Stand beginnt bei 1.
    got_fresh = await client.get(_edit_url(fresh), headers=user_a["headers"])
    assert got_fresh.json()["revision"] == 1
    stale = await client.put(_edit_url(image_id, 1), headers=user_a["headers"], json=STATE_B)
    assert stale.status_code == 409


async def _rev_preset(client, user) -> str:
    preset = await client.post(
        "/api/v1/presets",
        headers=user["headers"],
        json={"name": "Race", "adjustments": {**ZERO_ADJ, "exposure": 0.5}},
    )
    assert preset.status_code == 201, preset.text
    return preset.json()["id"]


def _hook_after_read(monkeypatch, action):
    """Fuehrt `action` genau einmal direkt nach dem Lesen der Edit-Staende im
    Batch-Apply aus — simuliert einen parallelen Request, der zwischen Lesen
    und Commit des Batches committet."""
    import app.routers.presets as presets_router

    original = presets_router._load_existing_edits
    fired = {"done": False}

    async def _wrapped(db, image_ids):
        result = await original(db, image_ids)
        if not fired["done"]:
            fired["done"] = True
            await action()
        return result

    monkeypatch.setattr(presets_router, "_load_existing_edits", _wrapped)


async def test_batch_apply_ueberschreibt_parallelen_put_nicht(
    client, user_a, monkeypatch
):
    """Lost Update: ein PUT, der nach dem Lesen des Batches committet, darf
    vom Batch nicht mit dem alten Stand ueberschrieben werden — der Batch
    antwortet 409, der PUT-Stand bleibt."""
    image_id = await upload_image(client, user_a["headers"])
    await client.put(_edit_url(image_id, 0), headers=user_a["headers"], json=STATE_A)
    preset_id = await _rev_preset(client, user_a)

    async def _parallel_put() -> None:
        r = await client.put(
            _edit_url(image_id, 1),
            headers=user_a["headers"],
            json={**STATE_A, "straightenAngle": 0.5},
        )
        assert r.status_code == 200, r.text

    _hook_after_read(monkeypatch, _parallel_put)
    applied = await client.post(
        f"/api/v1/presets/{preset_id}/apply",
        headers=user_a["headers"],
        json={"imageIds": [image_id], "groups": ["tone"]},
    )
    assert applied.status_code == 409, applied.text
    got = await client.get(_edit_url(image_id), headers=user_a["headers"])
    assert got.json()["revision"] == 2
    assert got.json()["straightenAngle"] == 0.5


async def test_batch_apply_gegen_put_revision_0_gibt_kein_500(
    client, user_a, monkeypatch
):
    """Bild ohne Stand: ein paralleler Erst-PUT (revision=0) gewinnt, der
    Batch antwortet 409 statt 500 und ueberschreibt nichts."""
    image_id = await upload_image(client, user_a["headers"])
    preset_id = await _rev_preset(client, user_a)

    async def _first_put() -> None:
        r = await client.put(
            _edit_url(image_id, 0),
            headers=user_a["headers"],
            json={**STATE_A, "straightenAngle": 0.5},
        )
        assert r.status_code == 200, r.text

    _hook_after_read(monkeypatch, _first_put)
    applied = await client.post(
        f"/api/v1/presets/{preset_id}/apply",
        headers=user_a["headers"],
        json={"imageIds": [image_id], "groups": ["tone"]},
    )
    assert applied.status_code == 409, applied.text
    got = await client.get(_edit_url(image_id), headers=user_a["headers"])
    assert got.json()["revision"] == 1
    assert got.json()["straightenAngle"] == 0.5


async def test_batch_apply_ziel_geloescht_gibt_409(
    client, user_a, monkeypatch, db_session
):
    """Zielbild wird zwischen Ownership-Check und Commit geloescht -> 409,
    kein image_edits-Eintrag."""
    from uuid import UUID

    from sqlalchemy import delete, select

    from app.models import Image, ImageEdit

    image_id = await upload_image(client, user_a["headers"])
    preset_id = await _rev_preset(client, user_a)

    async def _delete_image() -> None:
        await db_session.execute(delete(Image).where(Image.id == UUID(image_id)))
        await db_session.commit()

    _hook_after_read(monkeypatch, _delete_image)
    applied = await client.post(
        f"/api/v1/presets/{preset_id}/apply",
        headers=user_a["headers"],
        json={"imageIds": [image_id], "groups": ["tone"]},
    )
    assert applied.status_code == 409, applied.text
    rows = (
        await db_session.execute(
            select(ImageEdit).where(ImageEdit.image_id == UUID(image_id))
        )
    ).scalars().all()
    assert rows == []


@pytest.mark.parametrize("tag", ['"99999999999"', '"²"', '"2147483648"'])
async def test_if_match_ausserhalb_int4_oder_unicode_ziffer_gibt_400(
    client, user_a, tag
):
    image_id = await upload_image(client, user_a["headers"])
    r = await client.put(
        _edit_url(image_id),
        headers={**user_a["headers"], "If-Match": tag.encode("latin-1")},
        json=STATE_A,
    )
    assert r.status_code == 400, r.text


async def test_fremdes_bild_bleibt_404_auch_mit_revision(client, user_a, user_b):
    image_id = await upload_image(client, user_a["headers"])
    r = await client.put(_edit_url(image_id, 0), headers=user_b["headers"], json=STATE_A)
    assert r.status_code == 404
