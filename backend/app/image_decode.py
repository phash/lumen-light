"""Abgeschotteter Bild-Dekodierer (Security-Audit 2026-11, B-1).

Angreifer-Bytes (Upload-Originale, Browser-Vorschaubilder) werden nie im
API-Prozess dekodiert: der haelt DB-, S3- und Keycloak-Secrets, und ein
Speicherfehler in libjpeg-turbo/libtiff (PYSEC-2026-4332: SIGSEGV durch
Lossless-JPEG) traefe sonst genau ihn. Stattdessen startet app.previews pro
Build einen kurzlebigen Subprozess mit diesem Modul als Skript:

    python -I app/image_decode.py   (stdin: Auftrag, stdout: JPEGs)

Der Subprozess setzt VOR dem Lesen der Bytes harte rlimits (Adressraum,
CPU-Zeit, keine Core-Dumps, keine neuen Dateien, keine neuen Prozesse),
versucht sich in einen eigenen Netz-Namespace zu legen (best effort,
_isolate_network) und bekommt eine leere Umgebung (keine Secrets). Absturz,
Speicher- oder Zeitueberschreitung enden als PreviewError im API-Prozess,
nicht als toter Worker.

Bewusst ohne app.*-Importe: das Skript laeuft mit `-I` (kein CWD/
PYTHONPATH im sys.path) und braucht nur Pillow.

Protokoll:
- stdin:  eine JSON-Zeile (mode, formats, maxEdge, maxPixels, memoryLimit,
  cpuSeconds), danach die rohen Bild-Bytes bis EOF.
- stdout: zuerst ein Statusbyte (STATUS_ISOLATED / STATUS_NOT_ISOLATED,
  Netz-Isolation), danach pro erzeugtem JPEG 4 Byte Laenge (big endian) +
  Bytes.
- Exit 0 = Erfolg, EXIT_REJECTED = Quelle abgelehnt (Grund auf stderr).
"""
from __future__ import annotations

import io
import json
import os
import struct
import sys

from PIL import Image as PILImage, ImageOps, UnidentifiedImageError


EXIT_REJECTED = 3
STATUS_NOT_ISOLATED = 0
STATUS_ISOLATED = 1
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
# Harte Arbeitsgrenze der TIFF-Pruefung (Security-Audit 2026-11, Runde 3):
# ueberlappende IFDs mit je 65535 Eintraegen kosteten sonst ~16 s CPU fuer
# eine 1-MB-Datei. Echte TIFFs haben wenige Seiten mit je < 50 Tags.
TIFF_MAX_IFDS = 64
TIFF_MAX_ENTRIES = 4096
# Alles, was Pillows TIFF-Opener annimmt (inkl. der "ungueltigen, aber
# gesehenen" Koepfe MM*\0 / II\0*), plus BigTIFF.
_TIFF_VALID_HEADS = {b"II*\x00": "<", b"MM\x00*": ">"}
_TIFF_INVALID_HEADS = frozenset({b"MM*\x00", b"II\x00*"})
_BIGTIFF_HEADS = frozenset({b"II+\x00", b"MM\x00+"})
_TIFF_HEADS = frozenset({*_TIFF_VALID_HEADS, *_TIFF_INVALID_HEADS, *_BIGTIFF_HEADS})

# MPO (CIPA DC-007): APP2-Segment "MPF\0" + TIFF-Kopf + MP-Index-IFD mit
# Bildanzahl (B001) und 16-Byte-Eintraegen pro Bild (B002).
_MPF_ID = b"MPF\x00"
_MP_TAG_NUMBER_OF_IMAGES = 0xB001
_MP_TAG_ENTRIES = 0xB002
_MPO_MAX_FRAMES = 32
_MPO_MAX_INDEX_TAGS = 64


class DecodeRejected(ValueError):
    """Quelle ist kein verarbeitbares Bild (kaputt, zu gross, Bombe,
    unerlaubtes Format oder unerlaubter JPEG-Frame-Typ)."""


