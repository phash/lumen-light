"""Anwendungs-Settings, geladen aus Environment-Variablen."""
from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    # extra="ignore": alte Eintraege (z. B. GARAGE_*) in einer .env brechen
    # den Start nicht.
    model_config = SettingsConfigDict(
        env_file=".env", env_file_encoding="utf-8", extra="ignore"
    )

    database_url: str = "postgresql+asyncpg://lumen:lumen@localhost:5432/lumen"

    # Keycloak (siehe ADR-010)
    keycloak_issuer: str = "http://localhost:18080/realms/lumen"
    keycloak_audience: str = "lumen-api"
    jwk_cache_seconds: int = 600
    # Optionale interne Keycloak-Basis-URL (Server-Root inkl. relativem Pfad,
    # z.B. http://lumen-keycloak:8080/auth). Gesetzt -> JWKS-Fetch, Service-
    # Account-Token und Admin-REST laufen intern statt ueber den oeffentlichen
    # Host. Die Issuer-Pruefung bleibt gegen keycloak_issuer (oeffentlich).
    keycloak_internal_url: str = ""

    # Service-Account-Credentials fuer Admin-API-Calls (DSGVO Art. 17:
    # DELETE /me loescht den KC-User mit). Leer = nicht konfiguriert,
    # KC-Account bleibt stehen (Datenschutz-Hinweis im UI).
    keycloak_admin_client_id: str = ""
    keycloak_admin_client_secret: str = ""

    # Kontingent: hoechstens so viele Marketplace-Presets (public + hidden)
    # je Konto.
    max_user_presets: int = 500

    # Retention (Janitor): Marketplace-Meldungen (nur nicht-oeffentlicher,
    # nicht auto-versteckter Presets) werden nach dieser Frist geloescht
    # (DSGVO Speicherbegrenzung).
    report_retention_days: int = 365

    # Veroeffentlichungs-Sperre nach Auto-Hide eines eigenen Presets
    # (users.publish_blocked_until = jetzt + Frist; Admin-clear-reports hebt
    # sie vorzeitig auf).
    publish_block_days: int = 30

    # App-seitiges Body-Limit fuer alle Requests. Der groesste legitime Body
    # ist das Veroeffentlichen (Preset-JSON + Vorschau-JPEG). Caddy begrenzt
    # zusaetzlich (request_body), das hier ist die zweite Linie.
    max_request_body_bytes: int = 1024 * 1024  # 1 MB

    # Marketplace-Moderation: Mindestalter eines Accounts, bevor er Presets
    # melden darf — erschwert das Verstecken fremder Presets mit frisch
    # angelegten Wegwerf-Accounts (Auto-Hide ab 3 Meldungen).
    report_min_account_age_hours: int = 24

    cors_origin: str = "http://localhost:5173"

    # Production-Hardening: in dev-/Test-Mode bleiben /docs + /openapi.json
    # erreichbar fuer Schema-Inspektion und Test-Tools. In production wird
    # `LUMEN_ENV=production` gesetzt — dann blendet main.py die FastAPI-
    # Default-Docs aus, damit kein Schema-Disclosure passiert.
    env: str = "development"


settings = Settings()
