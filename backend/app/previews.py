"""Serverseitige Marketplace-Vorschau (Review 2026-11, M3; N9).

Oeffentliche Presets zeigen im Marketplace ein Vorschaubild. Die App laedt
beim Veroeffentlichen ein JPEG hoch; der Server kodiert es neu und speichert
nur das eigene Ergebnis (Tabelle preset_previews):

- Pillow: Orientierung anwenden, auf max. PREVIEW_MAX_EDGE px verkleinern,
  als frisches RGB-Bild ohne EXIF/ICC/IPTC/XMP neu kodieren.

Security-Audit 2026-11 (B-1): Pillow dekodiert nie im API-Prozess, sondern
in einem kurzlebigen Subprozess (app/image_decode.py) mit rlimit und leerer
Umgebung; JPEGs ausser SOF0/1/2 werden vorher abgelehnt. Runde 3: der
Subprozess laeuft in eigener Prozessgruppe (killpg im finally, Runde 4: vor
dem Reap des Leaders, waitid WNOWAIT) und meldet
per Statusbyte, ob die Netz-Isolation greift (einmalige Warnung sonst).
"""
from __future__ import annotations

import json
import logging
import os
import selectors
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

from PIL import Image as PILImage

from app import image_decode


logger = logging.getLogger(__name__)

PREVIEW_MAX_EDGE = 1600
PREVIEW_QUALITY = 85
# Dekompressionsbomben-Schutz: Pixelzahl wird VOR dem Dekodieren aus dem
# Header gelesen. 100 MP deckt aktuelle Vollformat-/Mittelformat-JPEGs ab.
MAX_SOURCE_PIXELS = 100_000_000
# Prozessweite Pillow-Grenze (L6) fuer evtl. Pillow-Nutzung im API-Prozess;
# der Dekodier-Subprozess setzt sie pro Auftrag selbst (maxPixels). Pillow
# wirft ab 2x dieser Grenze DecompressionBombError; dazwischen greift die
# eigene Pruefung in image_decode.decode_clean.
PILImage.MAX_IMAGE_PIXELS = MAX_SOURCE_PIXELS
# Prozessweit hoechstens so viele gleichzeitige Builds (M1): jeder haelt
# Quelle plus dekodierte Pixel im Speicher.
MAX_CONCURRENT_BUILDS = 2
_BUILD_SEMAPHORE = threading.BoundedSemaphore(MAX_CONCURRENT_BUILDS)
# So lange wartet ein Build (im Threadpool) auf einen freien Slot.
BUILD_SLOT_TIMEOUT_SECONDS = 20.0

INVALID_PREVIEW_DETAIL = "Vorschaubild ungültig — bitte ein anderes JPEG wählen."
BUSY_PREVIEW_DETAIL = (
    "Vorschau-Erzeugung gerade ausgelastet — bitte gleich erneut versuchen."
)


class PreviewError(ValueError):
    """Quelle ist kein verarbeitbares Bild (kaputt, zu gross, Bombe,
    unerlaubter JPEG-Frame-Typ, Absturz/Limit im Dekodier-Subprozess)."""


class PreviewBusy(RuntimeError):
    """Kein freier Build-Slot innerhalb von BUILD_SLOT_TIMEOUT_SECONDS."""


# ---------- Dekodieren im Subprozess (Security-Audit 2026-11, B-1) ----------

# Adressraum-Grenze des Dekodier-Subprozesses (RLIMIT_AS). Die
# Marketplace-Vorschau dekodiert nur JPEG, das per draft() direkt
# verkleinert dekodiert wird -> 768 MB reichen und begrenzen 4 API-Worker
# x 2 Slots auf ~6 GB im schlimmsten Fall.
DECODE_MEMORY_LIMIT_BYTES = 768 * 1024 * 1024
# CPU-Zeit (RLIMIT_CPU) und Wanduhr-Grenze pro Dekodierung.
DECODE_CPU_SECONDS = 20
DECODE_TIMEOUT_SECONDS = 30.0
# Harte Obergrenzen fuer das, was der API-Prozess vom Subprozess puffert:
# zwei JPEGs mit max. 1600 px langer Kante (q85, selbst bei Rauschen
# < 5 MB) — 16 MB lassen Luft. stderr enthaelt nur den Ablehnungsgrund.
# Bei Ueberschreitung wird das Kind gekillt (PreviewError).
DECODE_MAX_OUTPUT_BYTES = 16 * 1024 * 1024
DECODE_STDERR_MAX_BYTES = 4096
_READ_CHUNK = 64 * 1024
_WORKER_SCRIPT = Path(image_decode.__file__).resolve()


