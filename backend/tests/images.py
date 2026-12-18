"""Test-Helper: echte Bilddaten (Pillow)."""
from __future__ import annotations

import io

from PIL import Image


# Fake-ICC-Profil: Pillow schreibt die Bytes 1:1 als APP2-Segment.
FAKE_ICC = b"\x00\x00\x02\x0cfake-icc-profile-bytes" + b"\x00" * 64


def make_jpeg(
    width: int = 64,
    height: int = 48,
    *,
    with_metadata: bool = False,
    color: tuple[int, int, int] = (200, 120, 40),
) -> bytes:
    """Echtes JPEG. Mit with_metadata: EXIF (Make/Artist + GPS-IFD) und ICC."""
    img = Image.new("RGB", (width, height), color)
    buf = io.BytesIO()
    kwargs: dict[str, object] = {"quality": 90}
    if with_metadata:
        exif = Image.Exif()
        exif[0x010F] = "GeheimeKamera"  # Make
        exif[0x013B] = "Max Mustermann"  # Artist
        gps = exif.get_ifd(0x8825)
        gps[1] = "N"  # GPSLatitudeRef
        gps[2] = (52.0, 31.0, 12.0)  # GPSLatitude
        kwargs["exif"] = exif.tobytes()
        kwargs["icc_profile"] = FAKE_ICC
    img.save(buf, "JPEG", **kwargs)
    return buf.getvalue()


# Alle Formate, die der Dekodier-Subprozess (app/image_decode.py) kennt. Die
# API nutzt seit N9 nur noch den JPEG-Vorschaupfad; die Tests pruefen die
# Abwehr im Subprozess trotzdem fuer alle Formate.
ALL_FORMATS: tuple[str, ...] = ("JPEG", "PNG", "TIFF")


def render_jpeg(data: bytes) -> bytes:
    """Nur das JPEG aus previews.render_preview (ohne Masse)."""
    from app import previews

    return previews.render_preview(data)[0]


def decode_thumbs(
    data: bytes,
    formats: tuple[str, ...] = ("JPEG",),
    max_pixels: int = 2048 * 2048,
) -> tuple[bytes, bytes]:
    """Modus 'thumbs' des Dekodierers (400 + 1600 px), direkt ueber
    previews._run_decoder."""
    from app import previews

    small, large = previews._run_decoder(data, "thumbs", formats, 1600, max_pixels, 400)
    return small, large
