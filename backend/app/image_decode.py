"""Abgeschotteter Bild-Dekodierer (Security-Audit 2026-11, B-1).

Angreifer-Bytes (Upload-Originale, Browser-Vorschaubilder) werden nie im
API-Prozess dekodiert: der haelt DB-, S3- und Keycloak-Secrets, und ein
Speicherfehler in libjpeg-turbo/libtiff (PYSEC-2026-4332: SIGSEGV durch
Lossless-JPEG) traefe sonst genau ihn. Stattdessen startet app.previews pro
Build einen kurzlebigen Subprozess mit diesem Modul als Skript:

    python -I app/image_decode.py   (stdin: Auftrag, stdout: JPEGs)

Der Subprozess setzt VOR dem Lesen der Bytes harte rlimits (Adressraum,
CPU-Zeit, keine Core-Dumps, keine neuen Dateien), versucht sich in einen
eigenen Netz-Namespace zu legen (best effort, _isolate_network) und bekommt
eine leere Umgebung (keine Secrets). Absturz, Speicher- oder Zeitueberschreitung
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
import os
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
# Zwischen SOI und SOF zulaessige Segmente (Security-Audit 2026-11, Runde 2):
# APP0-APP15, DQT, DHT, DAC, DRI, COM. Alles andere (FF 00, JPGn F0-FD,
# DNL, EXP, RSTn, TEM, zweites SOI, Bytes ausserhalb eines Segments) wird
# abgelehnt: libjpeg verwirft solche Bytes still bis zum naechsten echten
# Marker, ein Parser, der sie als Laengen-Segment liest, kann so ueber ein
# SOF3 hinweggefuehrt werden.
_PRE_FRAME_SEGMENTS = frozenset({*range(0xE0, 0xF0), 0xDB, 0xC4, 0xCC, 0xDD, 0xFE})

# TIFF-Kompressionen (Tag 259), die dekodiert werden: keine, LZW, Deflate
# (8 = Adobe, 32946 = alt), PackBits. JPEG-in-TIFF (6/7) wuerde den
# SOF-Filter umgehen, alles Weitere (CCITT, JPEG2000, WebP ...) sind selten
# genutzte libtiff-Pfade.
ALLOWED_TIFF_COMPRESSIONS = frozenset({1, 5, 8, 32946, 32773})
_TIFF_MAX_IFDS = 1024


class DecodeRejected(ValueError):
    """Quelle ist kein verarbeitbares Bild (kaputt, zu gross, Bombe,
    unerlaubtes Format oder unerlaubter JPEG-Frame-Typ)."""


def jpeg_sof_marker(data: bytes) -> int | None:
    """Liefert den ersten SOF-Marker (0xC0..0xCF) eines JPEG-Datenstroms,
    None wenn bis zum Scan-Beginn (SOS) bzw. Dateiende keiner kommt.
    Laeuft nur ueber die Segment-Header (Laengenfelder) — APP-Segmente wie
    das EXIF-Thumbnail werden uebersprungen, nicht durchsucht. Vor dem SOF
    sind nur _PRE_FRAME_SEGMENTS erlaubt, sonst DecodeRejected."""
    if not data.startswith(b"\xff\xd8"):
        return None
    pos = 2
    n = len(data)
    while pos < n:
        if data[pos] != 0xFF:
            raise DecodeRejected("JPEG-Struktur ungueltig (Bytes ausserhalb eines Segments).")
        # Fuell-Bytes 0xFF vor dem Marker sind erlaubt (libjpeg ueberspringt sie).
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
        if marker not in _PRE_FRAME_SEGMENTS:
            raise DecodeRejected(
                f"JPEG-Segment 0x{marker:02X} vor dem Frame-Header nicht erlaubt."
            )
        if pos + 2 > n:
            return None
        length = int.from_bytes(data[pos:pos + 2], "big")
        if length < 2:
            raise DecodeRejected("JPEG-Struktur ungueltig (Segmentlaenge).")
        pos += length
    return None


def check_jpeg_frame(data: bytes) -> None:
    """Wirft DecodeRejected, wenn ein JPEG keinen erlaubten Frame-Typ
    (SOF0/1/2) hat. Laeuft VOR jedem Pillow-Aufruf."""
    marker = jpeg_sof_marker(data)
    if marker not in ALLOWED_SOF_MARKERS:
        label = "kein SOF" if marker is None else f"SOF{marker - 0xC0}"
        raise DecodeRejected(f"JPEG-Frame-Typ nicht erlaubt ({label}).")


def check_tiff_compression(data: bytes) -> None:
    """Wirft DecodeRejected, wenn eine IFD der Hauptkette eine Kompression
    ausserhalb ALLOWED_TIFF_COMPRESSIONS hat, die Struktur kaputt ist
    (Offsets ausserhalb, Schleife) oder es BigTIFF ist. Fehlt Tag 259, gilt
    der TIFF-Default 1 (unkomprimiert). Kein TIFF -> nichts zu tun.
    Pillow dekodiert nur Bilder der Hauptkette (Frames per seek), SubIFDs
    und EXIF-Thumbnails nicht."""
    head = data[:4]
    if head in (b"II+\x00", b"MM\x00+"):
        raise DecodeRejected("BigTIFF wird nicht unterstuetzt.")
    if head == b"II*\x00":
        bo = "little"
    elif head == b"MM\x00*":
        bo = "big"
    else:
        return
    n = len(data)

    def u16(at: int) -> int:
        return int.from_bytes(data[at:at + 2], bo)

    def u32(at: int) -> int:
        return int.from_bytes(data[at:at + 4], bo)

    if n < 8:
        raise DecodeRejected("TIFF-Struktur ungueltig (Header).")
    offset = u32(4)
    seen: set[int] = set()
    while offset != 0:
        if offset in seen or len(seen) >= _TIFF_MAX_IFDS:
            raise DecodeRejected("TIFF-Struktur ungueltig (IFD-Schleife).")
        seen.add(offset)
        if offset + 2 > n:
            raise DecodeRejected("TIFF-Struktur ungueltig (IFD-Offset).")
        count = u16(offset)
        end = offset + 2 + 12 * count
        if end + 4 > n:
            raise DecodeRejected("TIFF-Struktur ungueltig (IFD-Laenge).")
        for i in range(count):
            entry = offset + 2 + 12 * i
            if u16(entry) != 259:
                continue
            typ, cnt = u16(entry + 2), u32(entry + 4)
            if cnt != 1 or typ not in (3, 4):
                raise DecodeRejected("TIFF-Kompression ungueltig kodiert.")
            value = u16(entry + 8) if typ == 3 else u32(entry + 8)
            if value not in ALLOWED_TIFF_COMPRESSIONS:
                raise DecodeRejected(f"TIFF-Kompression {value} nicht erlaubt.")
        offset = u32(end)


def _check_mpo_frames(src: PILImage.Image, data: bytes) -> None:
    """MPO (Mehrbild-JPEG, z.B. iPhone): jeder Frame ist ein eigener
    JPEG-Strom und wird wie Frame 0 geprueft. Ohne lesbare Frame-Offsets
    wird das MPO abgelehnt."""
    offsets = getattr(src, "_MpoImageFile__mpoffsets", None)
    if not isinstance(offsets, list) or not offsets:
        raise DecodeRejected("MPO-Frames nicht pruefbar.")
    for off in offsets:
        if not isinstance(off, int) or off < 0 or off >= len(data):
            raise DecodeRejected("MPO-Frame-Offset ungueltig.")
        frame = data[off:]
        if not frame.startswith(b"\xff\xd8"):
            raise DecodeRejected("MPO-Frame ist kein JPEG.")
        check_jpeg_frame(frame)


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
    # Strukturpruefungen VOR Pillow, unabhaengig von formats (billig).
    if data.startswith(b"\xff\xd8"):
        check_jpeg_frame(data)
    check_tiff_compression(data)
    # Pillow-eigene Bomben-Grenze (wirft ab 2x) zusaetzlich zur eigenen.
    PILImage.MAX_IMAGE_PIXELS = max_pixels
    try:
        # formats: nur explizit erlaubte Opener (L7) — kein Plugin-Zoo fuer
        # Angreifer-Bytes. Der JPEG-Opener liefert fuer Mehrbild-JPEGs (MPO,
        # z.B. iPhone) ein MpoImageFile; Frame 0 ist das Hauptbild.
        with PILImage.open(io.BytesIO(data), formats=list(formats)) as src:
            if src.format not in accepted:
                raise DecodeRejected("Quelle hat ein nicht erlaubtes Format.")
            if src.format == "MPO":
                _check_mpo_frames(src, data)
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


def _isolate_network() -> bool:
    """Best effort: eigener User- + Netz-Namespace (nur Loopback, down) fuer
    den Dekodierer, damit Code aus einem Decoder-Exploit nichts im internen
    Netz (DB, S3, Keycloak) erreicht. Braucht unprivilegierte User-
    Namespaces; im Docker-Default-Seccomp-Profil und unter Ubuntus
    AppArmor-Restriktion schlaegt das fehl -> False, der Dekodierer laeuft
    dann ohne Netz-Isolation weiter (rlimits und leere Umgebung bleiben).
    Muss vor dem Lesen der Bytes laufen, solange der Prozess single-threaded
    ist."""
    unshare = getattr(os, "unshare", None)
    if unshare is None or not hasattr(os, "CLONE_NEWUSER") or not hasattr(os, "CLONE_NEWNET"):
        return False
    try:
        unshare(os.CLONE_NEWUSER | os.CLONE_NEWNET)
    except OSError:
        return False
    return True


def _apply_limits(memory_limit: int, cpu_seconds: int) -> None:
    import resource

    resource.setrlimit(resource.RLIMIT_AS, (memory_limit, memory_limit))
    resource.setrlimit(resource.RLIMIT_CPU, (cpu_seconds, cpu_seconds))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    # Kein Schreiben in Dateien (stdout/stderr sind Pipes, nicht betroffen).
    resource.setrlimit(resource.RLIMIT_FSIZE, (0, 0))


def main() -> int:
    header = json.loads(sys.stdin.buffer.readline())
    _isolate_network()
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