def _worker_command() -> list[str]:
    """-I: isoliert (kein CWD/PYTHONPATH/User-Site im sys.path). Das Skript
    importiert nur Pillow, nichts aus app.*. Netz-Isolation macht das
    Skript selbst (image_decode._isolate_network, best effort)."""
    return [sys.executable, "-I", str(_WORKER_SCRIPT)]


class _OutputTooLarge(Exception):
    pass


class _IsolationState:
    """Netz-Isolation des Dekodierers (Security-Audit 2026-11, Runde 3):
    das erste Statusbyte eines Workers wird gemerkt; fehlt die Isolation,
    gibt es GENAU EINE Warnung pro API-Prozess (nicht pro Dekodierung)."""

    def __init__(self) -> None:
        self.isolated: bool | None = None
        self._lock = threading.Lock()

    def report(self, isolated: bool) -> None:
        with self._lock:
            if self.isolated is not None:
                return
            self.isolated = isolated
        if not isolated:
            logger.warning(
                "Dekodierer ohne Netz-Isolation (unshare nicht erlaubt): "
                "rlimits und leere Umgebung greifen weiter, ein Decoder-Exploit "
                "erreicht aber das interne Netz."
            )


_isolation_state = _IsolationState()
_STATUS_BYTES = {
    image_decode.STATUS_ISOLATED: True,
    image_decode.STATUS_NOT_ISOLATED: False,
}


_EXIT_POLL_SECONDS = 0.005


def _kill_group(proc: subprocess.Popen) -> None:
    """SIGKILL an die ganze Prozessgruppe des Kinds (start_new_session):
    trifft auch Enkel, die das Kind trotz RLIMIT_NPROC gestartet hat.

    Runde 4: nur solange der Leader NICHT geerntet ist. Ein Zombie haelt PID
    und PGID fest; nach dem Reap kann die PID neu vergeben sein und killpg
    traefe eine fremde Prozessgruppe."""
    if proc.returncode is not None:
        return
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass


def _wait_exited_unreaped(proc: subprocess.Popen, deadline: float) -> None:
    """Wartet bis der Leader beendet ist, ohne ihn zu ernten
    (waitid WNOWAIT): die PID bleibt reserviert, killpg danach ist sicher.
    Wirft subprocess.TimeoutExpired nach der Deadline."""
    while True:
        info = os.waitid(os.P_PID, proc.pid, os.WEXITED | os.WNOHANG | os.WNOWAIT)
        if info is not None and info.si_pid == proc.pid:
            return
        if time.monotonic() >= deadline:
            raise subprocess.TimeoutExpired(proc.args, DECODE_TIMEOUT_SECONDS)
        time.sleep(_EXIT_POLL_SECONDS)


def _feed_stdin(pipe, payload: bytes) -> None:  # noqa: ANN001
    """Schreibt den Auftrag in einem eigenen Thread (kein Deadlock, wenn das
    Kind gleichzeitig Ausgabe schreibt oder stdin nicht liest)."""
    try:
        pipe.write(payload)
    except (OSError, ValueError):
        pass
    finally:
        try:
            pipe.close()
        except OSError:
            pass


