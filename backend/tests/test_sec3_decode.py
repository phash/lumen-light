"""Security-Audit 2026-11, Runde 3 (Gruppe decode3).

- TIFF-Pruefung mit harter Arbeitsgrenze (max. IFDs, max. Eintraege gesamt)
  und nur, wenn TIFF ueberhaupt erlaubt ist (JPEG-Pfade laufen keine IFDs ab).
- Pillows "ungueltige" TIFF-Koepfe (MM*\\0, II\\0*) gelten als TIFF.
- Einmalige Warnung, wenn der Dekodierer ohne Netz-Isolation laeuft.
- Eigene Prozessgruppe + killpg, RLIMIT_NPROC: kein Prozess ueberlebt.
- MPO-Frame-Offsets aus dem eigenen MP-Index-Parser.
"""
from __future__ import annotations

import io
import logging
import os
import signal
import struct
import subprocess
import sys
import time

import pytest
from PIL import Image as PILImage

from app import image_decode, previews
from tests.images import make_jpeg


# ---------- 1: TIFF-Pruefung begrenzt ----------


def _tiff_dos(n_ifds: int = 1024, entries: int = 65535) -> bytes:
    """Ueberlappende IFDs (Abstand 4 Byte), je `entries` Eintraege ohne
    Tag 259. Die Next-Zeiger liegen hinter dem Eintragsblock der ersten IFD
    und zeigen jeweils auf die naechste IFD. ~0.8 MB."""
    first = 8
    ptr_base = first + 2 + 12 * entries
    size = ptr_base + 4 * n_ifds
    data = bytearray(b"\xff" * size)
    data[0:4] = b"II*\x00"
    data[4:8] = struct.pack("<I", first)
    for i in range(n_ifds):
        nxt = first + 4 * (i + 1) if i < n_ifds - 1 else 0
        struct.pack_into("<I", data, ptr_base + 4 * i, nxt)
    return bytes(data)


def test_tiff_mit_ueberlappenden_riesen_ifds_wird_schnell_abgelehnt():
    data = _tiff_dos()
    assert len(data) < 1024 * 1024
    t0 = time.monotonic()
    with pytest.raises(image_decode.DecodeRejected, match="TIFF-Struktur"):
        image_decode.check_tiff_compression(data)
    assert time.monotonic() - t0 < 0.5


def test_tiff_dos_ueber_den_dekodierer_wird_schnell_abgelehnt():
    data = _tiff_dos()
    t0 = time.monotonic()
    with pytest.raises(previews.PreviewError, match="TIFF-Struktur"):
        previews.render_thumbnails(data, previews.THUMB_BACKFILL_FORMATS)
    # Interpreter-Start + Pillow-Import des Subprozesses inklusive.
    assert time.monotonic() - t0 < 5


def _tiff_chain(n_ifds: int, entries_per_ifd: int) -> bytes:
    """Gueltige IFD-Kette: n_ifds IFDs mit je entries_per_ifd Eintraegen
    (Tag 259 = 1 und Fueller-Tags)."""
    out = bytearray(b"II*\x00" + struct.pack("<I", 8))
    for i in range(n_ifds):
        start = len(out)
        nxt = start + 2 + 12 * entries_per_ifd + 4 if i < n_ifds - 1 else 0
        out += struct.pack("<H", entries_per_ifd)
        out += struct.pack("<HHIHH", 259, 3, 1, 1, 0)
        for t in range(entries_per_ifd - 1):
            out += struct.pack("<HHII", 40000 + t, 4, 1, 0)
        out += struct.pack("<I", nxt)
    return bytes(out)


def test_tiff_grenzen_ifds_und_eintraege():
    assert image_decode.TIFF_MAX_IFDS == 64
    assert image_decode.TIFF_MAX_ENTRIES == 4096
    image_decode.check_tiff_compression(_tiff_chain(64, 64))  # 4096 Eintraege
    with pytest.raises(image_decode.DecodeRejected, match="TIFF-Struktur"):
        image_decode.check_tiff_compression(_tiff_chain(65, 1))
    with pytest.raises(image_decode.DecodeRejected, match="TIFF-Struktur"):
        image_decode.check_tiff_compression(_tiff_chain(1, 4097))
    with pytest.raises(image_decode.DecodeRejected, match="TIFF-Struktur"):
        image_decode.check_tiff_compression(_tiff_chain(2, 2049))


def test_jpeg_pfad_laeuft_keine_tiff_ifds_ab(monkeypatch):
    def boom(data: bytes) -> None:
        raise AssertionError("TIFF-Pruefung auf JPEG-Pfad")

    monkeypatch.setattr(image_decode, "check_tiff_compression", boom)
    with pytest.raises(image_decode.DecodeRejected, match="nicht erlaubtes Format"):
        image_decode.decode_clean(_tiff_dos(), ("JPEG",), 1600, 4_000_000)
    # Echte JPEGs laufen weiter durch.
    img = image_decode.decode_clean(make_jpeg(32, 24), ("JPEG",), 1600, 4_000_000)
    assert img.size == (32, 24)


