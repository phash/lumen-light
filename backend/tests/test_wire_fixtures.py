"""Schluessel der Antworten == Schluessel der Vertrags-Fixtures (schemas/fixtures/marketplace)."""
import json
from pathlib import Path

from tests.seed import seed_preset

FIX = Path(__file__).resolve().parents[2] / "schemas" / "fixtures" / "marketplace"


def _keys(v, prefix=""):
    """Rekursive Schluesselmenge; body-Inneres wird nicht verglichen (PresetBody-Vertrag der App)."""
    out = set()
    if isinstance(v, dict):
        for k, x in v.items():
            out.add(prefix + k)
            if k != "body":
                out |= _keys(x, prefix + k + ".")
    return out


def _fix(name):
    return json.loads((FIX / name).read_text())


async def test_wire_fixtures_schluessel(client, user_a, db_session):
    p = await seed_preset(db_session, user_a["user"]["id"], "w", with_preview=True)
    lst = (await client.get("/api/v1/marketplace/presets")).json()
    assert set(lst) == set(_fix("list.json"))
    assert _keys(lst["items"][0]) == _keys(_fix("list.json")["items"][0])
    det = (await client.get(f"/api/v1/marketplace/presets/{p.id}")).json()
    assert _keys(det) == _keys(_fix("detail.json"))
    dl = (await client.get(f"/api/v1/marketplace/presets/{p.id}/download")).json()
    assert _keys(dl) == _keys(_fix("download.json"))