def _collect(proc: subprocess.Popen, deadline: float) -> tuple[bytes, bytes]:
    """Liest stdout/stderr des Kinds bis EOF mit harten Obergrenzen. Wirft
    subprocess.TimeoutExpired bzw. _OutputTooLarge (das Kind laeuft dann
    noch, der Caller killt es)."""
    assert proc.stdout is not None and proc.stderr is not None
    out_fd, err_fd = proc.stdout.fileno(), proc.stderr.fileno()
    caps = {out_fd: DECODE_MAX_OUTPUT_BYTES, err_fd: DECODE_STDERR_MAX_BYTES}
    bufs: dict[int, bytearray] = {out_fd: bytearray(), err_fd: bytearray()}
    with selectors.DefaultSelector() as sel:
        for fd in caps:
            sel.register(fd, selectors.EVENT_READ)
        while sel.get_map():
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise subprocess.TimeoutExpired(proc.args, DECODE_TIMEOUT_SECONDS)
            for key, _ in sel.select(remaining):
                fd = key.fd
                chunk = os.read(fd, _READ_CHUNK)
                if not chunk:
                    sel.unregister(fd)
                    continue
                if len(bufs[fd]) + len(chunk) > caps[fd]:
                    raise _OutputTooLarge()
                bufs[fd] += chunk
    return bytes(bufs[out_fd]), bytes(bufs[err_fd])


def _run_decoder(
    data: bytes,
    mode: str,
    formats: tuple[str, ...],
    max_edge: int,
    max_pixels: int,
    small_edge: int = 0,
    memory_limit: int | None = None,
) -> list[bytes]:
    """Startet image_decode als kurzlebigen Subprozess (leere Umgebung, also
    keine Secrets) und liefert die erzeugten JPEGs. Absturz (Signal),
    Speicher-/Zeitueberschreitung, zu viel Ausgabe und abgelehnte Quellen
    -> PreviewError. memory_limit None = DECODE_MEMORY_LIMIT_BYTES (zur
    Laufzeit gelesen). Blockierend -> nur im Threadpool bzw. unter dem
    Build-Semaphore."""
    header = json.dumps(
        {
            "mode": mode,
            "formats": list(formats),
            "maxEdge": max_edge,
            "maxPixels": max_pixels,
            "smallEdge": small_edge,
            "memoryLimit": (
                DECODE_MEMORY_LIMIT_BYTES if memory_limit is None else memory_limit
            ),
            "cpuSeconds": DECODE_CPU_SECONDS,
        }
    ).encode()
    deadline = time.monotonic() + DECODE_TIMEOUT_SECONDS
    try:
        proc = subprocess.Popen(
            _worker_command(),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env={},
            # Eigene Sitzung/Prozessgruppe -> killpg im finally erwischt alles.
            start_new_session=True,
        )
    except OSError as exc:
        # Prozessstart scheitert (z.B. EAGAIN/ENOMEM): Serverlast, nicht die Quelle.
        logger.error("Dekodierer konnte nicht starten: %s", exc)
        raise PreviewBusy("Dekodierer nicht startbar.") from exc
    writer = threading.Thread(
        target=_feed_stdin, args=(proc.stdin, header + b"\n" + data), daemon=True
    )
    try:
        writer.start()
        try:
            out, err = _collect(proc, deadline)
            # Nicht ernten (kein proc.wait): erst killpg im finally, dann Reap.
            _wait_exited_unreaped(proc, deadline + 0.1)
        except subprocess.TimeoutExpired as exc:
            logger.warning("Dekodierer nach %ss abgebrochen", DECODE_TIMEOUT_SECONDS)
            raise PreviewError("Dekodierung dauerte zu lange.") from exc
        except _OutputTooLarge as exc:
            logger.warning("Dekodierer-Ausgabe ueber dem Limit, Prozess gekillt")
            raise PreviewError("Dekodierer-Ausgabe zu gross.") from exc
    finally:
        # Immer die ganze Gruppe killen, auch nach normalem Exit (Reste) --
        # VOR dem Reap, solange der Leader-Zombie die PGID festhaelt.
        _kill_group(proc)
        returncode = proc.wait()
        for pipe in (proc.stdout, proc.stderr):
            if pipe is not None:
                pipe.close()
        writer.join(timeout=5)
    # Erstes stdout-Byte = Isolationsstatus des Workers.
    status = _STATUS_BYTES.get(out[0]) if out else None
    if status is not None:
        _isolation_state.report(status)
    stderr = err.decode("utf-8", "replace")[-500:]
    if returncode == image_decode.EXIT_REJECTED:
        raise PreviewError(stderr or "Quelle abgelehnt.")
    if returncode != 0:
        if returncode < 0:
            # Signal (SIGSEGV, SIGKILL durch RLIMIT_CPU ...): auffaellig, loggen.
            logger.warning("Dekodierer durch Signal %d beendet: %s", -returncode, stderr)
            raise PreviewError(f"Dekodierung abgebrochen (Signal {-returncode}).")
        logger.warning("Dekodierer Exit %d: %s", returncode, stderr)
        raise PreviewError(f"Dekodierung abgebrochen (Exit {returncode}).")
    if status is None:
        raise PreviewError("Dekodierer-Ausgabe unvollstaendig.")
    blobs: list[bytes] = []
    pos = 1
    while pos < len(out):
        if pos + 4 > len(out):
            raise PreviewError("Dekodierer-Ausgabe unvollstaendig.")
        size = int.from_bytes(out[pos:pos + 4], "big")
        pos += 4
        blob = out[pos:pos + size]
        if len(blob) != size or not blob.startswith(b"\xff\xd8\xff"):
            raise PreviewError("Dekodierer-Ausgabe unvollstaendig.")
        blobs.append(blob)
        pos += size
    expected = 1 if mode == "preview" else 2
    if len(blobs) != expected:
        raise PreviewError("Dekodierer-Ausgabe unvollstaendig.")
    return blobs


