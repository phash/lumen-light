"""JWT-Verifikation gegen den Keycloak-Realm + JIT-User-Provisioning.

Lumen-Backend ist ein OIDC Resource Server: Tokens werden ausschliesslich
von Keycloak ausgestellt, hier nur verifiziert. Siehe ADR-010.
"""
from __future__ import annotations

import hashlib
import logging
import threading
import time
from datetime import datetime, timezone
from typing import Any

import httpx
import jwt
from fastapi import Depends, HTTPException, status
from fastapi.concurrency import run_in_threadpool
from fastapi.security import HTTPAuthorizationCredentials, HTTPBearer
from jwt.algorithms import RSAAlgorithm
from jwt.exceptions import PyJWTError
from sqlalchemy import select
from sqlalchemy.exc import IntegrityError
from sqlalchemy.ext.asyncio import AsyncSession

from app.config import settings
from app.database import get_db
from app.models import AccountTombstone, KeycloakDeletion, Preset, User


logger = logging.getLogger(__name__)


# Default-Presets, die bei JIT-Provisioning eines neuen Users angelegt werden.
# Spec: docs/03-datenmodell.md. Die genre-spezifischen Presets stammen
# aus typischen Lightroom-Empfehlungen fuer Anfaenger und sind bewusst
# moderat — sie sollen den Bild-Charakter unterstreichen, nicht
# uebertreiben.
_DEFAULT_PRESETS: list[dict] = [
    {
        "name": "Neutral",
        "adjustments": {k: 0 for k in (
            "exposure", "contrast", "highlights", "shadows", "whites",
            "blacks", "temperature", "tint", "vibrance", "saturation",
        )},
    },
    {
        "name": "Punchy",
        "adjustments": {
            "exposure": 0, "contrast": 0.30, "highlights": 0, "shadows": 0.15,
            "whites": 0, "blacks": -0.10, "temperature": 0, "tint": 0,
            "vibrance": 0.40, "saturation": 0,
        },
    },
    {
        "name": "Soft Mood",
        "adjustments": {
            "exposure": 0, "contrast": -0.15, "highlights": -0.30, "shadows": 0.20,
            "whites": -0.10, "blacks": 0.10, "temperature": 0.05, "tint": 0,
            "vibrance": -0.10, "saturation": 0,
        },
    },
    {
        "name": "Schwarzweiss-Vorbereitung",
        "adjustments": {
            "exposure": 0, "contrast": 0.20, "highlights": 0, "shadows": 0,
            "whites": 0, "blacks": 0, "temperature": 0, "tint": 0,
            "vibrance": 0, "saturation": -1.0,
        },
    },
    # --- Genre-Presets (Phase 5+) ---
    {
        # Hauttoene weich, Lichter zaehmen, Schatten oeffnen, leicht warm.
        "name": "Portrait",
        "adjustments": {
            "exposure": 0, "contrast": 0.10, "highlights": -0.20, "shadows": 0.20,
            "whites": -0.05, "blacks": 0.05, "temperature": 0.05, "tint": 0,
            "vibrance": 0.20, "saturation": 0,
        },
    },
    {
        # Drama im Himmel, Vordergrund auf, Gruen/Blau pop ueber Vibrance.
        "name": "Landschaft",
        "adjustments": {
            "exposure": 0, "contrast": 0.25, "highlights": -0.35, "shadows": 0.30,
            "whites": 0.15, "blacks": -0.10, "temperature": -0.05, "tint": 0,
            "vibrance": 0.40, "saturation": 0.10,
        },
    },
    {
        # Architektur: Kontrast, Linien betonen, leicht kuehl, gedaempfte Saettigung.
        "name": "Stadt",
        "adjustments": {
            "exposure": 0, "contrast": 0.30, "highlights": -0.20, "shadows": 0.15,
            "whites": 0.10, "blacks": -0.15, "temperature": -0.10, "tint": 0,
            "vibrance": 0.10, "saturation": -0.05,
        },
    },
    {
        # Wald/Wiese: lebendige Gruentoene, neutrale Farbtemperatur, weiche Schatten.
        "name": "Natur",
        "adjustments": {
            "exposure": 0, "contrast": 0.20, "highlights": -0.25, "shadows": 0.25,
            "whites": 0.05, "blacks": -0.05, "temperature": 0, "tint": 0,
            "vibrance": 0.45, "saturation": 0.05,
        },
    },
    {
        # Fell/Augen: Mid-Kontrast, leicht warm, moderate Vibrance.
        "name": "Tiere",
        "adjustments": {
            "exposure": 0, "contrast": 0.20, "highlights": -0.20, "shadows": 0.20,
            "whites": 0.05, "blacks": -0.10, "temperature": 0.05, "tint": 0,
            "vibrance": 0.25, "saturation": 0,
        },
    },
    {
        # Dynamik: Punch, tiefe Schwarz, Lichter unter Kontrolle.
        "name": "Sport",
        "adjustments": {
            "exposure": 0, "contrast": 0.35, "highlights": -0.25, "shadows": 0.10,
            "whites": 0.10, "blacks": -0.20, "temperature": 0, "tint": 0,
            "vibrance": 0.30, "saturation": 0.05,
        },
    },
    # --- Erweiterte Genre-Presets (Phase G+ / Onboarding-Wave) ---
    {
        # Insekten/Bluete: Klarheit fuer Mikro-Texturen, leichter Saettigungsboost
        # auf Bluetenfarben, Schaerfen im Detail-Bereich.
        "name": "Macro",
        "adjustments": {
            "exposure": 0, "contrast": 0.15, "highlights": -0.15, "shadows": 0.10,
            "whites": 0, "blacks": -0.05, "temperature": 0, "tint": 0,
            "vibrance": 0.20, "saturation": 0,
            "sharpness": 0.30, "noiseReduction": 0.10,
            "highlightRecovery": 0, "localContrast": 0.30,
        },
    },
    {
        # Sterne/Milchstrasse: Schatten oeffnen ohne Rauschen, leicht kuehl,
        # Highlights eindaempfen. Erwartet langes Belichten — wir setzen
        # Belichtung neutral, der Fotograf justiert nach.
        "name": "Astro",
        "adjustments": {
            "exposure": 0, "contrast": 0.30, "highlights": -0.40, "shadows": 0.50,
            "whites": -0.10, "blacks": -0.15, "temperature": -0.15, "tint": -0.05,
            "vibrance": 0.25, "saturation": 0,
            "sharpness": 0, "noiseReduction": 0.40,
            "highlightRecovery": 0, "localContrast": 0.20,
        },
    },
    {
        # Speisen: warm + appetitlich, Saettigung nur leicht (sonst Plastik-
        # Look), Klarheit gibt Textur (Brot, Soße).
        "name": "Food",
        "adjustments": {
            "exposure": 0.10, "contrast": 0.15, "highlights": -0.20, "shadows": 0.20,
            "whites": 0.05, "blacks": -0.05, "temperature": 0.10, "tint": 0,
            "vibrance": 0.30, "saturation": 0.05,
            "sharpness": 0.10, "noiseReduction": 0,
            "highlightRecovery": 0.20, "localContrast": 0.20,
        },
    },
    {
        # Hochzeit: weiches Hautlicht, romantisch, Lichter retten fuer
        # Brautkleid, Schatten oeffnen fuer Anzug.
        "name": "Hochzeit",
        "adjustments": {
            "exposure": 0.05, "contrast": 0, "highlights": -0.30, "shadows": 0.25,
            "whites": -0.10, "blacks": 0.05, "temperature": 0.05, "tint": 0,
            "vibrance": 0.15, "saturation": 0,
            "sharpness": 0, "noiseReduction": 0.10,
            "highlightRecovery": 0.40, "localContrast": -0.10,
        },
    },
    {
        # Innen/Indoor: typisch Mischlicht. Etwas waermer, Schatten auf,
        # leichte Rauschunterdrueckung als Default-Sicherheitsnetz.
        "name": "Innen",
        "adjustments": {
            "exposure": 0.20, "contrast": 0.10, "highlights": -0.10, "shadows": 0.30,
            "whites": 0, "blacks": -0.05, "temperature": 0.05, "tint": 0.05,
            "vibrance": 0.10, "saturation": 0,
            "sharpness": 0, "noiseReduction": 0.20,
            "highlightRecovery": 0, "localContrast": 0,
        },
    },
    {
        # Konzert/Buehne: harte Mischlicht-Farben, kraeftiger Look, tiefes
        # Schwarz fuer Bandhintergrund.
        "name": "Konzert",
        "adjustments": {
            "exposure": 0, "contrast": 0.40, "highlights": -0.30, "shadows": 0.05,
            "whites": 0.10, "blacks": -0.30, "temperature": -0.05, "tint": 0,
            "vibrance": 0.40, "saturation": 0.10,
            "sharpness": 0.10, "noiseReduction": 0.20,
            "highlightRecovery": 0.30, "localContrast": 0.20,
        },
    },
    {
        # Strand/Sommer: Sonne haerter, Hauttoene schuetzen, Wasser/Himmel pop.
        "name": "Strand",
        "adjustments": {
            "exposure": 0, "contrast": 0.15, "highlights": -0.30, "shadows": 0.10,
            "whites": -0.10, "blacks": -0.05, "temperature": -0.05, "tint": 0,
            "vibrance": 0.30, "saturation": 0,
            "sharpness": 0.10, "noiseReduction": 0,
            "highlightRecovery": 0.30, "localContrast": 0.10,
        },
    },
    {
        # Schnee/Winter: Weiss eindaempfen damit's nicht clipped, leicht kuehl
        # fuer Authentizitaet, Schatten oeffnen damit Details bleiben.
        "name": "Schnee",
        "adjustments": {
            "exposure": -0.15, "contrast": 0.10, "highlights": -0.20, "shadows": 0.20,
            "whites": -0.25, "blacks": 0, "temperature": -0.10, "tint": -0.05,
            "vibrance": 0.10, "saturation": 0,
            "sharpness": 0.05, "noiseReduction": 0.10,
            "highlightRecovery": 0.40, "localContrast": 0.10,
        },
    },
    {
        # Herbstfarben: Warme Saettigung, Mid-Kontrast, Klarheit fuer Laub.
        "name": "Herbst",
        "adjustments": {
            "exposure": 0, "contrast": 0.20, "highlights": -0.20, "shadows": 0.20,
            "whites": 0, "blacks": -0.05, "temperature": 0.10, "tint": 0.05,
            "vibrance": 0.40, "saturation": 0.10,
            "sharpness": 0.10, "noiseReduction": 0,
            "highlightRecovery": 0, "localContrast": 0.20,
        },
    },
    {
        # Architektur-Detail: Klarheit auf Texturen, leicht kuehl, harte Linien.
        "name": "Architektur-Detail",
        "adjustments": {
            "exposure": 0, "contrast": 0.25, "highlights": -0.15, "shadows": 0.15,
            "whites": 0.05, "blacks": -0.10, "temperature": -0.05, "tint": 0,
            "vibrance": 0, "saturation": -0.05,
            "sharpness": 0.20, "noiseReduction": 0,
            "highlightRecovery": 0, "localContrast": 0.40,
        },
    },
]