def test_jpeg_bytes_auf_reinem_png_pfad_laufen_keine_sof_pruefung(monkeypatch):
    def boom(data: bytes) -> None:
        raise AssertionError("SOF-Pruefung auf PNG-Pfad")

    monkeypatch.setattr(image_decode, "check_jpeg_frame", boom)
    with pytest.raises(image_decode.DecodeRejected, match="nicht erlaubtes Format"):
        image_decode.decode_clean(make_jpeg(16, 16), ("PNG",), 1600, 4_000_000)


def test_tiff_auf_jpeg_pfad_im_dekodierer_abgelehnt():
    buf = io.BytesIO()
    PILImage.new("RGB", (8, 8)).save(buf, "TIFF")
    with pytest.raises(previews.PreviewError, match="nicht erlaubtes Format"):
        previews.render_preview(buf.getvalue())


# ---------- 2: ungueltige TIFF-Koepfe ----------


@pytest.mark.parametrize("magic", [b"MM*\x00", b"II\x00*"])
def test_ungueltige_tiff_koepfe_werden_abgelehnt(magic):
    data = magic + struct.pack("<I", 8) + b"\x00" * 32
    with pytest.raises(image_decode.DecodeRejected, match="TIFF-Kopf ungueltig"):
        image_decode.check_tiff_compression(data)
    with pytest.raises(previews.PreviewError, match="TIFF-Kopf ungueltig"):
        previews.render_thumbnails(data, previews.THUMB_BACKFILL_FORMATS)


# ---------- 3: Netz-Isolation melden ----------


def _status_worker(status: int) -> list[str]:
    """Fake-Worker: meldet den Isolationsstatus als erstes stdout-Byte und
    lehnt dann ab."""
    return [
        sys.executable,
        "-c",
        "import sys; sys.stdin.buffer.readline();"
        f"sys.stdout.buffer.write(bytes([{status}])); sys.stdout.flush();"
        "sys.stderr.write('nein'); sys.exit(3)",
    ]


def test_fehlende_netz_isolation_wird_einmal_gewarnt(monkeypatch, caplog):
    monkeypatch.setattr(previews, "_isolation_state", previews._IsolationState())
    monkeypatch.setattr(previews, "_worker_command", lambda: _status_worker(0))
    caplog.set_level(logging.WARNING, logger="app.previews")
    for _ in range(3):
        with pytest.raises(previews.PreviewError, match="nein"):
            previews.render_preview(make_jpeg(16, 16))
    hits = [r for r in caplog.records if "Dekodierer ohne Netz-Isolation" in r.getMessage()]
    assert len(hits) == 1
    assert hits[0].levelno == logging.WARNING
    assert previews._isolation_state.isolated is False


def test_vorhandene_netz_isolation_warnt_nicht(monkeypatch, caplog):
    monkeypatch.setattr(previews, "_isolation_state", previews._IsolationState())
    monkeypatch.setattr(previews, "_worker_command", lambda: _status_worker(1))
    caplog.set_level(logging.INFO, logger="app.previews")
    with pytest.raises(previews.PreviewError, match="nein"):
        previews.render_preview(make_jpeg(16, 16))
    assert not [r for r in caplog.records if "ohne Netz-Isolation" in r.getMessage()]
    assert previews._isolation_state.isolated is True


def test_echter_worker_meldet_status_und_liefert_bilder(monkeypatch):
    monkeypatch.setattr(previews, "_isolation_state", previews._IsolationState())
    small, large = previews.render_thumbnails(make_jpeg(64, 48))
    assert small[:3] == large[:3] == b"\xff\xd8\xff"
    assert previews._isolation_state.isolated in (True, False)


def test_worker_ohne_statusbyte_bei_erfolg_ist_unvollstaendig(monkeypatch):
    blob = make_jpeg(8, 8)
    fake = [
        sys.executable,
        "-c",
        "import sys; sys.stdin.buffer.read();"
        f"b = {blob!r}; sys.stdout.buffer.write(len(b).to_bytes(4, 'big') + b)",
    ]
    monkeypatch.setattr(previews, "_worker_command", lambda: fake)
    with pytest.raises(previews.PreviewError, match="unvollstaendig"):
        previews.render_preview(make_jpeg(16, 16))


# ---------- 4: Prozessgruppe, kein Fork ----------


def _alive(pid: int) -> bool:
    try:
        with open(f"/proc/{pid}/stat") as fh:
            state = fh.read().rsplit(")", 1)[1].split()[0]
    except (FileNotFoundError, ProcessLookupError):
        return False
    return state not in ("Z", "X")


