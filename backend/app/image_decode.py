"""Abgeschotteter Bild-Dekodierer (Security-Audit 2026-11, B-1).

Angreifer-Bytes (Upload-Originale, Browser-Vorschaubilder) werden nie im
API-Prozess dekodiert: der haelt DB-, S3- und Keycloak-Secrets, und ein
Speicherfehler in libjpeg-turbo/libtiff (PYSEC-2026-4332: SIGSEGV durch
Lossless-JPEG) traefe sonst genau ihn. Stattdessen startet app.previews pro
Build einen kurzlebigen Subprozess mit diesem Modul als Skript:

    python -I app/image_decode.py   (stdin: Auftrag, stdout: JPEGs)

Der Subprozess setzt VOR dem Lesen der Bytes harte rlimits (Adressraum,
CPU-Zeit, keine Core-Dumps, keine neuen Dateien) und bekommt eine leere
Umgebung (keine Secrets). Absturz, Speicher- oder Zeitueberschreitung
enden als PreviewError im API-Prozess, nicht als toter Worker.

Bewusst ohne app.*-Importe: das Skript laeuft mit `-I` (kein CWD/
PYTHONPATH im sys.path) und braucht nur Pillow.

Protokoll:
- stdin:  eine JSON-Zeile (mode, formats, maxEdge, maxPixels, memoryLimit,
  cpuSeconds), danach die rohen Bild-Bytes bis EOF.
- stdout: pro erzeugtem JPEG 4 Byte Laenge (big endian) + Bytes.
- Exit 0 = Erfolg, EXIT_REJECTED = Quelle abgelehnt (Grund auf stderr).
"""
from __future__ import annotations

import io
import json
import sys

from PIL import Image as PILImage, ImageOps, UnidentifiedImageError


EXIT_REJECTED = 3
PREVIEW_QUALITY = 85

# JPEG-Frame-Marker (SOFn). Nur Baseline (C0), Extended Sequential (C1) und
# Progressive (C2) sind erlaubt — das, was Kameras, Handys und Browser
# (canvas.toBlob) schreiben. Lossless (C3), hierarchisch (C5-C7) und
# arithmetisch kodiert (C9-CB, CD-CF) laufen durch selten genutzte, in der
# Vergangenheit fehlerhafte Decoder-Pfade (B-1: SOF3 + draft -> Heap-Overflow).
_SOF_MARKERS = frozenset(
    {0xC0, 0xC1, 0xC2, 0xC3, 0xC5, 0xC6, 0xC7, 0xC9, 0xCA, 0xCB, 0xCD, 0xCE, 0xCF}
)
ALLOWED_SOF_MARKERS = frozenset({0xC0, 0xC1, 0xC2})
# Marker ohne Laengenfeld: TEM, RST0-7 (SOI/EOI werden gesondert behandelt).
_STANDALONE = frozenset({0x01, *range(0xD0, 0xD8)})


class DecodeRejected(ValueError):
    """Quelle ist kein verarbeitbares Bild (kaputt, zu gross, Bombe,
    unerlaubtes Format oder unerlaubter JPEG-Frame-Typ)."""


def jpeg_sof_marker(data: bytes) -> int | None:
    """Liefert den ersten SOF-Marker (0xC0..0xCF) eines JPEG-Datenstroms,
    None wenn bis zum Scan-Beginn (SOS) bzw. Dateiende keiner kommt.
    Laeuft nur ueber die Segment-Header (Laengenfelder) — APP-Segmente wie
    das EXIF-Thumbnail werden uebersprungen, nicht durchsucht."""
    if not data.startswith(b"\xff\xd8"):
        return None
    pos = 2
    n = len(data)
    while pos < n:
        if data[pos] != 0xFF:
            return None
        # Fuell-Bytes 0xFF vor dem Marker sind erlaubt.
        while pos < n and data[pos] == 0xFF:
            pos += 1
        if pos >= n:
            return None
        marker = data[pos]
        pos += 1
        if marker in _SOF_MARKERS:
            return marker
        if marker == 0xDA or marker == 0xD9:  # SOS / EOI ohne Frame-Header
            return None
        if marker in _STANDALONE or marker == 0xD8:
            continue
        if pos + 2 > n:
            return None
        length = int.from_bytes(data[pos:pos + 2], "big")
        if length < 2:
            return None
        pos += length
    return None


def check_jpeg_frame(data: bytes) -> None:
    """Wirft DecodeRejected, wenn ein JPEG keinen erlaubten Frame-Typ
    (SOF0/1/2) hat. Laeuft VOR jedem Pillow-Aufruf."""
    marker = jpeg_sof_marker(data)
    if marker not in ALLOWED_SOF_MARKERS:
        label = "kein SOF" if marker is None else f"SOF{marker - 0xC0}"
        raise DecodeRejected(f"JPEG-Frame-Typ nicht erlaubt ({label}).")