bearer_scheme = HTTPBearer(auto_error=False)


# ----- JWK-Set Cache -----

class _JwkCache:
    """In-memory Cache fuer das JWK-Set des Keycloak-Realms.

    TTL aus settings.jwk_cache_seconds. Bei Cache-Miss oder Expiry wird das
    Set frisch geholt. Bei kid-Miss (Token verweist auf einen Schluessel,
    den wir noch nicht kennen) wird neu geladen — das deckt den Key-
    Rotation-Fall ab. Dieser kid-Miss-Refetch ist auf einen pro
    KID_MISS_REFETCH_SECONDS gedrosselt und per Lock serialisiert: sonst
    loest jedes gefaelschte Token mit Zufalls-kid einen blockierenden
    HTTP-Call gegen Keycloak aus (DoS auf Threadpool + Keycloak).
    """

    KID_MISS_REFETCH_SECONDS = 30.0
    # Keycloak-Ausfall: abgelaufene Keys hoechstens so lange ueber die TTL
    # hinaus weiter nutzen, danach fail closed (503).
    STALE_GRACE_SECONDS = 3600.0
    # Nach einem fehlgeschlagenen Abruf so lange keinen neuen versuchen —
    # sonst blockiert jeder Request bis zu 5 s unter dem Lock.
    FETCH_FAILURE_BACKOFF_SECONDS = 15.0

    def __init__(self) -> None:
        self._keys_by_kid: dict[str, dict[str, Any]] = {}
        # -inf = nie geladen: gilt unabhaengig von der Host-Uptime als abgelaufen.
        self._fetched_at: float = float("-inf")
        self._failed_at: float | None = None
        self._lock = threading.Lock()

    def _within_stale_grace(self) -> bool:
        age = time.monotonic() - self._fetched_at
        return age <= settings.jwk_cache_seconds + self.STALE_GRACE_SECONDS

    def _in_failure_backoff(self) -> bool:
        return (
            self._failed_at is not None
            and time.monotonic() - self._failed_at < self.FETCH_FAILURE_BACKOFF_SECONDS
        )

    def _is_expired(self) -> bool:
        return (time.monotonic() - self._fetched_at) > settings.jwk_cache_seconds

    def _fetch(self) -> None:
        """JWKS laden. Netz-/HTTP-/JSON-Fehler -> 503 (Keycloak nicht
        erreichbar) statt eines nackten 500. Bereits gecachte Keys bleiben
        dabei erhalten (siehe get())."""
        try:
            with httpx.Client(timeout=5.0) as c:
                r = c.get(jwks_url())
                r.raise_for_status()
                data = r.json()
            keys = {
                k["kid"]: k
                for k in data.get("keys", [])
                if isinstance(k, dict) and isinstance(k.get("kid"), str)
            }
        except (httpx.HTTPError, ValueError, AttributeError) as exc:
            logger.warning("JWKS-Abruf fehlgeschlagen: %s", exc)
            raise HTTPException(
                status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
                detail="Anmeldedienst vorübergehend nicht erreichbar.",
            ) from exc
        self._keys_by_kid = keys
        self._fetched_at = time.monotonic()

    def peek(self, kid: str) -> dict[str, Any] | None:
        """Nur Cache, nie Netzwerk — fuer das Rate-Limit-Keying."""
        if self._is_expired():
            return None
        return self._keys_by_kid.get(kid)

    def _fallback(self, kid: str) -> dict[str, Any]:
        """Kein (erfolgreicher) Abruf moeglich: gecachten Key nutzen, falls
        er noch frisch oder innerhalb der Gnadenfrist ist. Sonst sofort
        abweisen — 401, wenn der Cache frisch ist und nur der kid fehlt
        (gefaelschtes Token), 503, wenn der Cache leer/abgelaufen ist."""
        jwk = self._keys_by_kid.get(kid)
        if jwk is not None and (not self._is_expired() or self._within_stale_grace()):
            return jwk
        if not self._is_expired():
            raise HTTPException(
                status_code=status.HTTP_401_UNAUTHORIZED,
                detail="Token-Signatur konnte nicht verifiziert werden (kid unbekannt).",
            )
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail="Anmeldedienst vorübergehend nicht erreichbar.",
        )

    def _needs_fetch(self, kid: str) -> bool:
        return self._is_expired() or kid not in self._keys_by_kid

    def get(self, kid: str) -> dict[str, Any]:
        if not self._needs_fetch(kid):
            return self._keys_by_kid[kid]
        # Backoff VOR dem Lock pruefen: waehrend eines Keycloak-Ausfalls
        # sollen Requests nicht hintereinander am Lock warten.
        if self._in_failure_backoff():
            return self._fallback(kid)
        with self._lock:
            # Double-Checked: ein paralleler Thread hat evtl. schon geladen
            # oder ist eben gescheitert.
            if not self._needs_fetch(kid):
                return self._keys_by_kid[kid]
            if self._in_failure_backoff():
                return self._fallback(kid)
            if not self._is_expired() and (
                time.monotonic() - self._fetched_at < self.KID_MISS_REFETCH_SECONDS
            ):
                # kid-Miss bei frischem Cache: gedrosselt, kein Abruf.
                return self._fallback(kid)
            try:
                self._fetch()
            except HTTPException:
                # Jeder Fehlschlag (Kaltstart, Expiry, kid-Miss) startet den
                # Backoff — sonst loest jeder Request einen neuen Abruf aus.
                self._failed_at = time.monotonic()
                return self._fallback(kid)
            self._failed_at = None
        if kid not in self._keys_by_kid:
            raise HTTPException(
                status_code=status.HTTP_401_UNAUTHORIZED,
                detail="Token-Signatur konnte nicht verifiziert werden (kid unbekannt).",
            )
        return self._keys_by_kid[kid]

    def reset(self) -> None:
        """Fuer Tests: Cache nach Container-Restart invalidieren."""
        self._keys_by_kid = {}
        self._fetched_at = float("-inf")
        self._failed_at = None


