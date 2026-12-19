"""FastAPI-Anwendung — Einstiegspunkt."""
import logging
from contextlib import asynccontextmanager

from fastapi import FastAPI, Request
from fastapi.exception_handlers import request_validation_exception_handler
from fastapi.exceptions import RequestValidationError
from fastapi.responses import JSONResponse
from fastapi.middleware.cors import CORSMiddleware
from slowapi.errors import RateLimitExceeded
from slowapi.middleware import SlowAPIMiddleware

from app.body_limit import BodySizeLimitMiddleware
from app.config import settings
from app.database import engine
from app import wire
from app.rate_limit import limiter
from app.schemas import MetaOut
from app.routers import admin, auth, marketplace


logger = logging.getLogger("lumen.startup")


def warn_on_insecure_config() -> None:
    """Laute Warnung beim Start, wenn in Production der Keycloak-Service-
    Account fehlt: DELETE /me loescht dann zwar alle App-Daten, der
    Keycloak-Account (Email, Login) bleibt aber stehen (DSGVO Art. 17).
    Bewusst KEIN Startabbruch — bestehende Deployments ohne Service-Account
    sollen nicht beim naechsten Update ausfallen."""
    if settings.env.lower() != "production":
        return
    if not (settings.keycloak_admin_client_id and settings.keycloak_admin_client_secret):
        logger.warning(
            "!!! KEYCLOAK_ADMIN_CLIENT_ID/KEYCLOAK_ADMIN_CLIENT_SECRET nicht gesetzt: "
            "DELETE /me entfernt den Keycloak-Account NICHT (DSGVO Art. 17). "
            "Service-Account mit manage-users-Rolle konfigurieren. !!!"
        )


@asynccontextmanager
async def lifespan(app: FastAPI):
    warn_on_insecure_config()
    yield
    await engine.dispose()


_is_production = settings.env.lower() == "production"

app = FastAPI(
    title="Lumen · light API",
    version="0.1.0",
    description="Marketplace-Backend für Lumen.",
    lifespan=lifespan,
    # Production: keine Schema-Disclosure via /docs, /redoc, /openapi.json.
    docs_url=None if _is_production else "/docs",
    redoc_url=None if _is_production else "/redoc",
    openapi_url=None if _is_production else "/openapi.json",
)
app.state.limiter = limiter
RATE_LIMITED_DETAIL = {
    "code": "rate_limited",
    "message": "Zu viele Anfragen. Bitte versuche es später erneut.",
}


def _rate_limited(request: Request, exc: RateLimitExceeded) -> JSONResponse:
    """429 im Fehlerformat der App ({"detail": {"code", "message"}}, Deutsch)
    statt slowapis englischem {"error": ...}; Retry-After & Co. setzt der
    Limiter wie im Standard-Handler."""
    response = JSONResponse({"detail": RATE_LIMITED_DETAIL}, status_code=429)
    view_limit = getattr(request.state, "view_rate_limit", None)
    if view_limit is not None:
        response = request.app.state.limiter._inject_headers(response, view_limit)
    return response


app.add_exception_handler(RateLimitExceeded, _rate_limited)

PROFILE_PATH = "/api/v1/auth/me/profile"
INVALID_HANDLE_DETAIL = {
    "code": "invalid_handle",
    "message": (
        "Der Name im Marketplace braucht 3–40 Zeichen: Kleinbuchstaben a–z, "
        "Ziffern 0–9 und Bindestrich."
    ),
}
INVALID_BIO_DETAIL = {
    "code": "invalid_bio",
    "message": "Die Bio darf höchstens 280 Zeichen lang sein.",
}
INVALID_PROFILE_DETAIL = {"code": "invalid_profile", "message": "Profilangaben ungültig."}


async def _validation_error(request: Request, exc: RequestValidationError) -> JSONResponse:
    """PATCH /me/profile antwortet im Fehlerformat der App
    ({"detail": {"code", "message"}}, Deutsch), damit App und Web die Handle-
    Regel lesbar zeigen; alle anderen Routen behalten FastAPIs Liste."""
    if request.method == "PATCH" and request.url.path == PROFILE_PATH:
        felder = {str(loc) for err in exc.errors() for loc in err.get("loc", ())}
        if "handle" in felder:
            detail = INVALID_HANDLE_DETAIL
        elif "bio" in felder:
            detail = INVALID_BIO_DETAIL
        else:
            detail = INVALID_PROFILE_DETAIL
        return JSONResponse({"detail": detail}, status_code=422)
    return await request_validation_exception_handler(request, exc)


app.add_exception_handler(RequestValidationError, _validation_error)
# Body-Limit als INNERSTE Middleware (zuerst registriert = weiter innen):
# - innerhalb von CORS, damit auch die 413-Antwort CORS-Header bekommt;
# - innerhalb von SlowAPIMiddleware (BaseHTTPMiddleware), weil die einen im
#   receive() geworfenen Fehler sonst verschluckt und FastAPI daraus ein
#   generisches 400 macht (chunked-Pfad).
app.add_middleware(
    BodySizeLimitMiddleware, max_bytes=settings.max_request_body_bytes
)
# SlowAPIMiddleware aktiviert die `default_limits` aus rate_limit.py auf
# ALLEN Routen (auch GET) — ohne sie greifen nur die @limiter.limit-
# Dekoratoren. Bei LUMEN_RATELIMIT_DISABLED=1 ist der Limiter aus -> No-Op.
app.add_middleware(SlowAPIMiddleware)

app.add_middleware(
    CORSMiddleware,
    allow_origins=[settings.cors_origin],
    allow_credentials=True,
    # Eingeschraenkt statt "*" — vermeidet, dass kuenftige Methoden
    # (z.B. CONNECT) ungewollt erlaubt sind.
    allow_methods=["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"],
    allow_headers=["Authorization", "Content-Type"],
    # Pagination-Gesamtzahl der Admin-Listen.
    expose_headers=["X-Total-Count"],
)

app.include_router(auth.router, prefix="/api/v1/auth", tags=["auth"])
app.include_router(
    marketplace.router, prefix="/api/v1/marketplace", tags=["marketplace"]
)
app.include_router(admin.router, prefix="/api/v1/admin", tags=["admin"])


@app.get("/api/v1/meta", response_model=MetaOut, tags=["meta"])
async def meta() -> MetaOut:
    return MetaOut(
        api_version=wire.API_VERSION,
        preset_schema_version=wire.PRESET_SCHEMA_VERSION,
        min_client_version=wire.MIN_CLIENT_VERSION,
    )


@app.get("/api/v1/health", tags=["meta"])
async def health() -> dict[str, str]:
    return {"status": "ok"}