def is_tiff(data: bytes) -> bool:
    """True fuer jeden Kopf, den Pillow als TIFF oeffnen wuerde, und BigTIFF."""
    return data[:4] in _TIFF_HEADS


def is_jpeg(data: bytes) -> bool:
    return data.startswith(b"\xff\xd8")


def jpeg_sof_marker(data: bytes) -> int | None:
    """Liefert den ersten SOF-Marker (0xC0..0xCF) eines JPEG-Datenstroms,
    None wenn bis zum Scan-Beginn (SOS) bzw. Dateiende keiner kommt.
    Laeuft nur ueber die Segment-Header (Laengenfelder) — APP-Segmente wie
    das EXIF-Thumbnail werden uebersprungen, nicht durchsucht. Vor dem SOF
    sind nur _PRE_FRAME_SEGMENTS erlaubt, sonst DecodeRejected."""
    if not is_jpeg(data):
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
    (Offsets ausserhalb, Schleife), die Arbeitsgrenze ueberschritten wird
    (mehr als TIFF_MAX_IFDS IFDs oder mehr als TIFF_MAX_ENTRIES Eintraege
    insgesamt), der Kopf einer der von Pillow tolerierten ungueltigen ist
    oder es BigTIFF ist. Fehlt Tag 259, gilt der TIFF-Default 1
    (unkomprimiert). Kein TIFF -> nichts zu tun. Pillow dekodiert nur Bilder
    der Hauptkette (Frames per seek), SubIFDs und EXIF-Thumbnails nicht."""
    head = data[:4]
    if head in _BIGTIFF_HEADS:
        raise DecodeRejected("BigTIFF wird nicht unterstuetzt.")
    if head in _TIFF_INVALID_HEADS:
        raise DecodeRejected("TIFF-Kopf ungueltig.")
    bo = _TIFF_VALID_HEADS.get(head)
    if bo is None:
        return
    n = len(data)
    if n < 8:
        raise DecodeRejected("TIFF-Struktur ungueltig (Header).")
    u16 = struct.Struct(bo + "H")
    u32 = struct.Struct(bo + "I")
    # Eintrag: Tag, Typ, Anzahl, Wert/Offset (4 Byte roh).
    entry_fmt = bo + "HHI4s"
    (offset,) = u32.unpack_from(data, 4)
    seen: set[int] = set()
    total = 0
    while offset != 0:
        if offset in seen:
            raise DecodeRejected("TIFF-Struktur ungueltig (IFD-Schleife).")
        if len(seen) >= TIFF_MAX_IFDS:
            raise DecodeRejected("TIFF-Struktur ungueltig (zu viele IFDs).")
        seen.add(offset)
        if offset + 2 > n:
            raise DecodeRejected("TIFF-Struktur ungueltig (IFD-Offset).")
        (count,) = u16.unpack_from(data, offset)
        total += count
        # Grenze VOR dem Ablaufen der Eintraege: Gesamtarbeit <= 4096 Eintraege.
        if total > TIFF_MAX_ENTRIES:
            raise DecodeRejected("TIFF-Struktur ungueltig (zu viele Eintraege).")
        start = offset + 2
        end = start + 12 * count
        if end + 4 > n:
            raise DecodeRejected("TIFF-Struktur ungueltig (IFD-Laenge).")
        for tag, typ, cnt, raw in struct.iter_unpack(entry_fmt, data[start:end]):
            if tag != 259:
                continue
            if cnt != 1 or typ not in (3, 4):
                raise DecodeRejected("TIFF-Kompression ungueltig kodiert.")
            value = u16.unpack_from(raw)[0] if typ == 3 else u32.unpack_from(raw)[0]
            if value not in ALLOWED_TIFF_COMPRESSIONS:
                raise DecodeRejected(f"TIFF-Kompression {value} nicht erlaubt.")
        (offset,) = u32.unpack_from(data, end)


def _mpf_segments(data: bytes) -> list[tuple[int, int]]:
    """(Start, Ende) der Nutzdaten hinter "MPF\\0" aller APP2-MPF-Segmente
    bis zum Scan-Beginn. Laeuft wie Pillow ueber alle Laengen-Segmente, auch
    hinter dem SOF; unbekannte Marker -> DecodeRejected."""
    if not is_jpeg(data):
        raise DecodeRejected("MPO ist kein JPEG.")
    found: list[tuple[int, int]] = []
    pos = 2
    n = len(data)
    while pos < n:
        if data[pos] != 0xFF:
            raise DecodeRejected("MPO-Struktur ungueltig.")
        while pos < n and data[pos] == 0xFF:
            pos += 1
        if pos >= n:
            break
        marker = data[pos]
        pos += 1
        if marker == 0xDA or marker == 0xD9:
            break
        if marker not in _PRE_FRAME_SEGMENTS and marker not in _SOF_MARKERS:
            raise DecodeRejected("MPO-Struktur ungueltig.")
        if pos + 2 > n:
            break
        length = int.from_bytes(data[pos:pos + 2], "big")
        if length < 2:
            raise DecodeRejected("MPO-Struktur ungueltig (Segmentlaenge).")
        seg_start, seg_end = pos + 2, min(pos + length, n)
        if marker == 0xE2 and data[seg_start:seg_start + 4] == _MPF_ID:
            found.append((seg_start + 4, seg_end))
        pos += length
    return found


def mpo_frame_offsets(data: bytes) -> list[int]:
    """Datei-Offsets aller Bilder laut MP-Index (Frame 0 = 0), so wie
    Pillows MpoImageFile sie fuer seek() berechnet — ohne dessen private
    Attribute. Offsets im Index sind relativ zum TIFF-Kopf hinter "MPF\\0".
    Fehlender oder mehr als ein MPF-Segment (Pillow nimmt das letzte),
    kaputter Index oder Offsets ausserhalb der Datei -> DecodeRejected."""
    segments = _mpf_segments(data)
    if len(segments) != 1:
        raise DecodeRejected("MPO-Index fehlt oder ist mehrdeutig.")
    base, seg_end = segments[0]
    mp = data[base:seg_end]
    bo = _TIFF_VALID_HEADS.get(mp[:4])
    if bo is None or len(mp) < 8:
        raise DecodeRejected("MPO-Index ungueltig (Kopf).")
    u16 = struct.Struct(bo + "H")
    u32 = struct.Struct(bo + "I")
    (ifd,) = u32.unpack_from(mp, 4)
    if ifd + 2 > len(mp):
        raise DecodeRejected("MPO-Index ungueltig (IFD-Offset).")
    (count,) = u16.unpack_from(mp, ifd)
    if count > _MPO_MAX_INDEX_TAGS or ifd + 2 + 12 * count > len(mp):
        raise DecodeRejected("MPO-Index ungueltig (IFD-Laenge).")
    number: int | None = None
    entries: tuple[int, int] | None = None  # (Offset, Laenge) innerhalb mp
    for tag, typ, cnt, raw in struct.iter_unpack(
        bo + "HHI4s", mp[ifd + 2:ifd + 2 + 12 * count]
    ):
        if tag == _MP_TAG_NUMBER_OF_IMAGES:
            if cnt != 1 or typ not in (3, 4):
                raise DecodeRejected("MPO-Index ungueltig (Bildanzahl).")
            number = u16.unpack_from(raw)[0] if typ == 3 else u32.unpack_from(raw)[0]
        elif tag == _MP_TAG_ENTRIES:
            # BYTE oder UNDEFINED (Pillow liefert dann Bytes); 16 Byte pro
            # Bild, also immer > 4 -> Wertfeld ist ein Offset.
            if typ not in (1, 7) or cnt <= 4 or cnt % 16:
                raise DecodeRejected("MPO-Index ungueltig (Eintraege).")
            entries = (u32.unpack_from(raw)[0], cnt)
    if number is None or entries is None:
        raise DecodeRejected("MPO-Index unvollstaendig.")
    ent_off, ent_len = entries
    if number < 1 or number > _MPO_MAX_FRAMES or ent_len != 16 * number:
        raise DecodeRejected("MPO-Index ungueltig (Bildanzahl).")
    if ent_off + ent_len > len(mp):
        raise DecodeRejected("MPO-Index ungueltig (Eintrags-Offset).")
    offsets: list[int] = []
    for i, (_attr, _size, data_off, _dep1, _dep2) in enumerate(
        struct.iter_unpack(bo + "IIIHH", mp[ent_off:ent_off + ent_len])
    ):
        off = 0 if i == 0 else base + data_off
        if off >= len(data):
            raise DecodeRejected("MPO-Frame-Offset ungueltig.")
        offsets.append(off)
    return offsets


def _check_mpo_frames(data: bytes) -> None:
    """MPO (Mehrbild-JPEG, z.B. iPhone): jeder Frame laut MP-Index ist ein
    eigener JPEG-Strom und wird wie Frame 0 geprueft. Ohne lesbaren Index
    wird das MPO abgelehnt."""
    for off in mpo_frame_offsets(data):
        frame = data[off:]
        if not is_jpeg(frame):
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
    """Abgesicherter Dekodierpfad: JPEG-Frame-Typ bzw. TIFF-Struktur pruefen,
    nur die angegebenen Pillow-Opener, Pixel-Grenze VOR dem Dekodieren,
    Orientierung anwenden, auf max_edge verkleinern, frisches RGB-Bild ohne
    info-Dict. Wirft DecodeRejected."""
    accepted = set(formats)
    if "JPEG" in accepted:
        accepted.add("MPO")
    # Strukturpruefungen VOR Pillow, nur fuer erlaubte Formate (Runde 3):
    # TIFF-/JPEG-Bytes auf einem Pfad, der das Format nicht erlaubt, werden
    # ohne jede Analyse abgelehnt (der JPEG-Pfad laeuft keine IFDs ab).
    if is_tiff(data):
        if "TIFF" not in accepted:
            raise DecodeRejected("Quelle hat ein nicht erlaubtes Format.")
        check_tiff_compression(data)
    elif is_jpeg(data):
        if "JPEG" not in accepted:
            raise DecodeRejected("Quelle hat ein nicht erlaubtes Format.")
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
            if src.format == "MPO":
                _check_mpo_frames(data)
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
    dann ohne Netz-Isolation weiter (rlimits und leere Umgebung bleiben;
    der API-Prozess warnt einmal, siehe Statusbyte). Muss vor dem Lesen der
    Bytes laufen, solange der Prozess single-threaded ist."""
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
    # Keine neuen Prozesse/Threads (RLIMIT_NPROC zaehlt alle Prozesse der
    # UID, ist also schon ueberschritten -> fork/clone scheitert mit
    # EAGAIN). Wirkt nicht fuer root (INIT_USER ist ausgenommen).
    resource.setrlimit(resource.RLIMIT_NPROC, (0, 0))


def main() -> int:
    header = json.loads(sys.stdin.buffer.readline())
    isolated = _isolate_network()
    _apply_limits(int(header["memoryLimit"]), int(header["cpuSeconds"]))
    out = sys.stdout.buffer
    # Statusbyte sofort, damit der API-Prozess es auch bei Ablehnung sieht.
    out.write(bytes([STATUS_ISOLATED if isolated else STATUS_NOT_ISOLATED]))
    out.flush()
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
    for blob in outputs:
        out.write(len(blob).to_bytes(4, "big"))
        out.write(blob)
    out.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main())
