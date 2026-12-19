"""Pydantic-Schemas für Request/Response-Validierung.

Wireformat (D4): JSON-Keys sind camelCase. Pydantic-Attribute bleiben
snake_case (Python-Konvention), `alias_generator=to_camel` mappt sie
beim Serialisieren. `populate_by_name=True` erlaubt sowohl
Snake- als auch CamelCase im Eingang — Backwards-Compat fuer alte
Clients und Test-Fixtures.

Aliases werden in der Response automatisch genutzt, weil
`serialize_by_alias=True` (Pydantic >= 2.11) im ConfigDict gesetzt
ist. FastAPI's `response_model`-Pipeline ruft `model_dump()` ohne
explizites `by_alias` auf — der Default ist dank des Configs jetzt
`True`. Kein zusaetzliches Per-Route-Flag noetig.
"""
from datetime import datetime
from typing import Annotated, Literal, Self
from uuid import UUID

from pydantic import BaseModel, ConfigDict, Field, model_validator
from pydantic.alias_generators import to_camel


CAMEL_BASE_CONFIG = ConfigDict(
    alias_generator=to_camel,
    populate_by_name=True,
    serialize_by_alias=True,
    extra="forbid",
)
CAMEL_OUT_CONFIG = ConfigDict(
    alias_generator=to_camel,
    populate_by_name=True,
    serialize_by_alias=True,
    from_attributes=True,
)


# ----- Adjustments -----

HslChannel = Literal[
    "red", "orange", "yellow", "green", "aqua", "blue", "violet", "magenta",
]

HSL_CHANNEL_NAMES: tuple[str, ...] = (
    "red", "orange", "yellow", "green", "aqua", "blue", "violet", "magenta",
)


class HslAxis(BaseModel):
    """Pro Achse (hue/saturation/luminance) ein Wert pro Farbtonbereich."""
    model_config = CAMEL_BASE_CONFIG
    red: float = Field(default=0, ge=-1, le=1)
    orange: float = Field(default=0, ge=-1, le=1)
    yellow: float = Field(default=0, ge=-1, le=1)
    green: float = Field(default=0, ge=-1, le=1)
    aqua: float = Field(default=0, ge=-1, le=1)
    blue: float = Field(default=0, ge=-1, le=1)
    violet: float = Field(default=0, ge=-1, le=1)
    magenta: float = Field(default=0, ge=-1, le=1)


class HslAdjustments(BaseModel):
    """8 Farbtonbereiche x 3 Achsen — Lightroom-aequivalenter HSL-Mischer."""
    model_config = CAMEL_BASE_CONFIG
    hue: HslAxis = Field(default_factory=HslAxis)
    saturation: HslAxis = Field(default_factory=HslAxis)
    luminance: HslAxis = Field(default_factory=HslAxis)


class ToneCurvePoint(BaseModel):
    """Stuetzpunkt einer Tonwertkurve."""
    model_config = CAMEL_BASE_CONFIG
    x: float = Field(ge=0, le=1)
    y: float = Field(ge=0, le=1)


class ToneCurve(BaseModel):
    """Punktbasierte Tonwertkurve, 2..8 nach x sortierte Stuetzpunkte."""
    model_config = CAMEL_BASE_CONFIG
    points: list[ToneCurvePoint] = Field(min_length=2, max_length=8)

    @model_validator(mode="after")
    def _check_sorted(self) -> Self:
        xs = [p.x for p in self.points]
        if xs != sorted(xs):
            raise ValueError("Tonkurve-Punkte muessen nach x sortiert sein")
        return self


