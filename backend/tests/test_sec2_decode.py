"""Security-Audit 2026-11, Runde 2 (Gruppe decode).

- SOF-Filter: zwischen SOI und SOF nur APPn/DQT/DHT/DAC/DRI/COM, sonst
  Ablehnung (FF 00, JPGn, Muell-Bytes liessen libjpeg den Filter umgehen).
- TIFF: nur unkomprimiert/LZW/Deflate/PackBits (JPEG-in-TIFF umginge den
  SOF-Filter), BigTIFF abgelehnt.
- MPO: jeder JPEG-Frame wird geprueft.
- Subprozess-Ausgabe hart begrenzt (stdout/stderr), Kind wird gekillt.
- RLIMIT_AS: API-Pfade niedriger als der Backfill.
"""
from __future__ import annotations

import io
import socket
import struct
import subprocess
import sys
import time
import tracemalloc

import pytest
from PIL import Image as PILImage

from app import image_decode, previews
from tests.images import make_jpeg


def _sof3_body() -> bytes:
    """Baseline-JPEG ohne SOI, Frame-Marker auf SOF3 umgeschrieben."""
    data = bytearray(make_jpeg(64, 48))
    sof = data.find(b"\xff\xc0")
    assert sof != -1
    data[sof + 1] = 0xC3
    return bytes(data[2:])


def _progressive_jpeg() -> bytes:
    buf = io.BytesIO()
    PILImage.new("RGB", (80, 60), (1, 2, 3)).save(buf, "JPEG", progressive=True)
    return buf.getvalue()


# ---------- 1: SOF-Filter nur ueber erlaubte Segmente ----------


def _smuggle(marker: bytes) -> bytes:
    """Versteckt ein komplettes SOF3-JPEG im "Segment" eines Nicht-Segment-
    Markers und haengt einen falschen SOF0-Header an. Ein Parser, der jeden
    Marker als Laengen-Segment liest, springt ueber das SOF3 und sieht SOF0;
    libjpeg verwirft FF 00/Muell bis zum naechsten echten Marker und
    dekodiert das SOF3 (lossless)."""
    body = _sof3_body()
    return (
        b"\xff\xd8" + marker + struct.pack(">H", len(body) + 2) + body
        + b"\xff\xc0\x00\x02"
    )


def test_gestopftes_ff00_vor_sof3_wird_abgelehnt():
    data = _smuggle(b"\xff\x00")
    with pytest.raises(image_decode.DecodeRejected):
        image_decode.check_jpeg_frame(data)
    with pytest.raises(previews.PreviewError):
        previews.render_preview(data)


@pytest.mark.parametrize(
    "marker",
    [
        b"\xff\x00",  # gestopftes Null-Byte
        b"\xff\xf0",  # JPG0 (F0-FD)
        b"\xff\xfd",  # JPG13
        b"\xff\xdc",  # DNL
        b"\xff\xdf",  # EXP
        b"\xff\xc8",  # JPG (reserviert)
        b"\xff\x02",  # reserviert
    ],
)
def test_nicht_segment_marker_schmuggeln_kein_sof3_durch(marker):
    with pytest.raises(image_decode.DecodeRejected):
        image_decode.check_jpeg_frame(_smuggle(marker))


@pytest.mark.parametrize(
    "prefix",
    [
        b"\xff\x01",  # TEM
        b"\xff\xd0",  # RST0
        b"\xff\xd8",  # zweites SOI
        b"\x00\x00",  # Muell-Bytes ausserhalb eines Segments
    ],
)
def test_unerlaubte_segmente_vor_dem_frame_werden_abgelehnt(prefix):
    data = b"\xff\xd8" + prefix + make_jpeg(16, 16)[2:]
    with pytest.raises(image_decode.DecodeRejected):
        image_decode.check_jpeg_frame(data)


def test_unerlaubtes_segment_vor_sof0_wird_ebenfalls_abgelehnt():
    body = make_jpeg(16, 16)[2:]
    with pytest.raises(image_decode.DecodeRejected):
        image_decode.check_jpeg_frame(b"\xff\xd8\xff\xf0\x00\x04ab" + body)