_jwk_cache = _JwkCache()


def jwks_url() -> str:
    """JWKS-Endpoint. Mit KEYCLOAK_INTERNAL_URL intern (Container-Netz),
    sonst ueber den oeffentlichen Issuer. Die iss-Pruefung bleibt in jedem
    Fall gegen settings.keycloak_issuer."""
    from app.keycloak_admin import realm_base_url

    return realm_base_url() + "/protocol/openid-connect/certs"


# Feste 401-Meldung: die PyJWT-Exception-Texte verraten Details der
# Pruefung (Audience/Issuer-Werte, welcher Claim fehlt) — die gehoeren ins
# Log, nicht an den Client.
_INVALID_TOKEN_DETAIL = "Token ungültig."


def _verify_with_jwk(token: str, jwk: dict[str, Any]) -> dict[str, Any]:
    """Signatur + Claims pruefen. Wirft PyJWTError/ValueError bei Fehlern."""
    # JWK-Dict in einen RSA-Public-Key fuer pyjwt umwandeln. RSAAlgorithm.
    # from_jwk akzeptiert dict oder JSON-String — wir nutzen den dict-Pfad.
    public_key = RSAAlgorithm.from_jwk(jwk)
    # Whitelist statt Header-Wert: verhindert "alg confusion" (Token mit
    # alg=HS256, das die Bibliothek mit dem RSA-Public-Key als HMAC-Secret
    # verifizieren wuerde). Keycloak signiert ausschliesslich RS256.
    return jwt.decode(
        token,
        public_key,  # type: ignore[arg-type]
        algorithms=["RS256"],
        audience=settings.keycloak_audience,
        issuer=settings.keycloak_issuer,
        # exp/iat/sub muessen vorhanden sein: ohne exp waere ein Token ewig
        # gueltig, ohne iat greift der Loesch-Grabstein (iat <= deleted_at)
        # nicht, ohne sub gibt es keine Identitaet.
        options={"require": ["exp", "iat", "sub"]},
        # Kleine Toleranz gegen Clock-Skew zwischen Keycloak und API-Host,
        # damit frische Tokens nicht an exp/nbf-Grenzen 401en.
        leeway=30,
    )