def test_enkelprozess_des_dekodierers_wird_mitgekillt(monkeypatch, tmp_path):
    pidfile = tmp_path / "enkel.pid"
    fake = [
        sys.executable,
        "-c",
        "import subprocess, sys;"
        "p = subprocess.Popen(['sleep', '60']);"
        f"open({str(pidfile)!r}, 'w').write(str(p.pid));"
        "sys.stderr.write('nein'); sys.stderr.flush(); sys.exit(3)",
    ]
    monkeypatch.setattr(previews, "_worker_command", lambda: fake)
    # Der Enkel haelt stdout/stderr offen -> Zeitlimit greift, danach killpg.
    monkeypatch.setattr(previews, "DECODE_TIMEOUT_SECONDS", 2.0)
    try:
        with pytest.raises(previews.PreviewError):
            previews.render_preview(make_jpeg(16, 16))
        pid = int(pidfile.read_text())
        deadline = time.monotonic() + 3
        while _alive(pid) and time.monotonic() < deadline:
            time.sleep(0.05)
        assert not _alive(pid)
    finally:
        if pidfile.exists():
            try:
                os.kill(int(pidfile.read_text()), signal.SIGKILL)
            except (ProcessLookupError, ValueError):
                pass


def test_dekodierer_startet_in_eigener_sitzung(monkeypatch):
    fake = [
        sys.executable,
        "-c",
        "import os, sys; sys.stderr.write('SID=%d PID=%d' % (os.getsid(0), os.getpid()));"
        "sys.exit(3)",
    ]
    monkeypatch.setattr(previews, "_worker_command", lambda: fake)
    with pytest.raises(previews.PreviewError) as exc:
        previews.render_preview(make_jpeg(16, 16))
    msg = str(exc.value)
    sid = int(msg.split("SID=")[1].split()[0])
    pid = int(msg.split("PID=")[1].split()[0])
    assert sid == pid
    assert sid != os.getsid(0)


def test_limits_verbieten_fork():
    if os.geteuid() == 0:
        pytest.skip("root ignoriert RLIMIT_NPROC")
    code = (
        "import os, sys; sys.path.insert(0, sys.argv[1]);"
        "import image_decode;"
        "image_decode._apply_limits(1 << 30, 10);"
        "\ntry:\n    pid = os.fork()\nexcept OSError as e:\n    print('BLOCKED', e.errno)\n"
        "else:\n    (os._exit(0) if pid == 0 else print('FORKED'))"
    )
    app_dir = str(previews._WORKER_SCRIPT.parent)
    out = subprocess.run(
        [sys.executable, "-I", "-c", code, app_dir], capture_output=True, text=True, check=True
    ).stdout
    assert out.startswith("BLOCKED"), out


# ---------- 5: MPO-Index selbst geparst ----------


def _mpo_pillow(n: int = 2) -> bytes:
    buf = io.BytesIO()
    frames = [PILImage.new("RGB", (64, 48), (10 * i, 20, 30)) for i in range(n)]
    frames[0].save(buf, "MPO", save_all=True, append_images=frames[1:])
    return buf.getvalue()


@pytest.mark.parametrize("n", [2, 3])
def test_mp_index_parser_stimmt_mit_pillow_ueberein(n):
    data = _mpo_pillow(n)
    with PILImage.open(io.BytesIO(data)) as probe:
        assert probe.format == "MPO"
        expected = probe._MpoImageFile__mpoffsets  # type: ignore[attr-defined]
    assert image_decode.mpo_frame_offsets(data) == expected


def test_mpo_pruefung_nutzt_kein_privates_pillow_attribut():
    import inspect

    assert "_MpoImageFile__mpoffsets" not in inspect.getsource(image_decode)


def test_jpeg_ohne_mpf_hat_keinen_mp_index():
    with pytest.raises(image_decode.DecodeRejected, match="MPO"):
        image_decode.mpo_frame_offsets(make_jpeg(16, 16))


def test_mehrere_mpf_segmente_werden_abgelehnt():
    data = _mpo_pillow(2)
    # Zweites MPF-Segment (Kopie des ersten) direkt nach SOI einschieben.
    seg_at = data.find(b"\xff\xe2")
    length = int.from_bytes(data[seg_at + 2:seg_at + 4], "big")
    seg = data[seg_at:seg_at + 2 + length]
    assert seg[4:8] == b"MPF\x00"
    with pytest.raises(image_decode.DecodeRejected, match="MPO"):
        image_decode.mpo_frame_offsets(data[:2] + seg + data[2:])


def test_mp_eintrag_ausserhalb_der_datei_wird_abgelehnt():
    data = bytearray(_mpo_pillow(2))
    seg_at = data.find(b"\xff\xe2\x00")
    base = seg_at + 8
    bo = "big" if data[base:base + 2] == b"MM" else "little"
    ifd = base + int.from_bytes(data[base + 4:base + 8], bo)
    count = int.from_bytes(data[ifd:ifd + 2], bo)
    for i in range(count):
        e = ifd + 2 + 12 * i
        if int.from_bytes(data[e:e + 2], bo) == 0xB002:
            entries = base + int.from_bytes(data[e + 8:e + 12], bo)
            # DataOffset des zweiten Bildes weit hinter das Dateiende.
            data[entries + 16 + 8:entries + 16 + 12] = (10 ** 8).to_bytes(4, bo)
    with pytest.raises(image_decode.DecodeRejected, match="MPO"):
        image_decode.mpo_frame_offsets(bytes(data))
