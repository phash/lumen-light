"""Download-Zaehlung ohne Personenbezug (N9).

client_hash = SHA-256(IP || Tagessalz). Der Tagessalz (32 Zufallsbytes je
UTC-Tag) liegt in Redis (`lumen:dl-salt:<JJJJ-MM-TT>`, SET NX EX 93600),
ohne Redis im Prozessspeicher. Die Prozess-Caches verfallen ebenfalls nach
spaetestens 26 h. Nie in Postgres: nach Ablauf des Salzes ist der Hash nicht
mehr einer IP zuzuordnen.
"""
from __future__ import annotations

import asyncio
import hashlib
import ipaddress
import os
import threading
import time
from datetime import date
from uuid import UUID

import redis
from sqlalchemy import update
from sqlalchemy.dialects.postgresql import insert as pg_insert
from sqlalchemy.ext.asyncio import AsyncSession

from app.models import Preset, PresetDownload

SALT_TTL_SECONDS = 93600  # 26 h

# Prozess-Caches: Tag -> (Salz, Ablaufzeitpunkt in Sekunden nach _now()).
# Kein Eintrag lebt laenger als 26 h nach dem Erzeugen (bzw. als der
# Schluessel in Redis), damit "verfaellt nach 26 Stunden" auch fuer den
# Arbeitsspeicher der API-Worker gilt.
_memory_salts: dict[date, tuple[bytes, float]] = {}
_redis_salts: dict[date, tuple[bytes, float]] = {}
_lock = threading.Lock()


def _now() -> float:
    """Uhr fuer die Cache-Ablaufzeiten (Tests ersetzen sie)."""
    return time.monotonic()


def _redis_uri() -> str | None:
    uri = os.environ.get("LUMEN_RATELIMIT_STORAGE", "memory://")
    return uri if uri.startswith(("redis://", "rediss://")) else None


def _prune(cache: dict[date, tuple[bytes, float]], day: date, now: float) -> None:
    """Entfernt fruehere Tage und abgelaufene Eintraege (unter _lock)."""
    for d in [d for d, (_, expires) in cache.items() if d < day or expires <= now]:
        cache.pop(d, None)


def _memory_salt(day: date) -> bytes:
    with _lock:
        now = _now()
        _prune(_memory_salts, day, now)
        entry = _memory_salts.get(day)
        if entry is None:
            entry = (os.urandom(32), now + SALT_TTL_SECONDS)
            _memory_salts[day] = entry
        return entry[0]


def daily_salt(day: date) -> bytes:
    uri = _redis_uri()
    if uri is None:
        return _memory_salt(day)
    with _lock:
        _prune(_redis_salts, day, _now())
        cached = _redis_salts.get(day)
    if cached is not None:
        return cached[0]
    key = f"lumen:dl-salt:{day.isoformat()}"
    try:
        client = redis.Redis.from_url(uri, socket_timeout=2, socket_connect_timeout=2)
        try:
            client.set(key, os.urandom(32), nx=True, ex=SALT_TTL_SECONDS)
            value = client.get(key)
            remaining_ms = client.pttl(key)
        finally:
            client.close()
        if isinstance(value, bytes) and len(value) == 32:
            # Lokal nie laenger als in Redis halten (Restlaufzeit des
            # Schluessels, hoechstens 26 h).
            ttl = SALT_TTL_SECONDS
            if isinstance(remaining_ms, int) and remaining_ms > 0:
                ttl = min(ttl, remaining_ms / 1000)
            with _lock:
                now = _now()
                _prune(_redis_salts, day, now)
                entry = _redis_salts.setdefault(day, (value, now + ttl))
                return entry[0]
    except redis.RedisError:
        pass
    # Redis-Ausfall: Prozessspeicher (Dedupe dann nur je Worker), nicht gecacht
    # als Redis-Salz, damit der naechste Aufruf Redis erneut versucht.
    return _memory_salt(day)


def client_key(ip: str) -> str:
    """Normalisierter Client-Schluessel: IPv4 unveraendert, IPv4-mapped IPv6
    -> IPv4, sonstiges IPv6 -> /64-Praefix. Ungueltig/leer -> Rohstring."""
    try:
        addr = ipaddress.ip_address(ip)
    except ValueError:
        return ip
    if isinstance(addr, ipaddress.IPv6Address):
        if addr.ipv4_mapped is not None:
            return str(addr.ipv4_mapped)
        net = ipaddress.ip_network(f"{addr}/64", strict=False)
        return str(net)
    return str(addr)


def request_client_key(request) -> str:
    """key_func fuer die Download-/Vorschau-Limits."""
    return client_key(request.client.host if request.client else "unknown")


def client_hash(ip: str, day: date) -> bytes:
    return hashlib.sha256(client_key(ip).encode("utf-8") + daily_salt(day)).digest()


async def record(session: AsyncSession, preset_id: UUID, ip: str, today: date) -> bool:
    """True, wenn dieser Client das Preset heute zum ersten Mal laedt (gezaehlt)."""
    digest = await asyncio.to_thread(client_hash, ip, today)
    row = (
        await session.execute(
            pg_insert(PresetDownload)
            .values(preset_id=preset_id, client_hash=digest, day=today)
            .on_conflict_do_nothing()
            .returning(PresetDownload.preset_id)
        )
    ).first()
    if row is None:
        await session.commit()
        return False
    await session.execute(
        update(Preset)
        .where(Preset.id == preset_id)
        # updated_at = Inhalts-/Moderationszeit: onupdate hier nicht ausloesen.
        .values(download_count=Preset.download_count + 1, updated_at=Preset.updated_at)
    )
    await session.commit()
    return True