def jpeg_size(data: bytes) -> tuple[int, int]:
    """(Breite, Hoehe) aus dem ersten SOF-Segment eines JPEGs. Nur fuer das
    eigene, vom Dekodierer erzeugte JPEG gedacht (kein Dekodieren im
    API-Prozess). Wirft PreviewError, wenn kein Frame-Header gefunden wird."""
    pos = 2
    n = len(data)
    while pos + 4 <= n:
        if data[pos] != 0xFF:
            raise PreviewError("JPEG-Struktur ungueltig.")
        marker = data[pos + 1]
        if marker == 0xFF:
            pos += 1
            continue
        length = int.from_bytes(data[pos + 2:pos + 4], "big")
        if 0xC0 <= marker <= 0xCF and marker not in (0xC4, 0xC8, 0xCC):
            if pos + 9 > n:
                break
            height = int.from_bytes(data[pos + 5:pos + 7], "big")
            width = int.from_bytes(data[pos + 7:pos + 9], "big")
            return width, height
        pos += 2 + length
    raise PreviewError("JPEG ohne Frame-Header.")


def render_preview(data: bytes) -> tuple[bytes, int, int]:
    """JPEG-Bytes -> (verkleinertes, metadatenfreies JPEG, Breite, Hoehe).
    Dekodieren und Neu-Kodieren nur im Subprozess. Blockierend -> nur im
    Threadpool bzw. ueber build_preview. Wirft PreviewError."""
    # Modul-Grenze zur Laufzeit lesen (Tests patchen sie).
    jpeg = _run_decoder(
        data, "preview", ("JPEG",), PREVIEW_MAX_EDGE, MAX_SOURCE_PIXELS
    )[0]
    width, height = jpeg_size(jpeg)
    return jpeg, width, height


def _acquire_build_slot() -> None:
    if not _BUILD_SEMAPHORE.acquire(timeout=BUILD_SLOT_TIMEOUT_SECONDS):
        raise PreviewBusy("Kein freier Vorschau-Slot.")


def build_preview(data: bytes) -> tuple[bytes, int, int]:
    """render_preview unter dem prozessweiten Build-Semaphore. Blockierend
    -> Threadpool. Wirft PreviewError bzw. PreviewBusy (kein freier Slot)."""
    _acquire_build_slot()
    try:
        return render_preview(data)
    finally:
        _BUILD_SEMAPHORE.release()
