"""Request-Body-Limit (Security-Review 2026-10): 413 statt unbegrenztem
Parsen grosser Bodies. Das Limit greift als Middleware vor jeder Route."""
from __future__ import annotations

from collections.abc import AsyncIterator

# Eine POST-Route, die es nach N9 gibt (Melden); die ID ist egal, die
# Middleware lehnt vor dem Routing ab.
REPORT_URL = "/api/v1/marketplace/presets/00000000-0000-0000-0000-000000000000/report"


async def test_zu_grosser_content_length_gibt_413(client, user_a, monkeypatch):
    from app.config import settings

    big = b'{"reason":"' + b"a" * (2 * 1024 * 1024) + b'"}'
    r = await client.post(
        REPORT_URL,
        headers={**user_a["headers"], "Content-Type": "application/json"},
        content=big,
    )
    assert r.status_code == 413, r.text
    assert r.json() == {"detail": {"code": "too_large", "message": "Die Anfrage ist zu groß."}}
    assert settings.max_request_body_bytes < len(big)


async def test_zu_grosser_chunked_body_gibt_413(client, user_a):
    async def _chunks() -> AsyncIterator[bytes]:
        yield b'{"reason":"'
        for _ in range(40):
            yield b"a" * 65536
        yield b'"}'

    r = await client.post(
        REPORT_URL,
        headers={**user_a["headers"], "Content-Type": "application/json"},
        content=_chunks(),
    )
    assert r.status_code == 413, r.text
    assert r.json() == {"detail": {"code": "too_large", "message": "Die Anfrage ist zu groß."}}


async def test_normaler_body_bleibt_erlaubt(client, user_a):
    r = await client.patch(
        "/api/v1/auth/me/profile",
        headers=user_a["headers"],
        json={"bio": "klein"},
    )
    assert r.status_code == 200, r.text