def verified_claims_cached(token: str) -> dict[str, Any] | None:
    """Token nur gegen bereits gecachte JWKs pruefen (kein Netzwerk).
    None bei jedem Fehler. Fuer das Rate-Limit-Keying: nur verifizierte
    Tokens bekommen einen eigenen User-Bucket."""
    try:
        kid = jwt.get_unverified_header(token).get("kid")
        if not isinstance(kid, str):
            return None
        jwk = _jwk_cache.peek(kid)
        if jwk is None:
            return None
        return _verify_with_jwk(token, jwk)
    except (PyJWTError, ValueError, TypeError, KeyError):
        return None


def _decode_token(token: str) -> dict[str, Any]:
    try:
        header = jwt.get_unverified_header(token)
    except PyJWTError as exc:
        raise HTTPException(status_code=401, detail="Token-Header unlesbar.") from exc

    kid = header.get("kid")
    # isinstance: ein Listen-/Dict-kid waere unhashable -> TypeError -> 500.
    # (PyJWT >= 2.10 lehnt solche Header bereits selbst ab — Defense in Depth.)
    if not isinstance(kid, str) or not kid:
        raise HTTPException(status_code=401, detail="Token ohne gültigen kid-Header.")

    jwk = _jwk_cache.get(kid)
    try:
        return _verify_with_jwk(token, jwk)
    except (PyJWTError, ValueError) as exc:
        raise HTTPException(status_code=401, detail=_INVALID_TOKEN_DETAIL) from exc


