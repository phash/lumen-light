"""Security-Audit 2026-11, B-1: Bild-Dekodierung abgeschottet.

- JPEGs mit anderem Frame-Typ als SOF0/1/2 (z.B. Lossless SOF3) werden VOR
  dem Dekodieren abgelehnt (PYSEC-2026-4332: SIGSEGV in libjpeg-turbo).
- Pillow dekodiert in einem kurzlebigen Subprozess mit rlimit und ohne
  Umgebungsvariablen; ein Absturz dort ist ein PreviewError, kein toter
  API-Worker.
"""
from __future__ import annotations

import io
import os
import shutil
import subprocess
import sys

import pytest
from PIL import Image as PILImage

from app import image_decode, previews
from tests.images import make_jpeg, upload_image
from tests.test_review_preview import _preset_body


def _sof3_jpeg() -> bytes:
    """Baseline-JPEG, dessen Frame-Marker auf SOF3 (lossless) umgeschrieben
    ist — der Header gleicht dann einer cjpeg-lossless-Datei."""
    data = bytearray(make_jpeg(64, 48))
    sof = data.find(b"\xff\xc0")
    assert sof != -1
    data[sof + 1] = 0xC3
    return bytes(data)


def _progressive_jpeg() -> bytes:
    buf = io.BytesIO()
    PILImage.new("RGB", (80, 60), (1, 2, 3)).save(buf, "JPEG", progressive=True)
    return buf.getvalue()


def test_pillow_ist_mindestens_13():
    """Pillow < 13 hat 67 bekannte Schwachstellen (pip-audit, B-1)."""
    import PIL

    major = int(PIL.__version__.split(".")[0])
    assert major >= 13, PIL.__version__


# ---------- SOF-Filter ----------


def test_sof_parser_erkennt_baseline_progressive_und_sof3():
    assert image_decode.jpeg_sof_marker(make_jpeg(16, 16)) == 0xC0
    assert image_decode.jpeg_sof_marker(_progressive_jpeg()) == 0xC2
    assert image_decode.jpeg_sof_marker(_sof3_jpeg()) == 0xC3


def test_sof_parser_ueberspringt_app_segmente_mit_metadaten():
    # EXIF + ICC liegen als APP1/APP2 vor dem Frame-Header.
    assert image_decode.jpeg_sof_marker(make_jpeg(16, 16, with_metadata=True)) == 0xC0


def test_jpeg_ohne_frame_header_wird_abgelehnt():
    with pytest.raises(image_decode.DecodeRejected, match="kein SOF"):
        image_decode.check_jpeg_frame(b"\xff\xd8\xff\xda\x00\x02")


def test_sof3_jpeg_wird_in_der_vorschau_vor_dem_dekodieren_abgelehnt():
    with pytest.raises(previews.PreviewError, match="SOF3"):
        previews.render_preview(_sof3_jpeg())


def test_sof3_jpeg_wird_bei_vorschaubildern_abgelehnt():
    for formats in (previews.THUMB_UPLOAD_FORMATS, previews.THUMB_BACKFILL_FORMATS):
        with pytest.raises(previews.PreviewError, match="SOF3"):
            previews.render_thumbnails(_sof3_jpeg(), formats)


def test_progressive_jpeg_bleibt_erlaubt():
    out = PILImage.open(io.BytesIO(previews.render_preview(_progressive_jpeg())))
    assert out.size == (80, 60)


@pytest.mark.skipif(shutil.which("cjpeg") is None, reason="cjpeg nicht installiert")
def test_echtes_lossless_jpeg_aus_cjpeg_wird_abgelehnt(tmp_path):
    src = tmp_path / "src.ppm"
    PILImage.new("RGB", (64, 64), (40, 80, 120)).save(src, "PPM")
    data = subprocess.run(
        ["cjpeg", "-lossless", "1", str(src)], capture_output=True, check=True
    ).stdout
    assert image_decode.jpeg_sof_marker(data) == 0xC3
    with pytest.raises(previews.PreviewError, match="SOF3"):
        previews.render_preview(data)


async def test_sof3_jpeg_als_marketplace_vorschau_gibt_400(client, user_a):
    image_id = await upload_image(client, user_a["headers"], data=_sof3_jpeg())
    r = await client.post(
        "/api/v1/presets", headers=user_a["headers"], json=_preset_body("Sof3", image_id)
    )
    assert r.status_code == 400, r.text
    assert "Vorschaubild ungültig" in r.json()["detail"]


# ---------- Subprozess ----------


def test_absturz_des_dekodierers_wird_zu_preview_error(monkeypatch):
    """Ein SIGSEGV im Dekodierer trifft nur den Subprozess."""
    crash = [
        sys.executable,
        "-c",
        "import os, signal; os.kill(os.getpid(), signal.SIGSEGV)",
    ]
    monkeypatch.setattr(previews, "_worker_command", lambda: crash)
    with pytest.raises(previews.PreviewError, match="abgebrochen"):
        previews.render_preview(make_jpeg(16, 16))
    # Der Testprozess lebt weiter und kann normal rendern.
    monkeypatch.undo()
    assert previews.render_preview(make_jpeg(16, 16))[:3] == b"\xff\xd8\xff"


def test_dekodierer_bekommt_keine_umgebungsvariablen(monkeypatch):
    """Secrets aus der API-Umgebung (DB, S3, Keycloak) landen nicht im
    Prozess, der Angreifer-Bytes parst."""
    monkeypatch.setenv("LUMEN_TEST_GEHEIMNIS", "geheim")
    assert os.environ["LUMEN_TEST_GEHEIMNIS"] == "geheim"
    probe = [
        sys.executable,
        "-c",
        "import os, sys; sys.stderr.write('ENV=' + ','.join(sorted(os.environ))); sys.exit(3)",
    ]
    monkeypatch.setattr(previews, "_worker_command", lambda: probe)
    with pytest.raises(previews.PreviewError) as exc:
        previews.render_preview(make_jpeg(16, 16))
    assert "ENV=" in str(exc.value)
    assert "LUMEN_TEST_GEHEIMNIS" not in str(exc.value)


def test_speicherlimit_des_dekodierers_greift(monkeypatch):
    """RLIMIT_AS: ein Bild, dessen Pixel nicht ins Limit passen, wird
    abgelehnt; kleine Bilder gehen unter demselben Limit durch."""
    monkeypatch.setattr(previews, "DECODE_MEMORY_LIMIT_BYTES", 320 * 1024 * 1024)
    small, _ = previews.render_thumbnails(make_jpeg(64, 48))
    assert small[:3] == b"\xff\xd8\xff"

    buf = io.BytesIO()
    # 9000 x 9000 RGBA = 324 MB allein fuer die dekodierten Pixel.
    PILImage.new("RGBA", (9000, 9000), (1, 2, 3, 4)).save(buf, "PNG", compress_level=1)
    with pytest.raises(previews.PreviewError):
        previews.render_thumbnails(
            buf.getvalue(), previews.THUMB_BACKFILL_FORMATS, previews.MAX_SOURCE_PIXELS
        )


def test_zeitlimit_des_dekodierers_greift(monkeypatch):
    hang = [sys.executable, "-c", "import time; time.sleep(30)"]
    monkeypatch.setattr(previews, "_worker_command", lambda: hang)
    monkeypatch.setattr(previews, "DECODE_TIMEOUT_SECONDS", 0.5)
    with pytest.raises(previews.PreviewError, match="zu lange"):
        previews.render_preview(make_jpeg(16, 16))
