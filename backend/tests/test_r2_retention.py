"""Review 2026-11 r2: Retention der Marketplace-Meldungen (N9: status)."""
from __future__ import annotations

from datetime import datetime, timedelta, timezone
from uuid import uuid4

from sqlalchemy import select

from app.config import settings
from app.janitor import REPORT_AUTOHIDE_THRESHOLD, prune_retention
from app.models import Preset, PresetReport
from tests.seed import seed_preset


async def _report(db_session, preset: Preset, *, age_days: int) -> PresetReport:
    rep = PresetReport(preset_id=preset.id, reporter_user_id=None, reason=f"r-{uuid4().hex[:6]}")
    db_session.add(rep)
    await db_session.flush()
    rep.created_at = datetime.now(timezone.utc) - timedelta(days=age_days)
    return rep


async def test_report_retention_nur_fuer_nicht_oeffentliche_unmoderierte_presets(
    user_a, db_session
):
    """Meldungen oeffentlicher Presets bleiben (sonst koennte derselbe User
    nach dem Prune erneut melden, der Zaehler stiege), ebenso Meldungen
    auto-versteckter Presets (Moderationsgrundlage)."""
    uid = user_a["user"]["id"]
    age = settings.report_retention_days + 5
    public = await seed_preset(db_session, uid, "RepPub")
    hidden = await seed_preset(db_session, uid, "RepHidden", status="hidden")
    withdrawn = await seed_preset(db_session, uid, "RepWithdrawn", status="withdrawn")
    public.report_count = 1
    hidden.report_count = REPORT_AUTOHIDE_THRESHOLD
    withdrawn.report_count = 1
    await db_session.flush()
    rep_public = await _report(db_session, public, age_days=age)
    rep_hidden = await _report(db_session, hidden, age_days=age)
    rep_withdrawn = await _report(db_session, withdrawn, age_days=age)
    await db_session.commit()

    await prune_retention(db_session)
    ids = {r.id for r in (await db_session.execute(select(PresetReport))).scalars()}
    assert rep_public.id in ids
    assert rep_hidden.id in ids
    assert rep_withdrawn.id not in ids
