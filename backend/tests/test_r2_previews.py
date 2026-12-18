"""Review 2026-11 r2 / N9: Marketplace-Vorschau — Speicher-DoS (M1),
Formate (L6/L7), Ergebnis mit Massen fuer preset_previews."""
from __future__ import annotations

import io
import threading

import pytest
from PIL import Image as PILImage

from app import previews
from tests.images import FAKE_ICC, make_jpeg, render_jpeg


# ---------- render_preview (reine Unit-Tests) ----------


def _jpeg_with_orientation(width: int, height: int, orientation: int) -> bytes:
    img = PILImage.new("RGB", (width, height), (10, 200, 30))
    exif = PILImage.Exif()
    exif[0x0112] = orientation
    buf = io.BytesIO()
    img.save(buf, "JPEG", exif=exif.tobytes())
    return buf.getvalue()


def _open(data: bytes) -> PILImage.Image:
    img = PILImage.open(io.BytesIO(data))
    img.load()
    return img


def test_exif_orientierung_6_wird_angewendet():
    out = _open(render_jpeg(_jpeg_with_orientation(2000, 1000, 6)))
    # Drehung um 90 Grad: 1000x2000, dann auf 1600 lange Kante verkleinert.
    assert out.size == (800, 1600)
    assert len(out.getexif()) == 0


def test_cmyk_jpeg_wird_rgb_ohne_icc():
    img = PILImage.new("CMYK", (120, 80), (0, 100, 200, 0))
    buf = io.BytesIO()
    img.save(buf, "JPEG", icc_profile=FAKE_ICC)
    out = _open(render_jpeg(buf.getvalue()))
    assert out.mode == "RGB"
    assert "icc_profile" not in out.info


def test_png_wird_abgelehnt():
    buf = io.BytesIO()
    PILImage.new("RGB", (20, 20)).save(buf, "PNG")
    with pytest.raises(previews.PreviewError):
        previews.render_preview(buf.getvalue())


def test_kleines_bild_wird_nicht_hochskaliert():
    out = _open(render_jpeg(make_jpeg(500, 300)))
    assert out.size == (500, 300)


def test_header_mit_riesigen_abmessungen_wird_ohne_monkeypatch_abgelehnt():
    data = bytearray(make_jpeg(16, 16))
    sof = data.find(b"\xff\xc0")
    assert sof != -1
    # SOF0: Marker(2) Laenge(2) Praezision(1) Hoehe(2) Breite(2)
    data[sof + 5:sof + 7] = (20000).to_bytes(2, "big")
    data[sof + 7:sof + 9] = (20000).to_bytes(2, "big")
    with pytest.raises(previews.PreviewError):
        previews.render_preview(bytes(data))


def test_mpo_wird_akzeptiert_und_nutzt_erstes_bild():
    first = PILImage.new("RGB", (300, 200), (255, 0, 0))
    second = PILImage.new("RGB", (300, 200), (0, 0, 255))
    buf = io.BytesIO()
    first.save(buf, "MPO", save_all=True, append_images=[second])
    assert _open(buf.getvalue()).format == "MPO"
    out = _open(render_jpeg(buf.getvalue()))
    assert out.format == "JPEG"
    assert out.size == (300, 200)
    px = out.convert("RGB").getpixel((10, 10))
    assert isinstance(px, tuple)
    assert px[0] > 200 and px[2] < 60


def test_decompression_bomb_grenze_ist_global_gesetzt():
    assert PILImage.MAX_IMAGE_PIXELS == previews.MAX_SOURCE_PIXELS


def test_render_preview_liefert_jpeg_und_masse():
    jpeg, width, height = previews.render_preview(make_jpeg(2400, 1200, with_metadata=True))
    out = _open(jpeg)
    assert (width, height) == out.size == (1600, 800)
    assert len(out.getexif()) == 0
    assert "icc_profile" not in out.info


def test_jpeg_size_liest_frame_header():
    assert previews.jpeg_size(make_jpeg(37, 21)) == (37, 21)
    with pytest.raises(previews.PreviewError):
        previews.jpeg_size(b"\xff\xd8\xff\xd9")


def test_build_ist_prozessweit_begrenzt(monkeypatch):
    sem = threading.BoundedSemaphore(1)
    sem.acquire()
    monkeypatch.setattr(previews, "_BUILD_SEMAPHORE", sem)
    monkeypatch.setattr(previews, "BUILD_SLOT_TIMEOUT_SECONDS", 0.01)
    with pytest.raises(previews.PreviewBusy):
        previews.build_preview(make_jpeg(16, 16))
    sem.release()