# ----- JIT-User-Provisioning -----

def hash_sub(sub: str) -> str:
    """SHA-256 des Keycloak-sub — Grabstein-Schluessel ohne Klartext-ID."""
    return hashlib.sha256(sub.encode("utf-8")).hexdigest()


async def _reject_if_tombstoned(db: AsyncSession, sub: str, iat: Any) -> bool:
    """Blockt die JIT-Wiederbelebung eines geloeschten Accounts durch einen
    Token, der VOR der Loeschung ausgestellt wurde (iat <= deleted_at).
    Ein nach der Loeschung neu ausgestellter Token (erneuter Login, falls der
    KC-Account noch existiert) darf dagegen frisch provisionieren.

    Liefert True, wenn der geloeschte Account gesperrt war — der neue User
    wird dann gesperrt angelegt (keine Ban-Umgehung per Selbstloeschung)."""
    tomb = (
        await db.execute(
            select(AccountTombstone).where(AccountTombstone.sub_hash == hash_sub(sub))
        )
    ).scalar_one_or_none()
    if tomb is None:
        return False
    try:
        issued = datetime.fromtimestamp(float(iat), tz=timezone.utc)
    except (TypeError, ValueError, OverflowError):
        issued = None
    if issued is None or issued <= tomb.deleted_at:
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail="Konto wurde gelöscht — bitte erneut anmelden.",
        )
    return tomb.banned


