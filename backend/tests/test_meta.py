import json
from pathlib import Path

WIRE = Path(__file__).resolve().parents[2] / "schemas" / "preset-wire.json"


async def test_meta_werte(client):
    r = await client.get("/api/v1/meta")
    assert r.status_code == 200
    assert r.json() == json.loads(WIRE.read_text())
