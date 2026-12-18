"""Test-Helper: veroeffentlichte Marketplace-Presets direkt per ORM anlegen.

Seit N9 gibt es kein privates Preset-CRUD mehr; Tests, die ein Preset im
Marketplace brauchen, legen es hier an (Veroeffentlichen per API kommt mit
dem Publish-Endpunkt).
"""
from __future__ import annotations

import hashlib
from datetime import datetime, timezone
from uuid import UUID

from app.models import Preset, PresetPreview
from tests.images import make_jpeg

BODY = {"adjustments": {"exposure": 0.0}, "masks": [], "geometry": None}


async def seed_preset(
    db_session,
    user_id: str | UUID,
    name: str = "Seed",
    *,
    status: str = "public",
    genre: str | None = "other",
    description: str | None = "Ein Preset aus dem Test.",
    with_preview: bool = False,
    published_at: datetime | None = None,
) -> Preset:
    preset = Preset(
        user_id=UUID(str(user_id)),
        name=name,
        status=status,
        genre=genre,
        description=description,
        body=dict(BODY),
        schema_version=1,
        groups=["tone"],
        published_at=published_at or datetime.now(timezone.utc),
    )
    db_session.add(preset)
    await db_session.flush()
    if with_preview:
        jpeg = make_jpeg(32, 24)
        db_session.add(
            PresetPreview(
                preset_id=preset.id,
                jpeg=jpeg,
                sha256=hashlib.sha256(jpeg).digest(),
                width=32,
                height=24,
            )
        )
    await db_session.commit()
    await db_session.refresh(preset)
    return preset
