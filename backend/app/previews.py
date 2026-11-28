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
Umgebung; JPEGs ausser SOF0/1/2 werden vorher abgelehnt.
"""
from __future__ import annotations

import json
import logging
import subprocess
import sys
import threading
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

# Adressraum-Grenze des Dekodier-Subprozesses (RLIMIT_AS). Reicht fuer eine
# 100-MP-Quelle ohne DCT-Skalierung (PNG/TIFF: RGBA + RGB-Kopie ~ 700 MB)
# plus Interpreter; ein Speicher-DoS endet am Limit statt im API-Prozess.
DECODE_MEMORY_LIMIT_BYTES = 1536 * 1024 * 1024
# CPU-Zeit (RLIMIT_CPU) und Wanduhr-Grenze pro Dekodierung.
DECODE_CPU_SECONDS = 20
DECODE_TIMEOUT_SECONDS = 30.0
_WORKER_SCRIPT = Path(image_decode.__file__).resolve()


def _worker_command() -> list[str]:
    """-I: isoliert (kein CWD/PYTHONPATH/User-Site im sys.path). Das Skript
    importiert nur Pillow, nichts aus app.*."""
    return [sys.executable, "-I", str(_WORKER_SCRIPT)]


def _run_decoder(
    data: bytes,
    mode: str,
    formats: tuple[str, ...],
    max_edge: int,
    max_pixels: int,
    small_edge: int = 0,
) -> list[bytes]:
    """Startet image_decode als kurzlebigen Subprozess (leere Umgebung, also
    keine Secrets) und liefert die erzeugten JPEGs. Absturz (Signal),
    Speicher-/Zeitueberschreitung und abgelehnte Quellen -> PreviewError.
    Blockierend -> nur im Threadpool bzw. unter dem Build-Semaphore."""
    header = json.dumps(
        {
            "mode": mode,
            "formats": list(formats),
            "maxEdge": max_edge,
            "maxPixels": max_pixels,
            "smallEdge": small_edge,
            "memoryLimit": DECODE_MEMORY_LIMIT_BYTES,
            "cpuSeconds": DECODE_CPU_SECONDS,
        }
    ).encode()
    try:
        proc = subprocess.run(
            _worker_command(),
            input=header + b"\n" + data,
            capture_output=True,
            timeout=DECODE_TIMEOUT_SECONDS,
            env={},
            check=False,
        )
    except subprocess.TimeoutExpired as exc:
        logger.warning("Dekodierer nach %ss abgebrochen", DECODE_TIMEOUT_SECONDS)
        raise PreviewError("Dekodierung dauerte zu lange.") from exc
    except OSError as exc:
        # Prozessstart scheitert (z.B. EAGAIN/ENOMEM): Serverlast, nicht die Quelle.
        logger.error("Dekodierer konnte nicht starten: %s", exc)
        raise PreviewBusy("Dekodierer nicht startbar.") from exc
    stderr = proc.stderr.decode("utf-8", "replace")[-500:]
    if proc.returncode == image_decode.EXIT_REJECTED:
        raise PreviewError(stderr or "Quelle abgelehnt.")
    if proc.returncode != 0:
        if proc.returncode < 0:
            # Signal (SIGSEGV, SIGKILL durch RLIMIT_CPU ...): auffaellig, loggen.
            logger.warning(
                "Dekodierer durch Signal %d beendet: %s", -proc.returncode, stderr
            )
            raise PreviewError(f"Dekodierung abgebrochen (Signal {-proc.returncode}).")
        logger.warning("Dekodierer Exit %d: %s", proc.returncode, stderr)
        raise PreviewError(f"Dekodierung abgebrochen (Exit {proc.returncode}).")
    out = proc.stdout
    blobs: list[bytes] = []
    pos = 0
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
THUMB_BACKFILL_FORMATS: tuple[str, ...] = ("JPEG", "PNG", "TIFF")


def render_thumbnails(
    data: bytes,
    formats: tuple[str, ...] = THUMB_UPLOAD_FORMATS,
    max_pixels: int = THUMB_UPLOAD_MAX_PIXELS,
) -> tuple[bytes, bytes]:
    """Bild-Bytes -> (400-px-JPEG, 1600-px-JPEG), beide ohne Metadaten.
    Einmal dekodieren (im Subprozess), die kleine Groesse aus der grossen
    ableiten. Kleine Quellen werden nicht hochskaliert. Wirft PreviewError."""
    small, large = _run_decoder(
        data, "thumbs", formats, THUMB_PREVIEW_EDGE, max_pixels, THUMB_EDGE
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
    """Backfill: Original laden (max. MAX_SOURCE_BYTES) und rendern. Der
    Semaphore deckt Download UND Dekodieren ab. Blockierend -> Threadpool.
    Wirft PreviewError (zu gross/kaputt), ObjectNotFound, PreviewBusy."""
    _acquire_build_slot()
    try:
        try:
            data = storage.get_bytes(source_key, MAX_SOURCE_BYTES)
        except ValueError as exc:
            raise PreviewError(str(exc)) from exc
        return render_thumbnails(data, formats, MAX_SOURCE_PIXELS)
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
    old = preset.preview_key
    preset.preview_key = key
    return old