class Adjustments(BaseModel):
    """Single Source of Truth für die Slider-Werte. Pendant zum Frontend."""

    model_config = CAMEL_BASE_CONFIG

    exposure: float = Field(default=0, ge=-5, le=5)
    contrast: float = Field(default=0, ge=-1, le=1)
    highlights: float = Field(default=0, ge=-1, le=1)
    shadows: float = Field(default=0, ge=-1, le=1)
    whites: float = Field(default=0, ge=-1, le=1)
    blacks: float = Field(default=0, ge=-1, le=1)
    temperature: float = Field(default=0, ge=-1, le=1)
    tint: float = Field(default=0, ge=-1, le=1)
    vibrance: float = Field(default=0, ge=-1, le=1)
    saturation: float = Field(default=0, ge=-1, le=1)
    # Detail-Gruppe (E3). 0..1 statt -1..+1 — kein „weicher als
    # Original" sinnvoll im Browser-Pfad; statt dessen ggf. spaeter
    # Gauss-Blur als eigene Achse.
    sharpness: float = Field(default=0, ge=0, le=1)
    noiseReduction: float = Field(default=0, ge=0, le=1)  # noqa: N815
    # Phase G1: rettet ausgebrannte Bereiche durch Pull-Down auf den
    # Mittelwert der noch nicht clipped Channels. 0 = aus, 1 = volles
    # Recovery. Inspiriert von RawTherapee's HLRecovery_blend.
    highlightRecovery: float = Field(default=0, ge=0, le=1)  # noqa: N815
    # Phase G2: Local Contrast / Clarity. Unsharp-Mask im Y-Kanal mit
    # 5x5-Gauss-Kernel. Negative Werte = Soften. Inspiriert von
    # RawTherapee's iplocalcontrast.cc.
    localContrast: float = Field(default=0, ge=-1, le=1)  # noqa: N815
    # N5 (Desktop-App): Entrauschen Farbe und Detailschutz. Das Web
    # rendert sie nicht; optional mit Default, damit alte Edit-States und
    # Presets gueltig bleiben (Schema: nicht in "required").
    noiseReductionColor: float = Field(default=0, ge=0, le=1)  # noqa: N815
    noiseReductionDetail: float = Field(default=0.5, ge=0, le=1)  # noqa: N815
    # H1: Prozessversion der Ton-Pipeline. 1 = Display-Raum (bis Phase G),
    # 2 = szenenbezogen. None = "nicht gesetzt" (Lightroom-Semantik):
    # - Preset ohne Version laesst beim Anwenden die Version des Bildes
    #   unangetastet (Default-Presets, Alt-Presets, YAML ohne Feld).
    # None wird als null serialisiert, nie durch einen Default ersetzt.
    processVersion: Literal[1, 2] | None = None  # noqa: N815
    # null = HSL inaktiv. Spart 24 Felder im JSONB fuer alte Presets.
    hsl: HslAdjustments | None = None
    # null = Tonkurve inaktiv (Identitaet). Wireformat camelCase wie
    # die Mask-Body-Felder, daher # noqa: N815.
    toneCurve: ToneCurve | None = None  # noqa: N815


# ----- Geometrie (Crop / Lens) -----

# Editor-Begradigung ist auf ~10deg begrenzt (MAX_STRAIGHTEN_RADIANS im
# Frontend-Store, 10*pi/180 = 0.17453 rad). Wir spiegeln das als Obergrenze,
# damit ein importiertes/Batch-angewendetes Profil keinen Winkel ausserhalb
# der Editor-Range einschleust. 0.18 = ~10.3deg, deckt 10deg mit Reserve.
MAX_PRESET_STRAIGHTEN = 0.18


class CropRect(BaseModel):
    """Crop-Rechteck in normalisierten Quell-UV [0,1]. Frueher ein opaker
    dict — jetzt getypt, damit weder Garbage (NaN-Render im Editor) noch
    unbounded JSON (Storage-DoS) in presets.geometry/image_edits landet."""
    model_config = CAMEL_BASE_CONFIG
    x0: float = Field(ge=0, le=1)
    y0: float = Field(ge=0, le=1)
    x1: float = Field(ge=0, le=1)
    y1: float = Field(ge=0, le=1)


class LensCorrectionData(BaseModel):
    """Objektiv-Korrektur-Parameter. Getypt (siehe CropRect-Begruendung).
    tca_r/tca_b -> Wire tcaR/tcaB via alias_generator."""
    model_config = CAMEL_BASE_CONFIG
    distortion: float = Field(ge=-1, le=1)
    vignette: float = Field(ge=-1, le=1)
    tca_r: float = Field(ge=-1, le=1)
    tca_b: float = Field(ge=-1, le=1)


class PresetGeometry(BaseModel):
    """Geometrie-Teil eines Presets (Crop/Straighten/Lens)."""
    model_config = CAMEL_BASE_CONFIG
    crop: CropRect | None = None
    straighten_angle: float = Field(
        default=0, ge=-MAX_PRESET_STRAIGHTEN, le=MAX_PRESET_STRAIGHTEN
    )
    lens_correction: LensCorrectionData | None = None
    lens_profile_id: str | None = Field(default=None, max_length=80)
    manual_lens_override: bool = False


# ----- User -----