def _to_rgb(img: PILImage.Image) -> PILImage.Image:
    """Beliebigen Pillow-Modus nach RGB. Transparenz wird auf Weiss gelegt
    (sonst werden transparente PNG-Bereiche schwarz), 16-Bit-Graustufen
    (PNG/TIFF) werden auf 8 Bit skaliert statt abgeschnitten."""
    if img.mode in ("RGBA", "LA", "PA") or (
        img.mode == "P" and "transparency" in img.info
    ):
        rgba = img.convert("RGBA")
        bg = PILImage.new("RGB", rgba.size, (255, 255, 255))
        bg.paste(rgba, mask=rgba.getchannel("A"))
        return bg
    if img.mode.startswith("I;16") or img.mode == "I":
        return img.convert("I").point(lambda v: v / 256).convert("L").convert("RGB")
    return img.convert("RGB")


def decode_clean(
    data: bytes,
    formats: tuple[str, ...],
    max_edge: int,
    max_pixels: int,
) -> PILImage.Image:
    """Abgesicherter Dekodierpfad: JPEG-Frame-Typ pruefen, nur die
    angegebenen Pillow-Opener, Pixel-Grenze VOR dem Dekodieren, Orientierung
    anwenden, auf max_edge verkleinern, frisches RGB-Bild ohne info-Dict.
    Wirft DecodeRejected."""
    accepted = set(formats)
    if "JPEG" in accepted:
        accepted.add("MPO")
        if data.startswith(b"\xff\xd8"):
            check_jpeg_frame(data)
    # Pillow-eigene Bomben-Grenze (wirft ab 2x) zusaetzlich zur eigenen.
    PILImage.MAX_IMAGE_PIXELS = max_pixels
    try:
        # formats: nur explizit erlaubte Opener (L7) — kein Plugin-Zoo fuer
        # Angreifer-Bytes. Der JPEG-Opener liefert fuer Mehrbild-JPEGs (MPO,
        # z.B. iPhone) ein MpoImageFile; Frame 0 ist das Hauptbild.
        with PILImage.open(io.BytesIO(data), formats=list(formats)) as src:
            if src.format not in accepted:
                raise DecodeRejected("Quelle hat ein nicht erlaubtes Format.")
            width, height = src.size
            if width <= 0 or height <= 0 or width * height > max_pixels:
                raise DecodeRejected("Quelle hat unzulaessige Abmessungen.")
            # draft(): JPEG direkt in reduzierter Aufloesung dekodieren
            # (DCT-Skalierung) — spart Speicher bei grossen Quellen. Fuer
            # andere Formate ein No-op.
            src.draft("RGB", (max_edge, max_edge))
            img = ImageOps.exif_transpose(src)
            img = _to_rgb(img)
            img.thumbnail((max_edge, max_edge), PILImage.Resampling.LANCZOS)
            # Frisches Bild aus den reinen Pixeln: kein info-Dict (EXIF,
            # ICC, XMP, Kommentare) wandert in die Ausgabe.
            return PILImage.frombytes("RGB", img.size, img.tobytes())
    except DecodeRejected:
        raise
    except (
        UnidentifiedImageError,
        PILImage.DecompressionBombError,
        OSError,
        ValueError,
        SyntaxError,
        MemoryError,
    ) as exc:
        raise DecodeRejected(str(exc) or type(exc).__name__) from exc


def encode_jpeg(img: PILImage.Image) -> bytes:
    out = io.BytesIO()
    img.save(out, "JPEG", quality=PREVIEW_QUALITY, optimize=True)
    return out.getvalue()


def render(
    data: bytes,
    mode: str,
    formats: tuple[str, ...],
    max_edge: int,
    max_pixels: int,
    small_edge: int = 0,
) -> list[bytes]:
    """mode "preview": [JPEG max_edge]; mode "thumbs": [JPEG small_edge,
    JPEG max_edge] — einmal dekodieren, die kleine Groesse aus der grossen
    ableiten. Kleine Quellen werden nicht hochskaliert."""
    large = decode_clean(data, formats, max_edge, max_pixels)
    if mode == "preview":
        return [encode_jpeg(large)]
    if mode == "thumbs":
        small = large.copy()
        small.thumbnail((small_edge, small_edge), PILImage.Resampling.LANCZOS)
        return [encode_jpeg(small), encode_jpeg(large)]
    raise DecodeRejected(f"Unbekannter Modus {mode!r}.")


def _apply_limits(memory_limit: int, cpu_seconds: int) -> None:
    import resource

    resource.setrlimit(resource.RLIMIT_AS, (memory_limit, memory_limit))
    resource.setrlimit(resource.RLIMIT_CPU, (cpu_seconds, cpu_seconds))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    # Kein Schreiben in Dateien (stdout/stderr sind Pipes, nicht betroffen).
    resource.setrlimit(resource.RLIMIT_FSIZE, (0, 0))


def main() -> int:
    header = json.loads(sys.stdin.buffer.readline())
    _apply_limits(int(header["memoryLimit"]), int(header["cpuSeconds"]))
    # Erst nach den Limits: die Angreifer-Bytes.
    data = sys.stdin.buffer.read()
    try:
        outputs = render(
            data,
            str(header["mode"]),
            tuple(str(f) for f in header["formats"]),
            int(header["maxEdge"]),
            int(header["maxPixels"]),
            int(header.get("smallEdge", 0)),
        )
    except DecodeRejected as exc:
        sys.stderr.write(str(exc)[:500])
        return EXIT_REJECTED
    out = sys.stdout.buffer
    for blob in outputs:
        out.write(len(blob).to_bytes(4, "big"))
        out.write(blob)
    out.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main())