_DELETION_PENDING_DETAIL = (
    "Die Löschung deines Kontos wird noch abgeschlossen — "
    "bitte melde dich später erneut an."
)

# Runde 2: der Janitor hat aufgegeben (attempts >= Maximum) — Warten hilft
# dann nicht mehr, der User braucht einen anderen Hinweis.
_DELETION_GIVEN_UP_DETAIL = (
    "Die Löschung deines Kontos konnte nicht automatisch abgeschlossen "
    "werden — bitte kontaktiere den Support."
)


async def _settle_pending_keycloak_deletion(db: AsyncSession, sub: str) -> None:
    """B-7 (Audit 2026-11-28): vor dem Neu-Provisionieren eine noch offene
    KC-Loeschung aus DELETE /me (keycloak_deletions) aufloesen.

    - Service-Account konfiguriert: die Loeschung WIRD nachgeholt (Janitor
      mit Backoff). Neu provisionieren ist dann verboten (403), sonst
      loescht der Janitor spaeter das KC-Konto eines wieder aktiven Users
      und seine neuen Daten verwaisen (nicht mehr exportier-/loeschbar).
      Die Loeschabsicht (Art. 17) gewinnt; nach erfolgreicher KC-Loeschung
      kann sich der User neu registrieren (neuer sub).
    - Nicht konfiguriert: die Loeschung kann nie laufen, der KC-Account
      bleibt ohnehin bestehen. Ein erneuter Login (Token NACH der Loeschung
      ausgestellt, siehe _reject_if_tombstoned) provisioniert frisch und
      storniert die Vormerkung in derselben Transaktion — sonst traefe sie
      das aktive Konto, sobald die Credentials spaeter gesetzt werden.

    Kein Abgleich der KC-User-ID noetig: sub IST die KC-User-ID, und ein
    gueltiger Token nach deleted_at beweist, dass genau dieses KC-Konto
    noch existiert und aktiv ist."""
    from app import keycloak_admin

    pending = (
        await db.execute(
            select(KeycloakDeletion).where(KeycloakDeletion.keycloak_sub == sub)
        )
    ).scalar_one_or_none()
    if pending is None:
        return
    if keycloak_admin.is_configured():
        # Lokaler Import wie oben: janitor zieht Storage/boto3 nach.
        from app.janitor import KEYCLOAK_DELETE_MAX_ATTEMPTS

        given_up = pending.attempts >= KEYCLOAK_DELETE_MAX_ATTEMPTS
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail=_DELETION_GIVEN_UP_DETAIL if given_up else _DELETION_PENDING_DETAIL,
        )
    await db.delete(pending)


