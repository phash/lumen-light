"""Serverseitige Marketplace-Vorschau (Review 2026-11, M3).

Oeffentliche Presets zeigen im Marketplace ein Vorschaubild. Frueher wurde
dafuer das Original des Creators (volle Aufloesung, ggf. mit Metadaten, die
der Client-EXIF-Strip verpasst hat) per Pre-Signed GET ausgeliefert. Jetzt
erzeugt der Server beim Veroeffentlichen ein eigenes JPEG:

- Quelle: das bestaetigte (ready) JPEG des Users aus S3 (Threadpool).
- Pillow: Orientierung anwenden, auf max. PREVIEW_MAX_EDGE px verkleinern,
  als frisches RGB-Bild ohne EXIF/ICC/IPTC/XMP neu kodieren.
- Ablage unter <uid>/previews/<preset_id>-<version>.jpg (versioniert, Review
  2026-11 r2), Key in presets.preview_key.

Der Marketplace signiert ausschliesslich preview_key, nie Originale.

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
from uuid import UUID

from fastapi import HTTPException, status
from fastapi.concurrency import run_in_threadpool
from limits import parse as parse_limit
from PIL import Image as PILImage
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app import image_decode
from app.models import Image, Preset
from app.storage import ObjectNotFound, StorageService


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
# Obergrenze der Quelldatei, die in den API-Speicher geladen wird (M1).
# Handy-/Kamera-JPEGs liegen deutlich darunter.
MAX_SOURCE_BYTES = 25 * 1024 * 1024
# Prozessweit hoechstens so viele gleichzeitige Builds (M1): jeder haelt
# Quelle (bis MAX_SOURCE_BYTES) plus dekodierte Pixel im Speicher.
MAX_CONCURRENT_BUILDS = 2
_BUILD_SEMAPHORE = threading.BoundedSemaphore(MAX_CONCURRENT_BUILDS)
# So lange wartet ein Build (im Threadpool) auf einen freien Slot -> 503.
BUILD_SLOT_TIMEOUT_SECONDS = 20.0
# Eigenes Limit fuer vorschau-erzeugende Requests pro User (zusaetzlich zu
# den 60/min der Preset-Endpoints): Publish/Unpublish-Toggeln erzeugt
# jedes Mal einen neuen Build.
PREVIEW_BUILDS_PER_MINUTE = 10
_BUILD_RATE = parse_limit(f"{PREVIEW_BUILDS_PER_MINUTE}/minute")

INVALID_PREVIEW_DETAIL = "Vorschaubild ungültig — bitte ein anderes JPEG wählen."
BUSY_PREVIEW_DETAIL = (
    "Vorschau-Erzeugung gerade ausgelastet — bitte gleich erneut versuchen."
)
RATE_PREVIEW_DETAIL = (
    "Zu viele Vorschau-Erzeugungen — bitte warte eine Minute."
)


class PreviewError(ValueError):
    """Quelle ist kein verarbeitbares Bild (kaputt, zu gross, Bombe,
    unerlaubter JPEG-Frame-Typ, Absturz/Limit im Dekodier-Subprozess)."""


class PreviewBusy(RuntimeError):
    """Kein freier Build-Slot innerhalb von BUILD_SLOT_TIMEOUT_SECONDS."""


def check_preview_build_rate(user_id: UUID) -> None:
    """429, wenn der User sein Build-Kontingent pro Minute verbraucht hat.
    Nutzt den Storage des globalen slowapi-Limiters (Redis in Prod)."""
    from app.rate_limit import limiter

    if not limiter.enabled:
        return
    if not limiter.limiter.hit(_BUILD_RATE, "preview-build", str(user_id)):
        raise HTTPException(
            status_code=status.HTTP_429_TOO_MANY_REQUESTS,
            detail=RATE_PREVIEW_DETAIL,
        )


# ---------- Dekodieren im Subprozess (Security-Audit 2026-11, B-1) ----------

# Adressraum-Grenze des Dekodier-Subprozesses (RLIMIT_AS). API-Pfade
# (Marketplace-Vorschau, Browser-Upload) dekodieren nur JPEG, das per
# draft() direkt verkleinert dekodiert wird -> 768 MB reichen und begrenzen
# 4 API-Worker x 2 Slots auf ~6 GB im schlimmsten Fall.
DECODE_MEMORY_LIMIT_BYTES = 768 * 1024 * 1024
# Backfill-Skript (PNG/TIFF bis 100 MP ohne DCT-Skalierung: RGBA + RGB-Kopie
# ~ 700 MB plus Interpreter) laeuft als Einzelprozess mit mehr Spielraum.
BACKFILL_DECODE_MEMORY_LIMIT_BYTES = 1536 * 1024 * 1024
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


def render_preview(data: bytes) -> bytes:
    """JPEG-Bytes -> verkleinertes, metadatenfreies JPEG. Wirft PreviewError."""
    # Modul-Grenze zur Laufzeit lesen (Tests patchen sie).
    return _run_decoder(data, "preview", ("JPEG",), PREVIEW_MAX_EDGE, MAX_SOURCE_PIXELS)[0]


def _acquire_build_slot() -> None:
    if not _BUILD_SEMAPHORE.acquire(timeout=BUILD_SLOT_TIMEOUT_SECONDS):
        raise PreviewBusy("Kein freier Vorschau-Slot.")


def _build_preview(storage: StorageService, source_key: str, preview_key: str) -> None:
    """Blockierend (boto3 + Pillow) — nur im Threadpool aufrufen. Der
    Semaphore deckt Download UND Dekodieren ab (beides speicherintensiv)."""
    _acquire_build_slot()
    try:
        try:
            data = storage.get_bytes(source_key, MAX_SOURCE_BYTES)
        except ValueError as exc:
            raise PreviewError(str(exc)) from exc
        rendered = render_preview(data)
        del data
        storage.put_bytes(preview_key, rendered, "image/jpeg")
    finally:
        _BUILD_SEMAPHORE.release()


# ---------- H2a: Vorschaubilder pro Bild ----------

# Lange Kante der beiden gespeicherten Groessen: Liste/Kachel und Lupe.
THUMB_EDGE = 400
THUMB_PREVIEW_EDGE = PREVIEW_MAX_EDGE  # 1600
# Browser-Upload (PUT /images/{id}/thumbnail): bewusst unter dem globalen
# Body-Limit (1 MiB inkl. Multipart-Overhead), damit die eigene 413-Meldung
# greift. Ein 1600-px-JPEG q0.85 liegt typischerweise bei 200-600 KB.
THUMB_UPLOAD_MAX_BYTES = 1_000_000
# Browser-Upload: nur JPEG. Der Client schickt immer JPEG (canvas.toBlob).
# PNG bleibt draussen: ein 1-MB-PNG kann bis MAX_SOURCE_PIXELS aufblaehen,
# draft() hilft dort nicht (Decompression-Bomb, Security-Review H2a).
THUMB_UPLOAD_FORMATS: tuple[str, ...] = ("JPEG",)
# Pixel-Grenze fuer den Browser-Upload VOR dem Dekodieren. Der Client
# liefert hoechstens 1600 px lange Kante; 2048x2048 laesst Luft.
THUMB_UPLOAD_MAX_PIXELS = 2048 * 2048
# Backfill (bestehende Originale): auch PNG und TIFF, weil der Upload diese
# Typen annimmt und sie sonst nie ein Vorschaubild bekaemen. TIFF bleibt
# bewusst drin (Security-Audit 2026-11, Runde 2): der libtiff-Pfad ist
# abgesichert durch image_decode.check_tiff_compression (nur keine/LZW/
# Deflate/PackBits, kein JPEG-in-TIFF, kein BigTIFF) und laeuft wie alles
# im Subprozess mit rlimits, leerer Umgebung und Ausgabe-Limit.
THUMB_BACKFILL_FORMATS: tuple[str, ...] = ("JPEG", "PNG", "TIFF")


def render_thumbnails(
    data: bytes,
    formats: tuple[str, ...] = THUMB_UPLOAD_FORMATS,
    max_pixels: int = THUMB_UPLOAD_MAX_PIXELS,
    memory_limit: int | None = None,
) -> tuple[bytes, bytes]:
    """Bild-Bytes -> (400-px-JPEG, 1600-px-JPEG), beide ohne Metadaten.
    Einmal dekodieren (im Subprozess), die kleine Groesse aus der grossen
    ableiten. Kleine Quellen werden nicht hochskaliert. memory_limit None =
    API-Limit DECODE_MEMORY_LIMIT_BYTES. Wirft PreviewError."""
    small, large = _run_decoder(
        data, "thumbs", formats, THUMB_PREVIEW_EDGE, max_pixels, THUMB_EDGE,
        memory_limit,
    )
    return small, large


def build_thumbnails(
    data: bytes, formats: tuple[str, ...] = THUMB_UPLOAD_FORMATS
) -> tuple[bytes, bytes]:
    """render_thumbnails unter dem prozessweiten Build-Semaphore (teilt die
    Slots mit der Marketplace-Vorschau). Blockierend -> Threadpool."""
    _acquire_build_slot()
    try:
        return render_thumbnails(data, formats, THUMB_UPLOAD_MAX_PIXELS)
    finally:
        _BUILD_SEMAPHORE.release()


def build_thumbnails_from_storage(
    storage: StorageService,
    source_key: str,
    formats: tuple[str, ...] = THUMB_BACKFILL_FORMATS,
) -> tuple[bytes, bytes]:
    """Backfill: Original laden (max. MAX_SOURCE_BYTES) und rendern, mit
    BACKFILL_DECODE_MEMORY_LIMIT_BYTES (nur scripts.backfill_thumbnails). Der
    Semaphore deckt Download UND Dekodieren ab. Blockierend -> Threadpool.
    Wirft PreviewError (zu gross/kaputt), ObjectNotFound, PreviewBusy."""
    _acquire_build_slot()
    try:
        try:
            data = storage.get_bytes(source_key, MAX_SOURCE_BYTES)
        except ValueError as exc:
            raise PreviewError(str(exc)) from exc
        return render_thumbnails(
            data, formats, MAX_SOURCE_PIXELS, BACKFILL_DECODE_MEMORY_LIMIT_BYTES
        )
    finally:
        _BUILD_SEMAPHORE.release()


async def delete_preview_object(storage: StorageService, key: str | None) -> None:
    """Best-effort: Vorschau-Objekt loeschen. Ein Rest unter <uid>/previews/
    wird spaetestens beim Prefix-Purge (DELETE /me) entfernt."""
    if not key:
        return
    try:
        await run_in_threadpool(storage.delete, key)
    except Exception as exc:  # noqa: BLE001
        logger.warning("Vorschau %s konnte nicht geloescht werden: %s", key, exc)


def clear_preview(preset: Preset) -> str | None:
    """preview_key leeren; liefert den alten Key, den der Caller NACH dem
    Commit loeschen soll."""
    old = preset.preview_key
    preset.preview_key = None
    return old


async def sync_preset_preview(
    db: AsyncSession,
    storage: StorageService,
    preset: Preset,
    *,
    force: bool = False,
    rate_limited: bool = True,
) -> str | None:
    """Bringt preset.preview_key in Einklang mit visibility/preview_image_id.

    - public + bestaetigtes, eigenes JPEG als Vorschaubild -> Vorschau (neu)
      erzeugen, wenn force oder noch keine existiert. Jede Erzeugung schreibt
      einen NEUEN versionierten Key; der bisherige bleibt bis zum Commit
      unangetastet (Rollback laesst S3 konsistent).
    - sonst -> preview_key auf None.

    Liefert den abgeloesten Key, den der Caller NACH erfolgreichem Commit
    loeschen soll (delete_preview_object). Schlaegt der Commit fehl, muss
    der Caller stattdessen den neuen preset.preview_key loeschen.

    Wirft HTTPException(400) bei unverarbeitbarer Quelle, 429 bei
    ueberschrittenem Build-Limit, 503 ohne freien Build-Slot. Commit macht
    der Caller."""
    if preset.visibility != "public" or preset.preview_image_id is None:
        return clear_preview(preset)

    img = (
        await db.execute(
            select(Image).where(
                Image.id == preset.preview_image_id,
                # L8: nur Bilder des Preset-Owners (Defense in Depth zur
                # Pruefung im Router).
                Image.user_id == preset.user_id,
            )
        )
    ).scalar_one_or_none()
    # Nur bestaetigte Uploads: pending/failed koennen ungepruefte Bytes
    # enthalten. Ohne Quelle keine Vorschau (previewUrl null).
    if img is None or img.upload_state != "ready" or img.content_type != "image/jpeg":
        return clear_preview(preset)

    if preset.preview_key is not None and not force:
        return None

    if rate_limited:
        check_preview_build_rate(preset.user_id)
    key = storage.make_preview_key(preset.user_id, preset.id)
    try:
        await run_in_threadpool(_build_preview, storage, img.bucket_key, key)
    except (PreviewError, ObjectNotFound) as exc:
        logger.info("Vorschau fuer Preset %s abgelehnt: %s", preset.id, exc)
        raise HTTPException(status_code=400, detail=INVALID_PREVIEW_DETAIL) from exc
    except PreviewBusy as exc:
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE, detail=BUSY_PREVIEW_DETAIL
        ) from exc
    # Race mit DELETE /images: waehrend des (sekundenlangen) Builds kann die
    # Quelle geloescht worden sein. Erst JETZT unter Lesesperre bis zum
    # Commit des Callers nachpruefen (nicht ueber den ganzen Build halten,
    # das blockierte Thumbnail-Commits und Deletes): ein spaeteres DELETE
    # wartet so auf unseren Commit und raeumt dann den neuen preview_key mit.
    still_ready = (
        await db.execute(
            select(Image.id)
            .where(
                Image.id == img.id,
                Image.user_id == preset.user_id,
                Image.upload_state == "ready",
            )
            .with_for_update(read=True)
        )
    ).scalar_one_or_none()
    if still_ready is None:
        logger.info("Vorschaubild fuer Preset %s waehrend des Builds weg", preset.id)
        await delete_preview_object(storage, key)
        gone = (
            await db.execute(select(Image.id).where(Image.id == img.id))
        ).scalar_one_or_none() is None
        if gone:
            # FK hat preview_image_id in der DB schon geleert — ORM-Stand
            # angleichen, damit der Commit keinen toten Verweis schreibt.
            preset.preview_image_id = None
        return clear_preview(preset)
    old = preset.preview_key
    preset.preview_key = key
    return old