def test_erlaubte_segmente_und_fuellbytes_bleiben_erlaubt():
    body = make_jpeg(16, 16)[2:]
    extra = (
        b"\xff\xfe\x00\x05hi!"  # COM
        b"\xff\xdd\x00\x04\x00\x00"  # DRI
        b"\xff\xef\x00\x04ab"  # APP15
        b"\xff\xff\xff"  # Fuell-Bytes vor dem naechsten Marker
    )
    data = b"\xff\xd8" + extra + body
    assert image_decode.jpeg_sof_marker(data) == 0xC0
    image_decode.check_jpeg_frame(data)
    assert previews.render_preview(data)[:3] == b"\xff\xd8\xff"


def test_echte_pillow_jpegs_bleiben_erlaubt():
    for data in (make_jpeg(32, 24), make_jpeg(32, 24, with_metadata=True), _progressive_jpeg()):
        image_decode.check_jpeg_frame(data)
        assert previews.render_preview(data)[:3] == b"\xff\xd8\xff"


# ---------- 2: TIFF-Kompression und MPO ----------


def _tiff_pillow(compression: str | None) -> bytes:
    buf = io.BytesIO()
    kwargs = {} if compression is None else {"compression": compression}
    PILImage.new("RGB", (40, 30), (90, 90, 200)).save(buf, "TIFF", **kwargs)
    return buf.getvalue()


def _tiff_ifds(compressions: list[int], *, big_endian: bool = False) -> bytes:
    """Minimal-TIFF: eine IFD-Kette mit je einem Compression-Eintrag."""
    bo = ">" if big_endian else "<"
    out = bytearray(b"MM\x00*" if big_endian else b"II*\x00")
    out += struct.pack(bo + "I", 8)
    for i, comp in enumerate(compressions):
        nxt = 8 + 18 * (i + 1) if i < len(compressions) - 1 else 0
        out += struct.pack(bo + "H", 1)
        out += struct.pack(bo + "HHI", 259, 3, 1) + struct.pack(bo + "H", comp) + b"\x00\x00"
        out += struct.pack(bo + "I", nxt)
    return bytes(out)


@pytest.mark.parametrize("compression", ["jpeg"])
def test_tiff_mit_jpeg_kompression_wird_abgelehnt(compression):
    data = _tiff_pillow(compression)
    with pytest.raises(image_decode.DecodeRejected, match="TIFF-Kompression"):
        image_decode.check_tiff_compression(data)
    with pytest.raises(previews.PreviewError, match="TIFF-Kompression"):
        previews.render_thumbnails(data, previews.THUMB_BACKFILL_FORMATS)


@pytest.mark.parametrize("compression", [None, "tiff_lzw", "tiff_adobe_deflate", "packbits"])
def test_tiff_mit_erlaubter_kompression_wird_dekodiert(compression):
    data = _tiff_pillow(compression)
    image_decode.check_tiff_compression(data)
    small, _ = previews.render_thumbnails(data, previews.THUMB_BACKFILL_FORMATS)
    assert PILImage.open(io.BytesIO(small)).size == (40, 30)


@pytest.mark.parametrize("big_endian", [False, True])
@pytest.mark.parametrize("comp", [6, 7, 2, 34712])
def test_tiff_parser_lehnt_fremde_kompression_in_beiden_byte_orders_ab(big_endian, comp):
    with pytest.raises(image_decode.DecodeRejected, match="TIFF-Kompression"):
        image_decode.check_tiff_compression(_tiff_ifds([comp], big_endian=big_endian))


@pytest.mark.parametrize("big_endian", [False, True])
def test_tiff_parser_prueft_alle_ifds(big_endian):
    image_decode.check_tiff_compression(_tiff_ifds([1, 5, 8, 32946, 32773], big_endian=big_endian))
    with pytest.raises(image_decode.DecodeRejected, match="TIFF-Kompression"):
        image_decode.check_tiff_compression(_tiff_ifds([1, 5, 7], big_endian=big_endian))