async def _get_or_create_user(
    db: AsyncSession, sub: str, email: str, iat: Any = None
) -> User:
    result = await db.execute(select(User).where(User.keycloak_sub == sub))
    user = result.scalar_one_or_none()
    if user is None:
        banned = await _reject_if_tombstoned(db, sub, iat)
        await _settle_pending_keycloak_deletion(db, sub)
        user = User(keycloak_sub=sub, email=email, is_disabled=banned)
        db.add(user)
        try:
            await db.flush()  # User-ID erzeugen, ohne zu committen
            for p in _DEFAULT_PRESETS:
                db.add(
                    Preset(user_id=user.id, name=p["name"], adjustments=p["adjustments"])
                )
            await db.commit()
        except IntegrityError:
            # Race: ein paralleler Erst-Request (SPA feuert direkt nach dem
            # Login mehrere Calls) hat den User mit demselben keycloak_sub
            # schon angelegt. Unique-Constraint greift -> wir rollen zurueck
            # und liefern die jetzt existierende Row (Upsert-Semantik), statt
            # einen 500 zu werfen.
            await db.rollback()
            existing = await db.execute(
                select(User).where(User.keycloak_sub == sub)
            )
            return existing.scalar_one()
        await db.refresh(user)
        return user

    # Email-Spiegel aktualisieren, falls in Keycloak geaendert
    if user.email != email:
        user.email = email
        await db.commit()
        await db.refresh(user)
    return user


# ----- FastAPI-Dependency -----

ADMIN_ROLE = "admin"


def _has_admin_role(payload: dict[str, Any]) -> bool:
    """Keycloak-Realm-Roles liegen unter realm_access.roles (so weisen Tests
    und E2E die Rolle zu). Zusaetzlich akzeptiert: die Client-Rolle des
    EIGENEN API-Clients (resource_access.<keycloak_audience>.roles). Rollen
    namens "admin" an beliebigen anderen Clients zaehlen NICHT — sonst
    wuerde z.B. ein fremder Client mit eigener admin-Rolle Lumen-Admin."""
    realm_roles = (payload.get("realm_access") or {}).get("roles") or []
    if ADMIN_ROLE in realm_roles:
        return True
    resource_access = payload.get("resource_access") or {}
    own_client = resource_access.get(settings.keycloak_audience) or {}
    return ADMIN_ROLE in (own_client.get("roles") or [])


