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

from app.profile_groups import KNOWN_GROUP_KEYS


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
    # - Edit-State ohne Version = vor H1 bearbeitet -> 1 (siehe
    #   ImageEditState._fill_process_version).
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
    """Geometrie-Teil eines Presets (Crop/Straighten/Lens). Form identisch
    zu den Geometrie-Feldern in ImageEditState."""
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
    # AdminUserOut/FeedbackOut/MeExport.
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

PresetVisibility = Literal["private", "public"]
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


class PresetIn(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    name: str = Field(min_length=1, max_length=80)
    adjustments: Adjustments
    masks: list[MaskData] = Field(default_factory=list, max_length=MAX_TOTAL_MASKS)
    geometry: PresetGeometry | None = None
    visibility: PresetVisibility = "private"
    genre: PresetGenre | None = None
    description: str | None = Field(default=None, max_length=500)
    preview_image_id: UUID | None = None

    @model_validator(mode="after")
    def _check_mask_caps(self) -> Self:
        n_lin = sum(1 for m in self.masks if m.type == "linear")
        n_rad = sum(1 for m in self.masks if m.type == "radial")
        if n_lin > MAX_LINEAR_MASKS:
            raise ValueError(
                f"max {MAX_LINEAR_MASKS} lineare Masken pro Preset (got {n_lin})"
            )
        if n_rad > MAX_RADIAL_MASKS:
            raise ValueError(
                f"max {MAX_RADIAL_MASKS} radiale Masken pro Preset (got {n_rad})"
            )
        return self

    @model_validator(mode="after")
    def _check_public_required_fields(self) -> Self:
        if self.visibility == "public":
            missing = []
            if self.genre is None:
                missing.append("genre")
            if self.description is None or len(self.description.strip()) < 10:
                missing.append("description (>=10 Zeichen)")
            if self.preview_image_id is None:
                missing.append("previewImageId")
            if missing:
                raise ValueError(
                    "Public Preset benoetigt: " + ", ".join(missing)
                )
        return self


class PresetOut(BaseModel):
    id: UUID
    name: str
    adjustments: Adjustments
    masks: list[MaskData] = Field(default_factory=list)
    geometry: PresetGeometry | None
    visibility: PresetVisibility
    genre: PresetGenre | None
    description: str | None
    preview_image_id: UUID | None
    published_at: datetime | None
    apply_count: int
    report_count: int
    created_at: datetime
    updated_at: datetime
    model_config = CAMEL_OUT_CONFIG


# ----- Marketplace -----

class MarketplaceListItem(BaseModel):
    id: UUID
    name: str
    genre: PresetGenre | None
    description: str | None
    creator_handle: str | None
    apply_count: int
    published_at: datetime
    preview_url: str | None
    model_config = CAMEL_BASE_CONFIG


class MarketplaceListOut(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    items: list[MarketplaceListItem]
    next_cursor: str | None = None


class MarketplaceDetailOut(MarketplaceListItem):
    model_config = CAMEL_BASE_CONFIG
    creator_bio: str | None
    # Adjustments und Masken werden NICHT im Detail mitgeschickt — kommen
    # erst ueber den Apply-Endpoint, damit der Apply-Counter sauber
    # inkrementiert (kein „lese-mit-und-wende-an"-Skip).


class MarketplaceApplyOut(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    adjustments: Adjustments
    masks: list[MaskData] = Field(default_factory=list)


class PresetReportIn(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    reason: str = Field(min_length=1, max_length=500)


class BatchApplyIn(BaseModel):
    """Profil auf mehrere Bilder anwenden. `groups` = angehakte
    Schritt-Gruppen-Keys; unbekannte Keys -> 422."""
    model_config = CAMEL_BASE_CONFIG
    image_ids: list[UUID] = Field(min_length=1, max_length=200)
    # min_length=1: ein leeres groups waere ein No-op, der trotzdem Default-
    # Edit-Rows materialisieren und faelschlich Erfolg melden wuerde.
    groups: list[str] = Field(min_length=1, max_length=8)

    @model_validator(mode="after")
    def _check_groups(self) -> Self:
        unknown = [g for g in self.groups if g not in KNOWN_GROUP_KEYS]
        if unknown:
            raise ValueError(f"Unbekannte Gruppen: {unknown}")
        return self


class BatchApplyOut(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    applied: int
    total: int


class ProfileIn(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    handle: str | None = Field(default=None, min_length=3, max_length=40, pattern=r"^[a-z0-9-]+$")
    bio: str | None = Field(default=None, max_length=280)


class ProfileOut(BaseModel):
    id: UUID
    handle: str | None
    bio: str | None
    model_config = CAMEL_OUT_CONFIG


# ----- Images -----

ALLOWED_IMAGE_CONTENT_TYPES = (
    "image/jpeg",
    "image/png",
    "image/tiff",
    "image/x-canon-cr2",
    "image/x-canon-cr3",
    "image/x-nikon-nef",
    "image/x-sony-arw",
    "image/x-fuji-raf",
    "image/x-adobe-dng",
)


class ImageInitIn(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    filename: str = Field(min_length=1, max_length=255)
    content_type: str
    size_bytes: int = Field(gt=0)


class ImageInitOut(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    id: UUID
    # Pre-Signed POST: Browser schickt multipart/form-data an upload_url mit
    # allen upload_fields + zuletzt dem Feld "file".
    upload_url: str
    upload_fields: dict[str, str]
    expires_in: int


# H2b: Lighttable-Metadaten (CHECKs in Migration 014).
ColorLabel = Literal["red", "yellow", "green", "blue", "purple"]
ImageFlag = Literal["none", "pick", "reject"]
# H2d: Filterwert fuer GET /images — "none" = ohne Label (color_label IS NULL).
# Nur Filter, kein speicherbares Label (PATCH akzeptiert weiter nur ColorLabel).
ColorLabelFilter = Literal["red", "yellow", "green", "blue", "purple", "none"]
IMAGE_META_FIELDS = frozenset({"rating", "color_label", "flag"})
IMAGE_META_BATCH_MAX = 500


class ImageOut(BaseModel):
    id: UUID
    original_filename: str
    content_type: str
    size_bytes: int | None
    upload_state: Literal["pending", "ready", "failed"]
    created_at: datetime
    confirmed_at: datetime | None
    # H2a: signierte GET-URLs der Vorschaubilder (400/1600 px, gleiche TTL
    # wie /url); None, solange keine Vorschau existiert. Nie aus ORM-
    # Attributen befuellt, sondern im Router (routers.images.image_out).
    thumb_url: str | None = None
    preview_url: str | None = None
    # H2b: Lighttable-Metadaten.
    rating: int = 0
    color_label: ColorLabel | None = None
    flag: ImageFlag = "none"
    model_config = CAMEL_OUT_CONFIG


class ImageMetaPatch(BaseModel):
    """H2b: PATCH /images/{id} — Bewertung, Farblabel, Markierung.

    Mindestens ein Feld. `colorLabel: null` loescht das Label (explizit
    gesetzt != weggelassen, siehe model_fields_set); `rating`/`flag`
    duerfen nicht null sein (Spalten sind NOT NULL)."""
    model_config = CAMEL_BASE_CONFIG
    rating: int | None = Field(default=None, ge=0, le=5)
    color_label: ColorLabel | None = None
    flag: ImageFlag | None = None

    @model_validator(mode="after")
    def _check_fields(self) -> Self:
        fields = self.model_fields_set & IMAGE_META_FIELDS
        if not fields:
            raise ValueError("Mindestens eines von rating, colorLabel, flag angeben.")
        if "rating" in fields and self.rating is None:
            raise ValueError("rating darf nicht null sein.")
        if "flag" in fields and self.flag is None:
            raise ValueError("flag darf nicht null sein.")
        return self

    def changes(self) -> dict[str, object]:
        """Nur die explizit gesetzten Felder (Attributname -> Wert)."""
        return {
            name: getattr(self, name)
            for name in self.model_fields_set & IMAGE_META_FIELDS
        }


class ImageMetaBatchPatch(ImageMetaPatch):
    """H2b: PATCH /images — gleiche Felder fuer bis zu 500 eigene Bilder."""
    ids: list[UUID] = Field(min_length=1, max_length=IMAGE_META_BATCH_MAX)

    @model_validator(mode="after")
    def _check_unique(self) -> Self:
        if len(set(self.ids)) != len(self.ids):
            raise ValueError("ids muessen eindeutig sein.")
        return self


class ImageUrlOut(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    url: str
    expires_in: int


class ImageEditState(BaseModel):
    """Persistierter Editor-Bearbeitungsstand eines Bildes (C1, Multi-Device).

    `adjustments` und `masks` werden strikt validiert (inkl. Mask-Caps —
    identisch zu PresetIn). Crop/Lens-Geometrie ist getypt (CropRect/
    LensCorrectionData); der Pixel-Pfad lebt im Frontend. camelCase-Wireformat
    wie der Rest."""
    model_config = CAMEL_BASE_CONFIG
    adjustments: Adjustments
    masks: list[MaskData] = Field(default_factory=list, max_length=MAX_TOTAL_MASKS)
    crop: CropRect | None = None
    straighten_angle: float = Field(default=0, ge=-3.15, le=3.15)
    lens_correction: LensCorrectionData | None = None
    lens_profile_id: str | None = Field(default=None, max_length=80)
    manual_lens_override: bool = False

    @model_validator(mode="after")
    def _fill_process_version(self) -> Self:
        # H1: Ein Bearbeitungsstand hat immer eine konkrete Version. Fehlt
        # sie (Stand von vor H1), gilt 1 — exakt der alte Look.
        if self.adjustments.processVersion is None:
            self.adjustments.processVersion = 1
        return self

    @model_validator(mode="after")
    def _check_mask_caps(self) -> Self:
        n_lin = sum(1 for m in self.masks if m.type == "linear")
        n_rad = sum(1 for m in self.masks if m.type == "radial")
        if n_lin > MAX_LINEAR_MASKS:
            raise ValueError(
                f"max {MAX_LINEAR_MASKS} lineare Masken (got {n_lin})"
            )
        if n_rad > MAX_RADIAL_MASKS:
            raise ValueError(
                f"max {MAX_RADIAL_MASKS} radiale Masken (got {n_rad})"
            )
        return self


class ImageEditOut(ImageEditState):
    """GET /images/{id}/edit: Stand plus Revision fuer optimistisches
    Locking (Security-Audit 2026-11)."""
    revision: int


class ImageEditSavedOut(BaseModel):
    """PUT /images/{id}/edit: neue Revision nach dem Speichern."""
    model_config = CAMEL_OUT_CONFIG
    revision: int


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
    visibility: PresetVisibility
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
    image_count: int
    published_preset_count: int
    feedback_count: int
    created_at: datetime


class AdminUserPatchIn(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    is_disabled: bool


class AdminStatsOut(BaseModel):
    """Globale Counts fuer das Admin-Dashboard."""
    model_config = CAMEL_BASE_CONFIG
    user_count: int
    user_disabled_count: int
    preset_count: int
    preset_published_count: int
    image_count: int
    feedback_open_count: int
    report_open_count: int


# ----- Feedback -----

FeedbackKind = Literal["bug", "idea", "other"]
FeedbackStatus = Literal["new", "triaged", "closed"]


class FeedbackIn(BaseModel):
    """User-Submit. `website` ist Honeypot — Bots fuellen es typischerweise,
    der echte UI-Code laesst es leer. Pruefung im Router (nicht im Schema),
    weil `extra='forbid'` das Feld sonst ablehnt."""
    model_config = ConfigDict(
        alias_generator=to_camel,
        populate_by_name=True,
        serialize_by_alias=True,
        extra="allow",  # Honeypot 'website' wird im Router rausgefiltert
    )
    kind: FeedbackKind
    message: str = Field(min_length=10, max_length=2000)
    page: str | None = Field(default=None, max_length=200)


class FeedbackOut(BaseModel):
    model_config = CAMEL_OUT_CONFIG
    id: UUID
    user_id: UUID | None
    user_email: str | None  # str statt EmailStr — siehe AdminUserOut
    kind: FeedbackKind
    message: str
    page: str | None
    status: FeedbackStatus
    admin_notes: str | None
    created_at: datetime
    updated_at: datetime


class FeedbackPatchIn(BaseModel):
    """Nur Status + Admin-Notiz darf geaendert werden — Inhalt bleibt
    immutable, damit kein Admin nachtraeglich Reports umschreibt."""
    model_config = CAMEL_BASE_CONFIG
    status: FeedbackStatus | None = None
    admin_notes: str | None = Field(default=None, max_length=2000)


# ----- Fehler -----

class ErrorResponse(BaseModel):
    model_config = CAMEL_BASE_CONFIG
    detail: str
    code: str | None = None