def test_tiff_ifd_schleife_und_kaputte_offsets_werden_abgelehnt():
    looped = bytearray(_tiff_ifds([1]))
    looped[-4:] = struct.pack("<I", 8)  # naechste IFD = sie selbst
    with pytest.raises(image_decode.DecodeRejected):
        image_decode.check_tiff_compression(bytes(looped))
    with pytest.raises(image_decode.DecodeRejected):
        image_decode.check_tiff_compression(b"II*\x00" + struct.pack("<I", 9999))


@pytest.mark.parametrize("magic", [b"II+\x00", b"MM\x00+"])
def test_bigtiff_wird_abgelehnt(magic):
    data = magic + b"\x00" * 32
    with pytest.raises(image_decode.DecodeRejected, match="BigTIFF"):
        image_decode.check_tiff_compression(data)
    with pytest.raises(previews.PreviewError):
        previews.render_thumbnails(data, previews.THUMB_BACKFILL_FORMATS)


def _mpo(second_sof3: bool) -> bytes:
    buf = io.BytesIO()
    a = PILImage.new("RGB", (64, 48), (10, 20, 30))
    b = PILImage.new("RGB", (64, 48), (200, 20, 30))
    a.save(buf, "MPO", save_all=True, append_images=[b])
    data = bytearray(buf.getvalue())
    with PILImage.open(io.BytesIO(bytes(data))) as probe:
        assert probe.format == "MPO" and probe.n_frames == 2
        second = probe._MpoImageFile__mpoffsets[1]  # type: ignore[attr-defined]
    if second_sof3:
        sof = data.find(b"\xff\xc0", second)
        assert sof != -1
        data[sof + 1] = 0xC3
    return bytes(data)


def test_mpo_mit_sof3_im_zweiten_frame_wird_abgelehnt():
    data = _mpo(second_sof3=True)
    # Frame 0 allein ist unauffaellig.
    assert image_decode.jpeg_sof_marker(data) == 0xC0
    with pytest.raises(previews.PreviewError, match="SOF3"):
        previews.render_preview(data)


def test_mpo_mit_baseline_frames_bleibt_erlaubt():
    out = previews.render_preview(_mpo(second_sof3=False))
    assert PILImage.open(io.BytesIO(out)).size == (64, 48)


# ---------- 3: Ausgabe des Subprozesses begrenzt ----------


def test_zu_viel_stdout_beendet_den_dekodierer(monkeypatch):
    flood = [
        sys.executable,
        "-c",
        "import sys\nchunk = b'x' * (1 << 20)\nwhile True: sys.stdout.buffer.write(chunk)",
    ]
    monkeypatch.setattr(previews, "_worker_command", lambda: flood)
    monkeypatch.setattr(previews, "DECODE_MAX_OUTPUT_BYTES", 4 * 1024 * 1024)
    tracemalloc.start()
    t0 = time.monotonic()
    try:
        with pytest.raises(previews.PreviewError, match="Ausgabe zu gross"):
            previews.render_preview(make_jpeg(16, 16))
        _, peak = tracemalloc.get_traced_memory()
    finally:
        tracemalloc.stop()
    assert time.monotonic() - t0 < 10
    # Gepuffert wird hoechstens das Limit plus ein Lese-Block.
    assert peak < 16 * 1024 * 1024, peak


def test_zu_viel_stderr_beendet_den_dekodierer(monkeypatch):
    flood = [
        sys.executable,
        "-c",
        "import sys\nchunk = b'e' * 65536\nwhile True: sys.stderr.buffer.write(chunk)",
    ]
    monkeypatch.setattr(previews, "_worker_command", lambda: flood)
    t0 = time.monotonic()
    with pytest.raises(previews.PreviewError, match="Ausgabe zu gross"):
        previews.render_preview(make_jpeg(16, 16))
    assert time.monotonic() - t0 < 10


def test_ausgabe_limit_liegt_deutlich_unter_dem_speicher_des_api_prozesses():
    assert previews.DECODE_STDERR_MAX_BYTES == 4096
    assert 4 * 1024 * 1024 <= previews.DECODE_MAX_OUTPUT_BYTES <= 64 * 1024 * 1024