async def _resolve_user(
    creds: HTTPAuthorizationCredentials | None,
    db: AsyncSession,
) -> tuple[User, dict[str, Any]]:
    """Token verifizieren, User JIT-provisionieren und sowohl User als auch
    den Token-Payload zurueckgeben (Letzteres fuer Role-Checks)."""
    if creds is None:
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail="Authentifizierung erforderlich.",
        )
    # _decode_token macht blockierendes I/O (httpx JWK-Fetch bei Cache-Miss/
    # -Expiry/Key-Rotation, bis 5 s) plus CPU-RSA-Verify. Im Single-Worker-
    # Default wuerde das den Event-Loop fuer alle parallelen Requests
    # blockieren -> in den Threadpool auslagern.
    payload = await run_in_threadpool(_decode_token, creds.credentials)

    sub = payload.get("sub")
    email = payload.get("email") or payload.get("preferred_username")
    if not sub or not email:
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail="Token ohne sub- oder email-Claim.",
        )
    user = await _get_or_create_user(
        db, sub=sub, email=email, iat=payload.get("iat")
    )
    return user, payload


async def current_user(
    creds: HTTPAuthorizationCredentials | None = Depends(bearer_scheme),
    db: AsyncSession = Depends(get_db),
) -> User:
    user, _ = await _resolve_user(creds, db)
    if user.is_disabled:
        # 403 statt 401: Token ist gueltig, der Account aber gesperrt.
        # Frontend soll einen klaren "Account deaktiviert"-Banner zeigen,
        # nicht zum Login schicken.
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail="Account deaktiviert.",
        )
    return user


async def current_user_allow_disabled(
    creds: HTTPAuthorizationCredentials | None = Depends(bearer_scheme),
    db: AsyncSession = Depends(get_db),
) -> User:
    """Wie current_user, aber OHNE is_disabled-Block. Nur fuer die DSGVO-
    Betroffenenrechte (GET /me/export, DELETE /me): ein gesperrter Account
    darf seine Daten weiterhin exportieren und loeschen (Art. 15/17/20)."""
    user, _ = await _resolve_user(creds, db)
    return user


# Re-Authentifizierung fuer DELETE /me: die letzte interaktive Anmeldung
# (OIDC-Claim auth_time) darf hoechstens so alt sein. Die SPA erzwingt sie
# per signinRedirect({prompt: "login", max_age: 0}).
REAUTH_MAX_AGE_SECONDS = 300
# Toleranz gegen Clock-Skew KC <-> API (wie leeway beim JWT-Decode).
_AUTH_TIME_SKEW_SECONDS = 30


def has_recent_authentication(
    payload: dict[str, Any],
    *,
    max_age: int = REAUTH_MAX_AGE_SECONDS,
    now: float | None = None,
) -> bool:
    """True, wenn auth_time vorhanden und nicht aelter als max_age ist.
    Fehlt der Claim (z.B. Direct-Grant-Token) oder liegt er in der Zukunft,
    gilt die Anmeldung als nicht frisch (fail closed)."""
    auth_time = payload.get("auth_time")
    if isinstance(auth_time, bool) or not isinstance(auth_time, (int, float)):
        return False
    current = time.time() if now is None else now
    if auth_time > current + _AUTH_TIME_SKEW_SECONDS:
        return False
    return current - auth_time <= max_age


async def current_user_and_claims_allow_disabled(
    creds: HTTPAuthorizationCredentials | None = Depends(bearer_scheme),
    db: AsyncSession = Depends(get_db),
) -> tuple[User, dict[str, Any]]:
    """Wie current_user_allow_disabled, liefert zusaetzlich die verifizierten
    Token-Claims (DELETE /me prueft damit auth_time)."""
    return await _resolve_user(creds, db)


async def current_admin(
    creds: HTTPAuthorizationCredentials | None = Depends(bearer_scheme),
    db: AsyncSession = Depends(get_db),
) -> User:
    """Nutzer-Resolve + Admin-Role-Check. Auch fuer Admins gilt der
    is_disabled-Block — ein gesperrter Admin soll nichts mehr aendern."""
    user, payload = await _resolve_user(creds, db)
    if user.is_disabled:
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail="Account deaktiviert.",
        )
    if not _has_admin_role(payload):
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail="Admin-Rolle erforderlich.",
        )
    return user