class UserOut(BaseModel):
    id: UUID
    # str statt EmailStr: Legacy-Test-User mit Special-Use-TLD (.local/.test)
    # wuerden sonst die OUTPUT-Validation sprengen (500). Identitaet/Format
    # liegt bei Keycloak; hier ist die Email nur Display-Text. Konsistent mit
    # AdminUserOut/MeExport.
    email: str
    created_at: datetime
    model_config = CAMEL_OUT_CONFIG


# ----- Masken -----

# Limits muessen mit MAX_LINEAR_MASKS / MAX_RADIAL_MASKS in
# frontend/src/editor/mask.ts und shaders.ts uebereinstimmen.
MAX_LINEAR_MASKS = 4
MAX_RADIAL_MASKS = 4
# Harte Obergrenze fuer die Listenlaenge — greift VOR der Element-
# Validierung, damit ein Request mit 100k Masken nicht erst komplett
# geparst wird, bevor der Per-Typ-Cap (model_validator) ablehnt.
MAX_TOTAL_MASKS = MAX_LINEAR_MASKS + MAX_RADIAL_MASKS


class PointUv(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    u: float = Field(ge=0, le=1)
    v: float = Field(ge=0, le=1)


class MaskLocalAdjustments(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    exposure: float = Field(default=0, ge=-3, le=3)
    contrast: float = Field(default=0, ge=-1, le=1)
    saturation: float = Field(default=0, ge=-1, le=1)
    temperature: float = Field(default=0, ge=-1, le=1)


class LinearMaskGeometry(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    p1: PointUv
    p2: PointUv
    feather: float = Field(ge=0, le=1)


class RadialMaskGeometry(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    center: PointUv
    rx: float = Field(ge=0.02, le=1)
    ry: float = Field(ge=0.02, le=1)
    feather: float = Field(ge=0, le=1)


class LinearMaskData(BaseModel):
    # camelCase-Felder bewusst — symmetrisch zum TS-Wireformat,
    # spart die Alias-Indirektion in FastAPI-Responses.
    model_config = CAMEL_BASE_CONFIG
    type: Literal["linear"]
    mask: LinearMaskGeometry
    localAdj: MaskLocalAdjustments  # noqa: N815


class RadialMaskData(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    type: Literal["radial"]
    mask: RadialMaskGeometry
    localAdj: MaskLocalAdjustments  # noqa: N815


MaskData = Annotated[
    LinearMaskData | RadialMaskData,
    Field(discriminator="type"),
]


# ----- Preset -----

# N9 (Migration 017): public sichtbar, hidden per Auto-Hide versteckt,
# withdrawn vom Autor zurueckgezogen (endgueltig).
PresetStatus = Literal["public", "hidden", "withdrawn"]
PresetGenre = Literal[
    "portrait",
    "landscape",
    "city",
    "nature",
    "animals",
    "sports",
    "blackandwhite",
    "other",
]


# Gruppenschluessel der Edit-Gruppen (Quelle edit-groups.json, Test
# test_groups_konstante_gleich_edit_groups_json haelt den Gleichstand).
# Das Backend-Image braucht die JSON dadurch nicht.
KNOWN_GROUP_KEYS: tuple[str, ...] = (
    "tone", "color", "hsl", "curve", "detail", "masks", "crop", "lens",
)
PRESET_DESCRIPTION_MIN = 10
PRESET_DESCRIPTION_MAX = 500


class PresetBodyIn(BaseModel):
    """PresetBody der App (lumen_core::presets::PresetBody), Schema-Version 1."""
    model_config = CAMEL_BASE_CONFIG
    adjustments: Adjustments
    masks: list[MaskData] = Field(default_factory=list, max_length=MAX_TOTAL_MASKS)
    geometry: PresetGeometry | None = None

    @model_validator(mode="after")
    def _check_mask_caps(self) -> Self:
        n_lin = sum(1 for m in self.masks if m.type == "linear")
        n_rad = sum(1 for m in self.masks if m.type == "radial")
        if n_lin > MAX_LINEAR_MASKS:
            raise ValueError(f"max {MAX_LINEAR_MASKS} lineare Masken pro Preset (got {n_lin})")
        if n_rad > MAX_RADIAL_MASKS:
            raise ValueError(f"max {MAX_RADIAL_MASKS} radiale Masken pro Preset (got {n_rad})")
        return self


class PublishIn(BaseModel):
    """Multipart-Teil `preset` von POST /marketplace/presets."""
    model_config = CAMEL_BASE_CONFIG
    name: str = Field(min_length=1, max_length=80)
    genre: PresetGenre
    description: str = Field(max_length=PRESET_DESCRIPTION_MAX)
    schema_version: int = Field(ge=1, strict=True)
    groups: list[str] = Field(default_factory=list, max_length=len(KNOWN_GROUP_KEYS))
    body: PresetBodyIn

    @model_validator(mode="after")
    def _check_texts(self) -> Self:
        self.name = self.name.strip()
        if not self.name:
            raise ValueError("Name darf nicht leer sein")
        self.description = self.description.strip()
        if len(self.description) < PRESET_DESCRIPTION_MIN:
            raise ValueError(
                f"Beschreibung braucht mindestens {PRESET_DESCRIPTION_MIN} Zeichen"
            )
        return self


class PresetOut(BaseModel):
    """Eigenes Marketplace-Preset (Konto-Sicht, z. B. /me/published-presets).
    body = PresetBody der App (adjustments, masks, geometry)."""
    id: UUID
    name: str
    status: PresetStatus
    genre: PresetGenre | None
    description: str | None
    schema_version: int
    groups: list[str]
    body: dict
    download_count: int
    report_count: int
    published_at: datetime
    created_at: datetime
    updated_at: datetime
    model_config = CAMEL_OUT_CONFIG


# ----- Marketplace -----

class AuthorOut(BaseModel):
    display_name: str
    model_config = CAMEL_OUT_CONFIG


class MarketplacePresetOut(BaseModel):
    """Wire-Format eines Marketplace-Presets ohne body (Liste und Detail)."""
    id: UUID
    name: str
    genre: PresetGenre | None
    description: str | None
    author: AuthorOut
    published_at: datetime
    downloads: int
    schema_version: int
    groups: list[str]
    preview_url: str
    model_config = CAMEL_OUT_CONFIG


class MarketplaceListOut(BaseModel):
    items: list[MarketplacePresetOut]
    next_cursor: str | None = None
    model_config = CAMEL_OUT_CONFIG


class MarketplaceDownloadOut(MarketplacePresetOut):
    body: dict


class MetaOut(BaseModel):
    api_version: int
    preset_schema_version: int
    min_client_version: str
    model_config = CAMEL_OUT_CONFIG


class PresetReportIn(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    reason: str = Field(min_length=1, max_length=500)


class ProfileIn(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    handle: str | None = Field(default=None, min_length=3, max_length=40, pattern=r"^[a-z0-9-]+$")
    bio: str | None = Field(default=None, max_length=280)


class ProfileOut(BaseModel):
    id: UUID
    handle: str | None
    bio: str | None
    model_config = CAMEL_OUT_CONFIG


# ----- Admin -----


class AdminReportOut(BaseModel):
    """Einzelne Meldung ohne Reporter-Identitaet (Datenminimierung)."""
    model_config = CAMEL_OUT_CONFIG
    reason: str
    created_at: datetime


class AdminReportedPresetOut(BaseModel):
    """Moderations-Eintrag: gemeldetes Preset + Creator + Meldungsgruende."""
    model_config = CAMEL_OUT_CONFIG
    id: UUID
    name: str
    description: str | None
    genre: PresetGenre | None
    status: PresetStatus
    report_count: int
    owner_id: UUID
    owner_email: str
    owner_is_disabled: bool
    updated_at: datetime
    reports: list[AdminReportOut]


class AdminUserOut(BaseModel):
    """User-Listen-Eintrag fuer Admin. Enthaelt Aggregate (Counts), aber
    keine Inhalte — Email + Handle als Identifikatoren reichen fuer die
    UI-Liste. `email: str` (nicht EmailStr), weil Legacy-Test-User mit
    `.local`-TLDs sonst die Output-Validation sprengen — Identitaet liegt
    bei Keycloak, hier ist es nur ein Display-Text."""
    model_config = CAMEL_OUT_CONFIG
    id: UUID
    email: str
    handle: str | None
    is_disabled: bool
    preset_count: int
    published_preset_count: int
    created_at: datetime


class AdminUserPatchIn(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    is_disabled: bool


class AdminStatsOut(BaseModel):
    """Globale Counts fuer das Admin-Dashboard. preset_count ohne
    zurueckgezogene Presets (public + hidden), presets_by_status mit allen
    drei Status; Meldungen auf zurueckgezogenen Presets gelten als erledigt."""
    model_config = CAMEL_BASE_CONFIG
    user_count: int
    user_disabled_count: int
    preset_count: int
    preset_published_count: int
    presets_by_status: dict[PresetStatus, int]
    downloads_total: int
    downloads_today: int
    report_open_count: int


# ----- Fehler -----

class ErrorResponse(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    detail: str
    code: str | None = None