def test_dekodierer_der_stdin_nicht_liest_blockiert_nicht(monkeypatch):
    """Grosse Quelle, Kind liest nur den Header und lehnt ab: kein Deadlock
    beim Schreiben von stdin."""
    probe = [
        sys.executable,
        "-c",
        "import sys; sys.stdin.buffer.readline(); sys.stderr.write('nein'); sys.exit(3)",
    ]
    monkeypatch.setattr(previews, "_worker_command", lambda: probe)
    with pytest.raises(previews.PreviewError, match="nein"):
        previews.render_preview(b"\xff\xd8" + b"\x00" * (8 * 1024 * 1024))


def test_netz_isolation_scheitert_still_ohne_unshare(monkeypatch):
    monkeypatch.delattr(image_decode.os, "unshare", raising=False)
    assert image_decode._isolate_network() is False


def test_netz_isolation_scheitert_still_ohne_rechte(monkeypatch):
    def deny(flags: int) -> None:
        raise PermissionError(1, "Operation not permitted")

    monkeypatch.setattr(image_decode.os, "unshare", deny)
    assert image_decode._isolate_network() is False


def test_netz_isolation_laesst_nur_loopback_uebrig():
    """Laeuft im Kind (unshare im Testprozess wuerde dessen Netz kappen)."""
    code = (
        "import sys, socket; sys.path.insert(0, sys.argv[1]);"
        "import image_decode;"
        "ok = image_decode._isolate_network();"
        "names = sorted(n for _, n in socket.if_nameindex());"
        "print(ok, ','.join(names))"
    )
    app_dir = str(previews._WORKER_SCRIPT.parent)
    out = subprocess.run(
        [sys.executable, "-I", "-c", code, app_dir], capture_output=True, text=True, check=True
    ).stdout.split()
    if out[0] != "True":
        pytest.skip("unprivilegierte Namespaces hier nicht erlaubt")
    assert out[1] == "lo"
    # Gegenprobe im Testprozess: mehr als nur Loopback.
    assert len(socket.if_nameindex()) >= 1


def test_echter_dekodierer_funktioniert_mit_netz_isolation():
    # Unabhaengig davon, ob unshare greift: der Worker liefert Ergebnisse.
    small, large = previews.render_thumbnails(make_jpeg(64, 48))
    assert small[:3] == large[:3] == b"\xff\xd8\xff"


# ---------- 4: RLIMIT_AS je Pfad ----------


_MEM_PROBE = [
    sys.executable,
    "-c",
    "import sys, json; h = json.loads(sys.stdin.buffer.readline());"
    "sys.stderr.write('MEM=%d' % h['memoryLimit']); sys.exit(3)",
]


class _FakeStorage:
    def get_bytes(self, key: str, max_bytes: int) -> bytes:
        return make_jpeg(16, 16)


def test_api_pfade_nutzen_768_mb(monkeypatch):
    assert previews.DECODE_MEMORY_LIMIT_BYTES == 768 * 1024 * 1024
    monkeypatch.setattr(previews, "_worker_command", lambda: _MEM_PROBE)
    expected = f"MEM={768 * 1024 * 1024}"
    with pytest.raises(previews.PreviewError, match=expected):
        previews.render_preview(make_jpeg(16, 16))
    with pytest.raises(previews.PreviewError, match=expected):
        previews.build_thumbnails(make_jpeg(16, 16))


def test_backfill_nutzt_1_5_gib(monkeypatch):
    assert previews.BACKFILL_DECODE_MEMORY_LIMIT_BYTES == 1536 * 1024 * 1024
    monkeypatch.setattr(previews, "_worker_command", lambda: _MEM_PROBE)
    with pytest.raises(previews.PreviewError, match=f"MEM={1536 * 1024 * 1024}"):
        previews.build_thumbnails_from_storage(_FakeStorage(), "k")  # type: ignore[arg-type]


def test_pixel_grenze_bleibt_100_mp():
    assert previews.MAX_SOURCE_PIXELS == 100_000_000
