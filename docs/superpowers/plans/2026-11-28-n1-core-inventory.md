# N1 lumen-core: Bestandsaufnahme der TS-Module

Stand 2026-11-28. Automatisch erfasst (Workflow n1-core-map), Grundlage für `2026-11-28-n1-lumen-core.md`. Werte und Semantik sind aus dem Code gelesen; bei Widerspruch gilt der TS-Code.

## Gruppe `wire-types`

### `frontend/src/editor/adjustments.ts` (241 LOC)

**Exporte**

- type AdjustmentKey = "exposure"|"contrast"|"highlights"|"shadows"|"whites"|"blacks"|"temperature"|"tint"|"vibrance"|"saturation"|"sharpness"|"noiseReduction"|"highlightRecovery"|"localContrast" — the 14 scalar slider keys (wire names, already camelCase)
- type ScalarAdjustments = Record<AdjustmentKey, number>
- const HSL_CHANNELS = ["red","orange","yellow","green","aqua","blue","violet","magenta"] as const — order must match HSL_CENTERS in shaders.ts and app.schemas.HSL_CHANNEL_NAMES
- type HslChannel = (typeof HSL_CHANNELS)[number]; type HslAxis = "hue"|"saturation"|"luminance"
- const HSL_SIGMA = 0.05; HSL_HUE_GAIN = 0.1; HSL_LUM_GAIN = 0.3; LOCAL_CONTRAST_GAIN = 0.8 — shader constants (GLSL literal sync test)
- interface HslAdjustments { readonly hue/saturation/luminance: Record<HslChannel, number> }
- interface ToneCurvePoint { readonly x: number; readonly y: number }; interface ToneCurve { readonly points: ReadonlyArray<ToneCurvePoint> }
- const TONE_CURVE_MIN_POINTS = 2; TONE_CURVE_MAX_POINTS = 8
- type ProcessVersion = 1 | 2; const CURRENT_PROCESS_VERSION: ProcessVersion = 2; const LEGACY_PROCESS_VERSION: ProcessVersion = 1
- function normalizeProcessVersion(value: unknown): ProcessVersion — edit-state read: value === 2 ? 2 : 1
- function explicitProcessVersion(value: unknown): ProcessVersion | undefined — preset/profile read: 1|2 else undefined
- type Adjustments = ScalarAdjustments & { readonly processVersion: ProcessVersion; readonly hsl: HslAdjustments | null; readonly toneCurve: ToneCurve | null } — editor-side type (PV always concrete)
- type AdjustmentGroup = "Licht" | "Farbe" | "Detail"
- interface AdjustmentDefinition { key; label: string; group; min; max; step; default; tooltip: string }
- const ADJUSTMENTS: ReadonlyArray<AdjustmentDefinition> — 14 slider definitions (UI order)
- function getAdjustment(key: AdjustmentKey): AdjustmentDefinition — throws Error(`Unbekanntes Adjustment: ${key}`) on unknown
- function defaultAdjustments(): Adjustments — all 14 scalars = 0, processVersion 2, hsl null, toneCurve null
- function defaultToneCurve(): ToneCurve — [{x:0,y:0},{x:1,y:1}]
- function isToneCurveIdentity(curve: ToneCurve | null): boolean
- function defaultHslAdjustments(): HslAdjustments — 24 zeros
- function isHslNeutral(hsl: HslAdjustments | null): boolean
- function clampAdjustment(key: AdjustmentKey, value: number): number
- function isAtDefault(key: AdjustmentKey, value: number): boolean
- function formatAdjustmentValue(key: AdjustmentKey, value: number): string
- function adjustmentsByGroup(): ReadonlyMap<AdjustmentGroup, ReadonlyArray<AdjustmentDefinition>>

**Konstanten**

- HSL_SIGMA = 0.05
- HSL_HUE_GAIN = 0.1
- HSL_LUM_GAIN = 0.3
- LOCAL_CONTRAST_GAIN = 0.8
- TONE_CURVE_MIN_POINTS = 2
- TONE_CURVE_MAX_POINTS = 8
- CURRENT_PROCESS_VERSION = 2
- LEGACY_PROCESS_VERSION = 1
- HSL_CHANNELS = [red, orange, yellow, green, aqua, blue, violet, magenta]
- ADJUSTMENTS (UI order; all step 0.01, all default 0): exposure 'Belichtung' Licht [-5,5]; contrast 'Kontrast' Licht [-1,1]; highlights 'Lichter' Licht [-1,1]; shadows 'Tiefen' Licht [-1,1]; whites 'Weiß' Licht [-1,1]; blacks 'Schwarz' Licht [-1,1]; highlightRecovery 'Lichter retten' Licht [0,1]; temperature 'Temperatur' Farbe [-1,1]; tint 'Tönung' Farbe [-1,1]; vibrance 'Dynamik' Farbe [-1,1]; saturation 'Sättigung' Farbe [-1,1]; sharpness 'Schärfen' Detail [0,1]; noiseReduction 'Rauschen' Detail [0,1]; localContrast 'Klarheit' Detail [-1,1]
- Tooltips (copy verbatim, real umlauts): exposure 'Globale Helligkeit in Blendenstufen. +1 = doppelt so hell.'; contrast 'Spreizt Hell-Dunkel-Unterschiede um die Mitte. Negativ = flacher.'; highlights 'Korrigiert nur die hellen Bildbereiche. Negativ rettet überbelichtete Wolken/Haut.'; shadows 'Korrigiert nur die dunklen Bildbereiche. Positiv hellt Schatten auf, ohne das Bild flach zu machen.'; whites 'Setzt den hellsten Punkt. Negativ verhindert Clip in den Lichtern.'; blacks 'Setzt den dunkelsten Punkt. Negativ verstärkt tiefes Schwarz.'; highlightRecovery 'Rettet ausgebrannte Bereiche, indem geclippte Farbkanäle auf den Mittelwert der unclipped Kanäle gezogen werden. Entfernt Magenta-Cast in der Sonne. (RawTherapee-Blend-Modus inspiriert.)'; temperature 'Weißabgleich blau↔gelb. Positiv = wärmer.'; tint 'Weißabgleich grün↔magenta. Korrigiert Farbstich bei Mischlicht.'; vibrance 'Sättigung, die schon-bunte Bereiche und Hauttöne schont. Sicherer als Sättigung.'; saturation 'Globale Farbintensität. Schnell übertrieben — mit Dynamik kombinieren.'; sharpness 'Unsharp-Mask. Hebt Kanten an. Mit Bedacht — Halos bei zu viel.'; noiseReduction 'Bilateral-Filter glättet Rauschen, schont Kanten. Gut für ISO-hohe Aufnahmen.'; localContrast 'Mid-Frequenz-Kontrast. Positiv hebt Hauttextur und Wolkenstruktur, negativ glättet (Soft-Look). RawTherapee-Clarity-äquivalent.'
- Epsilon 1e-4 used by isToneCurveIdentity (strict <), isHslNeutral (strict >), isAtDefault (strict <)

**Semantik (muss erhalten bleiben)**

- ADJUSTMENTS order (UI) != wire/schema order: highlightRecovery sits 7th (after blacks, group Licht); wire/Pydantic order is exposure,contrast,highlights,shadows,whites,blacks,temperature,tint,vibrance,saturation,sharpness,noiseReduction,highlightRecovery,localContrast,processVersion,hsl,toneCurve. Keep both orders (ALL_UI vs serde field order) if byte-stable output matters; JSON comparison should be semantic.
- adjustmentsByGroup: Map insertion order = first appearance in ADJUSTMENTS -> Licht(7: exposure,contrast,highlights,shadows,whites,blacks,highlightRecovery), Farbe(4: temperature,tint,vibrance,saturation), Detail(3: sharpness,noiseReduction,localContrast).
- clampAdjustment: NaN -> def.default (0); else Math.max(min, Math.min(max, value)); +/-Infinity clamp to max/min. -0 input: Math.min(max,-0) = -0, Math.max(min,-0) = -0 for ranges containing 0 (JS keeps -0 here; only matters for formatting).
- isAtDefault: Math.abs(value - default) < 1e-4 (strict). NaN -> false.
- isToneCurveIdentity: null -> true; points.length !== 2 -> false; else |a.x|<1e-4 && |a.y|<1e-4 && |b.x-1|<1e-4 && |b.y-1|<1e-4 (strict). NaN coordinate -> false.
- isHslNeutral: null -> true; returns false as soon as Math.abs(v) > 1e-4 for any axis x channel. NaN counts as NEUTRAL (abs(NaN) > 1e-4 is false) — port must replicate (use !(v.abs() > 1e-4), not v.abs() <= 1e-4). Exactly 1e-4 is neutral.
- formatAdjustmentValue exposure: (value >= 0 ? '+' : '') + value.toFixed(2). -0 -> '+0.00' (-0 >= 0 is true and (-0).toFixed(2) is '0.00'); Rust format!("{:.2}", -0.0) gives '-0.00' -> must normalise. -0.001 -> '-0.00' (no plus, toFixed keeps sign). NaN -> 'NaN'. JS toFixed picks the larger n on exact binary ties (e.g. 0.125 -> '0.13', -0.125 -> '-0.13'); Rust {:.2} rounds exact ties half-to-even ('0.12') -> needs a custom formatter or explicit tie handling.
- formatAdjustmentValue other keys: Math.round(value * 100).toString(). Math.round = floor(x + 0.5) semantics (half toward +inf): -0.505*100 etc; Math.round(-50.5) = -50 whereas Rust f64::round gives -51. Math.round(-0.4) = -0 and (-0).toString() = '0' (never '-0'). NaN -> 'NaN'. Multiplication is plain IEEE f64 (0.29*100 = 28.999999999999996 -> '29').
- getAdjustment throws only for keys outside the union; in Rust an enum makes it total (no error path).
- defaultAdjustments: processVersion = CURRENT (2), hsl null, toneCurve null. Distinct from Pydantic Adjustments() default where processVersion = None.
- normalizeProcessVersion(value): strict === 2 -> 2, everything else (undefined, null, 1, 3, '2', true, 2.5) -> 1. In JS 2.0 === 2 (same number).
- explicitProcessVersion(value): value === 1 || value === 2 -> value; else undefined (null, undefined, 3, '1' -> undefined). Used by store.applyPreset (explicit ?? current) and profileGroups.mergeGroups (only set if defined).
- hsl null = HSL inactive; toneCurve null = identity. Both serialised as JSON null (never omitted).

**Tests**

- frontend/tests/adjustments.test.ts: 13 cases — 14 unique keys; ranges exposure -5..5, sharpness/noiseReduction/highlightRecovery 0..1, rest -1..1; all defaults 0; defaultAdjustments scalars 0 + hsl null (title says '10 Scalar-Slider', stale); HSL_CHANNELS 8 unique; defaultHsl 24 zeros; isHslNeutral null/default true, saturation.red=0.5 false; clamp exposure 99->5, -99->-5, contrast 0.4->0.4; clamp NaN->0; isAtDefault 0/0.00005 true, 0.5 false; format exposure 0->'+0.00', 1.5->'+1.50', -2.25->'-2.25'; format contrast 0->'0', 0.4->'40', vibrance -0.5->'-50'; byGroup Licht 7/Farbe 4/Detail 3
- frontend/tests/adjustments-wire-sync.test.ts: 2 cases — ADJUSTMENTS keys == schema scalar properties (schema props minus hsl/toneCurve/processVersion); client.ts wire Adjustments keys == all schema properties (17)
- frontend/tests/processVersion.test.tsx (3 pure cases relevant): defaultAdjustments PV 2 and CURRENT=2; processVersion not in ADJUSTMENTS; explicitProcessVersion(undefined/null/3)=undefined, (1)=1, (2)=2; normalizeProcessVersion(undefined/null/3/'2'/1)=1, (2)=2
- backend/tests/test_schema_sync.py: 4 cases — schema props == Pydantic fields + min/max per scalar + additionalProperties false; hsl oneOf null + axis keys == HSL_CHANNEL_NAMES + bounds; toneCurve minItems 2/maxItems 8 + point bounds; processVersion enum [1,2], default null, not required

**Rust-API (Vorschlag)**

- #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)] #[serde(rename_all = "camelCase")] pub enum AdjustmentKey { Exposure, Contrast, Highlights, Shadows, Whites, Blacks, Temperature, Tint, Vibrance, Saturation, Sharpness, NoiseReduction, HighlightRecovery, LocalContrast }
- impl AdjustmentKey { pub const ALL: [AdjustmentKey; 14] /* ADJUSTMENTS (UI) order */; pub const fn wire_name(self) -> &'static str; pub fn from_wire(s: &str) -> Option<Self>; pub fn definition(self) -> &'static AdjustmentDefinition }
- #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum AdjustmentGroup { Licht, Farbe, Detail }  impl AdjustmentGroup { pub const fn label(self) -> &'static str }
- pub struct AdjustmentDefinition { pub key: AdjustmentKey, pub label: &'static str, pub group: AdjustmentGroup, pub min: f64, pub max: f64, pub step: f64, pub default: f64, pub tooltip: &'static str }
- pub static ADJUSTMENTS: [AdjustmentDefinition; 14];  pub fn get_adjustment(key: AdjustmentKey) -> &'static AdjustmentDefinition
- pub fn adjustments_by_group() -> [(AdjustmentGroup, Vec<&'static AdjustmentDefinition>); 3]  // fixed order Licht, Farbe, Detail
- pub fn clamp_adjustment(key: AdjustmentKey, value: f64) -> f64  // NaN -> default, then js_max(min, js_min(max, v))
- pub fn is_at_default(key: AdjustmentKey, value: f64) -> bool
- pub fn format_adjustment_value(key: AdjustmentKey, value: f64) -> String  // JS toFixed(2)/Math.round semantics, -0 -> '+0.00' / '0'
- #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize_repr, Deserialize_repr)] #[repr(u8)] pub enum ProcessVersion { V1 = 1, V2 = 2 }  pub const CURRENT_PROCESS_VERSION: ProcessVersion = ProcessVersion::V2; pub const LEGACY_PROCESS_VERSION: ProcessVersion = ProcessVersion::V1;
- pub fn normalize_process_version(v: Option<ProcessVersion>) -> ProcessVersion  // None -> V1;  plus pub fn normalize_process_version_json(v: &serde_json::Value) -> ProcessVersion  // as_f64() == Some(2.0) -> V2 else V1 (lenient raw path, mirrors `unknown`)
- pub fn explicit_process_version(v: Option<ProcessVersion>) -> Option<ProcessVersion>  // identity on typed input; pub fn explicit_process_version_json(v: &serde_json::Value) -> Option<ProcessVersion>  // number 1|2 only
- #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum HslChannel { Red, Orange, Yellow, Green, Aqua, Blue, Violet, Magenta }  impl HslChannel { pub const ALL: [HslChannel; 8]; pub const fn index(self) -> usize }
- #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum HslAxisKind { Hue, Saturation, Luminance }
- #[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)] pub struct HslAxis { #[serde(default)] pub red: f64, #[serde(default)] pub orange: f64, ... #[serde(default)] pub magenta: f64 }  impl HslAxis { pub fn get(&self, c: HslChannel) -> f64; pub fn set(&mut self, c: HslChannel, v: f64); pub fn to_array(&self) -> [f64; 8] }
- #[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)] pub struct HslAdjustments { #[serde(default)] pub hue: HslAxis, #[serde(default)] pub saturation: HslAxis, #[serde(default)] pub luminance: HslAxis }  pub fn default_hsl_adjustments() -> HslAdjustments; pub fn is_hsl_neutral(hsl: Option<&HslAdjustments>) -> bool
- pub const HSL_SIGMA: f64 = 0.05; pub const HSL_HUE_GAIN: f64 = 0.1; pub const HSL_LUM_GAIN: f64 = 0.3; pub const LOCAL_CONTRAST_GAIN: f64 = 0.8;  (lumen-gpu casts to f32; add a WGSL-literal sync test since none exists today)
- #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)] pub struct ToneCurvePoint { pub x: f64, pub y: f64 }  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)] pub struct ToneCurve { pub points: Vec<ToneCurvePoint> }  pub const TONE_CURVE_MIN_POINTS: usize = 2; pub const TONE_CURVE_MAX_POINTS: usize = 8;
- impl ToneCurve { pub fn identity() -> Self /* defaultToneCurve */; pub fn validate(&self) -> Result<(), ValidationError> /* 2..=8 points, x,y in [0,1], x non-decreasing (duplicates OK, like Pydantic xs == sorted(xs)) */ }  pub fn is_tone_curve_identity(curve: Option<&ToneCurve>) -> bool
- #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] #[serde(rename_all = "camelCase", deny_unknown_fields)] pub struct Adjustments { #[serde(default)] pub exposure: f64, #[serde(default)] pub contrast: f64, #[serde(default)] pub highlights: f64, #[serde(default)] pub shadows: f64, #[serde(default)] pub whites: f64, #[serde(default)] pub blacks: f64, #[serde(default)] pub temperature: f64, #[serde(default)] pub tint: f64, #[serde(default)] pub vibrance: f64, #[serde(default)] pub saturation: f64, #[serde(default)] pub sharpness: f64, #[serde(default)] pub noise_reduction: f64, #[serde(default)] pub highlight_recovery: f64, #[serde(default)] pub local_contrast: f64, #[serde(default)] pub process_version: Option<ProcessVersion>, #[serde(default)] pub hsl: Option<HslAdjustments>, #[serde(default)] pub tone_curve: Option<ToneCurve> }  // field-level defaults ONLY (no container #[serde(default)]); no skip_serializing_if -> None serialises as null
- impl Adjustments { pub fn new_image() -> Self /* defaultAdjustments: PV Some(V2) */; pub fn get(&self, k: AdjustmentKey) -> f64; pub fn set(&mut self, k: AdjustmentKey, v: f64); pub fn process_version_or_legacy(&self) -> ProcessVersion; pub fn validate(&self) -> Result<(), ValidationError> /* Pydantic ranges, finite, hsl in [-1,1], toneCurve.validate */ }  // do NOT derive Default (ambiguous None vs V2); or impl Default = new_image() explicitly and document

**Referenzvektor-Eingaben**

- clamp_adjustment: every key x [-99, -5.0001, min, -0.5, 0, 0.4, max, 1.0001, 99, +Inf, -Inf] (NaN / -0 as hand-written Rust tests: JSON.stringify turns NaN into null and -0 into 0)
- is_at_default: [0, 0.00005, 0.0001, 0.00009999, -0.0001, 0.5] for exposure and sharpness
- format_adjustment_value: exposure [0, 1.5, -2.25, 0.125, -0.125, 0.005, 1.005, 4.999, -5, 0.004999, -0.001]; contrast/vibrance [0, 0.4, -0.5, 0.005, -0.005, 0.29, 0.555, -0.505, 0.015, 1, -1, -0.004] — exact ties and negative halves are the interesting cases
- is_hsl_neutral: null, default, one channel 0.5, one channel 0.0001 (neutral), 0.00010001 (not), -0.0002 in luminance.magenta
- is_tone_curve_identity: null, identity, identity +/-0.00009, 3-point curve on the diagonal (false), [{0,0},{1,0.9999}] (true), [{0,0},{1,0.9998}] (false)
- default_adjustments / adjustments_by_group / ADJUSTMENTS table dump (key,label,group,min,max,step,default,tooltip) as golden JSON
- normalize_process_version / explicit_process_version raw inputs: undefined, null, 1, 2, 3, '2', true, 2.0, 1.5
- serde round-trip fixtures: full Adjustments with hsl+toneCurve+PV2; minimal {} (all defaults, PV null); {processVersion:null}; partial hsl {hue:{red:0.2}}; Pydantic model_dump_json() output (floats as 0.0) must deserialize and compare equal

**Nicht nach lumen-core**

- AdjustmentDefinition.label/tooltip are UI strings — keep as &'static str data in core (no egui), rendering belongs to app/lumen
- Sync test reading backend/schemas/adjustments.schema.json via fs (becomes include_str! sync test in lumen-core/tests)

### `frontend/src/editor/mask.ts` (164 LOC)

**Exporte**

- interface PointUv { readonly u: number; readonly v: number }
- interface LinearMask { readonly type: "linear"; readonly p1: PointUv; readonly p2: PointUv; readonly feather: number }
- interface RadialMask { readonly type: "radial"; readonly center: PointUv; readonly rx: number; readonly ry: number; readonly feather: number }
- const defaultRadialMask = (): RadialMask — center {0.5,0.5}, rx 0.25, ry 0.25, feather 0
- function clampRadius(r: number): number — Math.max(0.02, Math.min(1, r))
- interface LocalAdjustments { readonly exposure; contrast; saturation; temperature: number }
- const MAX_LINEAR_MASKS = 4; const MAX_RADIAL_MASKS = 4
- interface LinearMaskInstance { readonly id: string; readonly type: "linear"; readonly mask: LinearMask; readonly localAdj: LocalAdjustments }
- interface RadialMaskInstance { readonly id: string; readonly type: "radial"; readonly mask: RadialMask; readonly localAdj: LocalAdjustments }
- type MaskInstance = LinearMaskInstance | RadialMaskInstance
- function newMaskId(): string — crypto.randomUUID() or `m-${Math.random().toString(36).slice(2, 10)}`
- const defaultLocalAdjustments = (): LocalAdjustments — all 0
- const defaultLinearMask = (): LinearMask — p1 {0.5,0}, p2 {0.5,1}, feather 0
- const LOCAL_ADJUSTMENT_LIMITS: Record<keyof LocalAdjustments, [number, number]>
- function clampLocalAdjustment(key: keyof LocalAdjustments, value: number): number
- function clampUv(uv: PointUv): PointUv
- function clampFeather(f: number): number
- function computeLinearMaskFactor(mask: LinearMask, uv: PointUv): number — 0 before p1 side, 1 after p2 side
- function computeRadialMaskFactor(mask: RadialMask, uv: PointUv): number — 1 inside ellipse, 0 outside
- (private) function smoothstep(edge0: number, edge1: number, x: number): number

**Konstanten**

- MAX_LINEAR_MASKS = 4
- MAX_RADIAL_MASKS = 4
- MAX_TOTAL_MASKS = 8 (backend schemas.py only, = MAX_LINEAR_MASKS + MAX_RADIAL_MASKS; list max_length checked before per-type caps)
- LOCAL_ADJUSTMENT_LIMITS = { exposure: [-3, 3], contrast: [-1, 1], saturation: [-1, 1], temperature: [-1, 1] }
- RADIUS_MIN = 0.02, RADIUS_MAX = 1 (clampRadius; Pydantic rx/ry ge=0.02 le=1)
- Linear degenerate threshold len2 < 1e-8
- halfFeather floor 0.001 (both mask kinds); radius floor in factor Math.max(0.001, rx|ry)
- Linear transition centred at t = 0.5; radial transition centred at dist2 = 1 (squared normalised distance, not distance)
- defaultLinearMask: p1 (0.5, 0), p2 (0.5, 1), feather 0; defaultRadialMask: center (0.5, 0.5), rx = ry = 0.25, feather 0

**Semantik (muss erhalten bleiben)**

- smoothstep(e0, e1, x): if e1 <= e0 -> (x < e0 ? 0 : 1) (deliberate, GLSL leaves it undefined); else t = clamp01((x-e0)/(e1-e0)); t*t*(3-2t). NaN edges: e1 <= e0 is false -> computes NaN.
- computeLinearMaskFactor: dx = p2.u-p1.u, dy = p2.v-p1.v, len2 = dx^2+dy^2; len2 < 1e-8 -> 0 (exact 0, not NaN); t = ((uv.u-p1.u)*dx + (uv.v-p1.v)*dy)/len2 (unclamped projection); halfFeather = Math.max(0.001, feather*0.5); return smoothstep(0.5-halfFeather, 0.5+halfFeather, t). Note the edge is at the midpoint of p1-p2, not at p1/p2. feather 0 -> halfFeather 0.001 (near-hard edge).
- computeRadialMaskFactor: dx = (uv.u-center.u)/Math.max(0.001, rx), dy = (uv.v-center.v)/Math.max(0.001, ry); dist2 = dx^2+dy^2; halfFeather = Math.max(0.001, feather*0.5); return 1 - smoothstep(1-halfFeather, 1+halfFeather, dist2). With feather > 2 the lower edge goes negative (no clamp on feather here).
- NaN propagation: JS Math.max/Math.min return NaN if any arg is NaN. Rust f64::max/min return the non-NaN operand -> Math.max(0.001, NaN*0.5) is NaN in JS but 0.001 in Rust. clampRadius(NaN), clampFeather(NaN), clampUv({u:NaN}) all return NaN in JS. Port needs js_max/js_min helpers (NaN-propagating, and Math.max(-0,+0) = +0) — f64::clamp also propagates NaN but panics if min > max; prefer explicit helpers.
- clampLocalAdjustment: NaN -> 0 (literal 0, not a per-key default); else Math.max(min, Math.min(max, v)).
- clampUv clamps u and v independently to [0,1]; clampFeather to [0,1]; clampRadius to [0.02,1] — none of them handle NaN.
- newMaskId: UUID v4 string (36 chars) normally; fallback 'm-' + 8 base36 chars (may be shorter if Math.random yields few digits). IDs are UI-only, never on the wire; uniqueness is the only contract.
- Runtime MaskInstance carries type twice (instance.type and instance.mask.type, always equal). Rust should model a single enum so the invariant is unrepresentable to break.
- Wire LocalAdjustments fields default to 0 when missing (Pydantic default=0); geometry fields (p1, p2, center, rx, ry, feather) and point u/v are REQUIRED on the wire.
- Mask caps: list length <= 8, then linear count <= 4 and radial count <= 4 (both PresetIn and ImageEditState). Error texts: 'max 4 lineare Masken pro Preset (got N)' / 'max 4 radiale Masken pro Preset (got N)'; ImageEditState variant without 'pro Preset'. Order of masks in the list is preserved and significant (shader array index).

**Tests**

- frontend/tests/mask.test.ts: 17 cases — defaultLinearMask p1 (0.5,0) p2 (0.5,1) feather 0 (title says 0.4, stale); defaultLocalAdjustments all 0; linear vertical mask p1 (0,0) p2 (0,1) feather 0.0001: at v=0 <0.1, v=1 >0.9, v=0.5 ~0.5 (1 digit); p1==p2 -> exactly 0; feather 0.95 at v=0.3 > feather 0.05; defaultRadialMask center 0.5/0.5 rx=ry=0.25 feather 0 (title stale 0.4); clampRadius -1->0.02, 0->0.02, 99->1, 0.3->0.3; circle center 0.5 r 0.2 feather 0.0001: center ~1 (3 digits), (0.95,0.95) <0.05, (0.7,0.5) ~0.5; ellipse rx 0.4 ry 0.1: (0.9,0.5) ~ (0.5,0.6) (2 digits); feather 0.95 at (0.72,0.5) > feather 0.05; clampUv {-1,2}->{0,1}; clampFeather -1->0, 2->1; clampLocalAdjustment exposure 99->3, -99->-3, contrast 99->1, -99->-1, saturation NaN->0
- frontend/tests/shader-limits-sync.test.ts (not in scope, but pins MAX_*_MASKS against GLSL literals)

**Rust-API (Vorschlag)**

- #[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)] pub struct PointUv { pub u: f64, pub v: f64 }
- #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)] pub struct LinearMask { pub p1: PointUv, pub p2: PointUv, pub feather: f64 }  impl Default for LinearMask /* defaultLinearMask */
- #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)] pub struct RadialMask { pub center: PointUv, pub rx: f64, pub ry: f64, pub feather: f64 }  impl Default for RadialMask /* defaultRadialMask */
- #[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)] pub struct LocalAdjustments { #[serde(default)] pub exposure: f64, #[serde(default)] pub contrast: f64, #[serde(default)] pub saturation: f64, #[serde(default)] pub temperature: f64 }
- #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum LocalAdjKey { Exposure, Contrast, Saturation, Temperature }  impl LocalAdjKey { pub const fn limits(self) -> (f64, f64) }  pub const LOCAL_ADJUSTMENT_LIMITS: [(LocalAdjKey, (f64, f64)); 4];
- pub const MAX_LINEAR_MASKS: usize = 4; pub const MAX_RADIAL_MASKS: usize = 4; pub const MAX_TOTAL_MASKS: usize = MAX_LINEAR_MASKS + MAX_RADIAL_MASKS;
- #[derive(Clone, Copy, Debug, PartialEq)] pub enum MaskShape { Linear(LinearMask), Radial(RadialMask) }  impl MaskShape { pub fn kind(&self) -> MaskKind; pub fn factor(&self, uv: PointUv) -> f64 }
- #[derive(Clone, Debug, PartialEq, Eq, Hash)] pub struct MaskId(pub String);  #[derive(Clone, Debug, PartialEq)] pub struct MaskInstance { pub id: MaskId, pub shape: MaskShape, pub local_adj: LocalAdjustments }
- pub trait MaskIdSource { fn next_id(&mut self) -> MaskId }  // core stays deterministic; app supplies uuid::Uuid::new_v4, tests a counter. Optional feature `uuid` provides pub fn new_mask_id() -> MaskId
- pub fn clamp_radius(r: f64) -> f64; pub fn clamp_feather(f: f64) -> f64; pub fn clamp_uv(uv: PointUv) -> PointUv; pub fn clamp_local_adjustment(key: LocalAdjKey, value: f64) -> f64
- pub fn compute_linear_mask_factor(mask: &LinearMask, uv: PointUv) -> f64; pub fn compute_radial_mask_factor(mask: &RadialMask, uv: PointUv) -> f64; pub(crate) fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64
- pub(crate) mod jsmath { pub fn max(a: f64, b: f64) -> f64; pub fn min(a: f64, b: f64) -> f64; pub fn round(x: f64) -> f64 /* floor(x+0.5) with JS edge cases */ }  // shared by all lumen-core ports
- pub fn validate_mask_counts<'a>(kinds: impl IntoIterator<Item = MaskKind>) -> Result<(), MaskLimitError>  // total <= 8, linear <= 4, radial <= 4

**Referenzvektor-Eingaben**

- compute_linear_mask_factor grid: masks {vertical p1(0,0) p2(0,1)}, {default p1(0.5,0) p2(0.5,1)}, {diagonal p1(0.2,0.1) p2(0.8,0.9)}, {degenerate p1==p2}, {near-degenerate len2 = 0.5e-8 and 2e-8} x feather [0, 0.0001, 0.05, 0.4, 0.95, 1, 2.5] x uv 11x11 grid in [-0.2,1.2]
- compute_radial_mask_factor grid: {circle c(0.5,0.5) r0.2}, {ellipse rx0.4 ry0.1}, {rx=0 (floor 0.001)}, {rx=0.02 min}, {off-centre c(0.1,0.9) rx1 ry0.3} x feather [0, 0.0001, 0.05, 0.4, 0.95, 1, 2.5] x same uv grid; include points exactly on dist2=1 and 1+/-halfFeather
- smoothstep direct: (0,1,x) for x in [-1,0,0.25,0.5,1,2]; (0.5,0.5,x) for x in [0.49,0.5,0.51]; (1,0,x) for x in [0.5,1,1.5]
- clamp_radius [-1, 0, 0.01, 0.02, 0.3, 1, 99, Inf, -Inf]; clamp_feather [-1, 0, 0.5, 1, 2]; clamp_uv {-1,2},{0.5,0.5},{1.0000001,-0.0000001}; clamp_local_adjustment per key [-99, min, 0, max, 99]; NaN cases as hand-written Rust tests (JSON has no NaN)

**Nicht nach lumen-core**

- newMaskId randomness source (crypto.randomUUID / Math.random) — inject from app or behind a `uuid` feature
- Mask overlay drag/handles (EditorOverlayCanvas, transform.ts forward/invert UV) — transform is a separate lumen-core module, overlays are UI
- GPU uniform packing of masks (webgl.ts) — lumen-gpu

### `frontend/src/editor/maskSerializer.ts` (87 LOC)

**Exporte**

- function maskInstanceToWire(m: MaskInstance): PresetMask — drop id and inner mask.type, deep-copy fields
- function wireToMaskInstance(w: PresetMask): MaskInstance — assign fresh newMaskId(), re-add inner mask.type
- function masksToWire(masks: ReadonlyArray<MaskInstance>): PresetMask[] — order-preserving map
- function wireToMasks(wire: ReadonlyArray<PresetMask>): MaskInstance[] — order-preserving map, one fresh id per element
- (client.ts wire types) PresetMaskLinear { type: "linear"; mask: { p1: {u,v}; p2: {u,v}; feather }; localAdj: { exposure; contrast; saturation; temperature } }, PresetMaskRadial { type: "radial"; mask: { center: {u,v}; rx; ry; feather }; localAdj }, PresetMask = PresetMaskLinear | PresetMaskRadial

**Semantik (muss erhalten bleiben)**

- Wire shape (JSON): {"type":"linear","mask":{"p1":{"u":..,"v":..},"p2":{..},"feather":..},"localAdj":{"exposure":..,"contrast":..,"saturation":..,"temperature":..}} and {"type":"radial","mask":{"center":{..},"rx":..,"ry":..,"feather":..},"localAdj":{..}}. Discriminator 'type' lives at the top level only; the inner 'mask' object must NOT carry 'type' — Pydantic (extra=forbid) rejects it with 422 (verified).
- Key is 'localAdj' (camelCase); Pydantic rejects 'local_adj' (field name is literally localAdj, to_camel keeps it) — verified.
- No validation or clamping in either direction: values pass through unchanged (NaN, out-of-range survive in TS). Validation is the backend's job; Rust should validate on deserialize-from-untrusted (marketplace/YAML) via an explicit validate() since serde has no range checks.
- IDs are never serialised; wireToMaskInstance generates a fresh id per call (two calls on the same wire -> different ids). Round trip preserves every field except id.
- Empty arrays map to empty arrays; ordering preserved both ways.
- localAdj copied by spread ({...m.localAdj}) — on the wire any extra keys inside localAdj would also be copied in TS; in Rust the struct makes that impossible (fine).

**Abhängigkeiten**

- frontend/src/editor/mask.ts
- frontend/src/api/client.ts (PresetMask, PresetMaskLinear, PresetMaskRadial types)

**Tests**

- frontend/tests/maskSerializer.test.ts: 6 cases — linear instance -> wire has no 'id', type linear, localAdj.exposure 1; radial instance -> wire mask.rx 0.25, center {0.5,0.5}; wireToMaskInstance gives truthy, distinct ids on repeated calls and type linear; radial wire -> instance with inner mask.type 'radial' and rx 0.3; roundtrip of [linear p1(0.2,0) p2(0.8,1) feather 0.3 localAdj(1.5,0.2,-0.1,0.05), radial c(0.5,0.5) rx0.4 ry0.2 feather0.6 localAdj(-0.5,0,0.3,0)] keeps all fields, new ids; [] <-> []

**Rust-API (Vorschlag)**

- #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] #[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)] pub enum PresetMask { Linear { mask: LinearMask, #[serde(rename = "localAdj")] local_adj: LocalAdjustments }, Radial { mask: RadialMask, #[serde(rename = "localAdj")] local_adj: LocalAdjustments } }  // (or #[serde(rename_all_fields = "camelCase")]); LinearMask/RadialMask have no type field -> inner object matches Pydantic geometry exactly
- impl PresetMask { pub fn kind(&self) -> MaskKind; pub fn validate(&self) -> Result<(), ValidationError> /* u,v,feather in [0,1]; rx,ry in [0.02,1]; localAdj exposure [-3,3], others [-1,1]; all finite */ }
- impl From<&MaskInstance> for PresetMask  // mask_instance_to_wire
- pub fn mask_instance_to_wire(m: &MaskInstance) -> PresetMask
- pub fn wire_to_mask_instance(w: &PresetMask, id: MaskId) -> MaskInstance  // caller supplies id (deterministic core)
- pub fn masks_to_wire(masks: &[MaskInstance]) -> Vec<PresetMask>
- pub fn wire_to_masks(wire: &[PresetMask], ids: &mut impl MaskIdSource) -> Vec<MaskInstance>

**Referenzvektor-Eingaben**

- Roundtrip fixture from maskSerializer.test.ts (linear + radial) as wire JSON; Rust: deserialize -> wire_to_masks -> masks_to_wire -> serialize == input (semantic JSON compare)
- Negative wire fixtures that must fail deserialize/validate: inner mask with 'type'; 'local_adj'; missing feather; unknown extra key; type 'elliptic'; rx 0.01; u 1.2; 5 linear masks; 9 masks total
- Wire with localAdj {} -> all four default 0 (Pydantic accepts)

**Nicht nach lumen-core**

- import of PresetMask types from api/client.ts (HTTP client) — Rust wire types live in lumen-core, HTTP in lumen-net

### `backend/schemas/adjustments.schema.json` (95 LOC)

**Exporte**

- JSON-Schema draft-07 'Adjustments': additionalProperties false; required = the 14 scalars (processVersion/hsl/toneCurve optional); properties exposure..localContrast with minimum/maximum/default; processVersion oneOf [null, integer enum [1,2]] default null; hsl oneOf [null, $ref HslAdjustments] default null; toneCurve oneOf [null, $ref ToneCurve] default null
- $defs: HslAxis (8 channels, number [-1,1] default 0, additionalProperties false, no required), HslAdjustments (hue/saturation/luminance -> HslAxis, additionalProperties false, no required), ToneCurvePoint (x,y required, number [0,1]), ToneCurve (points required, array minItems 2 maxItems 8)

**Konstanten**

- exposure [-5,5]; contrast/highlights/shadows/whites/blacks/temperature/tint/vibrance/saturation [-1,1]; sharpness/noiseReduction/highlightRecovery [0,1]; localContrast [-1,1]; all default 0
- HslAxis channels [-1,1] default 0
- ToneCurvePoint x,y [0,1]; ToneCurve points 2..8
- processVersion enum [1, 2], default null

**Semantik (muss erhalten bleiben)**

- Today the file is NOT read at runtime by anyone: only backend/tests/test_schema_sync.py (Path(...).parents[1]/'schemas'/'adjustments.schema.json') and frontend/tests/adjustments-wire-sync.test.ts (resolve(cwd,'../backend/schemas/adjustments.schema.json')) read it. Moving it to repo-root schemas/ requires updating both test paths; no Docker change needed for it (root .dockerignore excludes backend/schemas/* except edit-groups.json anyway).
- Schema says the 14 scalars are 'required' but Pydantic gives each default=0, so Pydantic ACCEPTS missing scalars (verified: Adjustments.model_validate({}) works). The schema is stricter than the real validator; Rust should follow Pydantic (serde(default)) for compatibility with stored data, and the sync test should only check names/bounds, like the Python test does.
- Schema does not express the 'points sorted by x' rule (Pydantic model_validator does) nor the mask schema (masks are not part of this file).
- $id https://lumen.example.com/schemas/adjustments.schema.json — placeholder, keep as is.

**Tests**

- backend/tests/test_schema_sync.py (4 cases, see adjustments.ts entry)
- frontend/tests/adjustments-wire-sync.test.ts (2 cases)

**Rust-API (Vorschlag)**

- tests/schema_sync.rs: const SCHEMA: &str = include_str!("../../../../schemas/adjustments.schema.json"); parse with serde_json::Value and assert: property set == {14 scalars} ∪ {processVersion,hsl,toneCurve} == Adjustments serde field names; per scalar minimum/maximum/default == ADJUSTMENTS table; HslAxis keys == HslChannel::ALL wire names in order-insensitive set and bounds [-1,1]; ToneCurve minItems/maxItems == TONE_CURVE_MIN/MAX_POINTS; processVersion enum == [1,2] and not required
- Optional: pub const ADJUSTMENTS_SCHEMA_JSON: &str = include_str!(...) exported from lumen-core for plugin/validation use

**Referenzvektor-Eingaben**

- The schema itself is the vector; additionally a Pydantic model_dump_json() of Adjustments() and of a fully populated Adjustments (generated once by the backend) as cross-implementation fixture

**Nicht nach lumen-core**

- Runtime JSON-Schema validation (no jsonschema crate needed; typed serde + validate() cover it)

### `backend/app/schemas.py (Adjustments + Mask parts, lines 1-139 and 190-266, ImageEditState 512-550)` (170 LOC)

**Exporte**

- CAMEL_BASE_CONFIG = ConfigDict(alias_generator=to_camel, populate_by_name=True, serialize_by_alias=True, extra='forbid'); CAMEL_OUT_CONFIG same but from_attributes=True and no extra='forbid'
- HslChannel = Literal[...8]; HSL_CHANNEL_NAMES: tuple[str, ...] = ('red','orange','yellow','green','aqua','blue','violet','magenta')
- class HslAxis(BaseModel): 8 x float = Field(default=0, ge=-1, le=1)
- class HslAdjustments(BaseModel): hue/saturation/luminance: HslAxis = Field(default_factory=HslAxis)
- class ToneCurvePoint(BaseModel): x, y: float = Field(ge=0, le=1) (required)
- class ToneCurve(BaseModel): points: list[ToneCurvePoint] = Field(min_length=2, max_length=8) + model_validator xs == sorted(xs) else ValueError('Tonkurve-Punkte muessen nach x sortiert sein')
- class Adjustments(BaseModel): 14 scalars float with defaults 0 and ranges; processVersion: Literal[1, 2] | None = None; hsl: HslAdjustments | None = None; toneCurve: ToneCurve | None = None
- MAX_LINEAR_MASKS = 4; MAX_RADIAL_MASKS = 4; MAX_TOTAL_MASKS = 8
- class PointUv: u, v float ge=0 le=1 (required)
- class MaskLocalAdjustments: exposure [-3,3], contrast/saturation/temperature [-1,1], all default 0
- class LinearMaskGeometry: p1: PointUv; p2: PointUv; feather float [0,1] (all required)
- class RadialMaskGeometry: center: PointUv; rx, ry float [0.02,1]; feather float [0,1] (all required)
- class LinearMaskData: type: Literal['linear']; mask: LinearMaskGeometry; localAdj: MaskLocalAdjustments (required)
- class RadialMaskData: type: Literal['radial']; mask: RadialMaskGeometry; localAdj: MaskLocalAdjustments (required)
- MaskData = Annotated[LinearMaskData | RadialMaskData, Field(discriminator='type')]
- PresetIn.masks / ImageEditState.masks: list[MaskData] = Field(default_factory=list, max_length=MAX_TOTAL_MASKS) + _check_mask_caps
- ImageEditState._fill_process_version: adjustments.processVersion None -> 1 (model_validator after)

**Konstanten**

- MAX_LINEAR_MASKS = 4
- MAX_RADIAL_MASKS = 4
- MAX_TOTAL_MASKS = 8
- MaskLocalAdjustments exposure ge=-3 le=3; contrast/saturation/temperature ge=-1 le=1
- RadialMaskGeometry rx/ry ge=0.02 le=1
- ToneCurve points min_length=2 max_length=8

**Semantik (muss erhalten bleiben)**

- Wire = camelCase. All Adjustments/Mask field names are ALREADY camelCase in Python (noiseReduction, highlightRecovery, localContrast, processVersion, toneCurve, localAdj with # noqa: N815), so to_camel is identity on them. Consequence (verified): snake_case input like 'noise_reduction' or 'local_adj' is REJECTED (extra='forbid'); the 'both spellings accepted' rule in CLAUDE.md only applies to genuinely snake_case attributes (e.g. ImageEditState.straighten_angle -> straightenAngle, lens_correction, lens_profile_id, manual_lens_override). Rust: rename_all='camelCase' + deny_unknown_fields; add #[serde(alias = "straighten_angle")] etc. only on the edit-state/geometry types, not on Adjustments/Mask.
- Serialisation (verified): Adjustments() dumps every field, floats as 0.0, processVersion null, hsl null, toneCurve null — nothing is omitted. Rust must not use skip_serializing_if on these Options.
- Missing fields: all 14 scalars default 0; processVersion/hsl/toneCurve default None; inside hsl each axis and each channel defaults 0 (partial hsl {hue:{red:0.2}} accepted and expanded to all 24 fields on dump — verified); MaskLocalAdjustments fields default 0 (localAdj {} accepted — verified). ToneCurvePoint x/y, PointUv u/v, all mask geometry fields are required.
- Range checks are inclusive (ge/le). NaN and +/-inf are rejected for constrained floats (verified: exposure=nan / inf -> ValidationError).
- Pydantic lax mode coercions (verified): exposure='1.5' (string) -> 1.5; exposure=True -> 1.0; processVersion=1.0 -> 1, processVersion=True -> 1; processVersion='2' -> error; 2.5 -> error. serde with serde_repr is stricter (rejects 1.0/true/'1.5'); acceptable because the backend always emits ints/floats, but YAML-imported profiles (profileYaml) go through the same Pydantic on POST /presets — desktop-local YAML import would be stricter than web. Decide and document.
- ToneCurve sort check is non-strict: duplicate x values pass (verified: points x=0.5, x=0.5 accepted). Message 'Tonkurve-Punkte muessen nach x sortiert sein'.
- processVersion semantics: Adjustments (preset/profile) keeps None as 'not set' and serialises null; ImageEditState forces None -> 1 after validation (edit state always concrete, verified dump shows processVersion 1). Editor new images = 2 (frontend defaultAdjustments).
- Mask discriminator 'type' must be exactly 'linear' or 'radial'; extra keys anywhere (including 'type' inside 'mask', or 'id') -> 422.
- Mask cap check order: list max_length 8 rejects first (before element parsing); then per-type counts > 4 rejected by model_validator.

**Abhängigkeiten**

- pydantic>=2.11 (serialize_by_alias)
- pydantic.alias_generators.to_camel

**Tests**

- backend/tests/test_schema_sync.py: 4 cases (fields/bounds vs JSON schema)
- Mask validation is covered by backend preset/edit tests (not in scope list); key behaviours probed here: inner type rejected, local_adj rejected, localAdj {} accepted

**Rust-API (Vorschlag)**

- Validation trait: pub trait Validate { fn validate(&self) -> Result<(), ValidationError>; }  implemented for Adjustments, HslAdjustments, ToneCurve, PresetMask, and Vec<PresetMask> (caps)
- #[derive(Debug, thiserror::Error)] pub enum ValidationError { OutOfRange { field: &'static str, value: f64, min: f64, max: f64 }, NotFinite { field: &'static str }, ToneCurvePointCount(usize), ToneCurveUnsorted, TooManyMasks { kind: Option<MaskKind>, got: usize, max: usize } }
- pub fn validate_masks(masks: &[PresetMask]) -> Result<(), ValidationError>  // len <= MAX_TOTAL_MASKS, then per kind <= 4
- Edit-state wrapper (later module, note only): pub struct ImageEditState { pub adjustments: Adjustments, #[serde(default)] pub masks: Vec<PresetMask>, ... }  with fn normalized(self) -> Self setting process_version.get_or_insert(V1)

**Referenzvektor-Eingaben**

- Pydantic-produced JSON dumps (generated once via backend .venv, committed as fixtures): Adjustments(), Adjustments with partial hsl, ImageEditState({adjustments:{}}), a PresetIn with 4 linear + 4 radial masks
- Acceptance matrix fixtures {input, pydantic_accepts: bool} for the lax/strict edge cases listed above, so the Rust side documents where it intentionally differs

**Nicht nach lumen-core**

- PresetIn visibility/genre/description rules, PresetOut, Marketplace, Image*, Admin, Feedback schemas (lumen-net / not core)
- from_attributes / ORM config (CAMEL_OUT_CONFIG)

**Risiken**

- JS Math.max/Math.min propagate NaN, Rust f64::max/min do not (they return the non-NaN operand). Affects computeLinear/RadialMaskFactor (Math.max(0.001, feather*0.5), Math.max(0.001, rx)), clampRadius/clampFeather/clampUv, smoothstep clamp. Introduce a shared NaN-propagating jsmath helper in lumen-core and use it everywhere.
- Reference vectors via JSON.stringify cannot carry NaN, Infinity or -0 (they become null / null / 0). Edge cases with these values must be hand-written Rust tests or encoded as strings in the exporter (e.g. {"$f64":"NaN"}).
- formatAdjustmentValue: JS toFixed rounds exact binary ties up (0.125 -> '0.13'), Rust {:.2} rounds them half-to-even; Math.round is half toward +inf (-50.5 -> -50) while f64::round is half away from zero (-51); -0 must print '+0.00' (exposure) and '0' (others). Needs a custom formatter plus tie vectors.
- serde container-level #[serde(default)] would take the struct Default (PV2 if Default = defaultAdjustments) for a missing processVersion; Pydantic and the TS semantics need None. Use field-level #[serde(default)] only, and don't add skip_serializing_if (Pydantic always emits null).
- Two process-version views exist: wire/preset Adjustments (Option, null = keep image's version) vs editor/edit-state (always concrete, missing = 1, new = 2). Using one Rust type with Option is fine but every consumer must go through normalize_process_version / explicit_process_version; a raw-JSON variant is needed to mirror `unknown` input (TS maps '2', 3, true to 1 / undefined instead of failing).
- Pydantic lax coercion (string '1.5' -> 1.5, true -> 1.0, processVersion 1.0/true -> 1) is more permissive than serde. Desktop import of web-exported YAML/JSON can fail where web succeeds if any file has such values; document the intentional strictness or add lenient deserializers.
- CLAUDE.md says input accepts snake_case too, but for Adjustments/Mask fields this is false (field names are already camelCase; 'noise_reduction' and 'local_adj' are rejected, verified). Do not add snake_case serde aliases there, or Rust becomes more permissive than the backend.
- adjustments.schema.json marks all 14 scalars 'required', but Pydantic defaults them to 0 and accepts partial objects; HslAxis/HslAdjustments have no 'required' at all. Follow Pydantic in Rust, and keep the sync test limited to names/bounds/defaults.
- Moving data files to repo-root schemas/: adjustments.schema.json is test-only (two test paths to update). edit-groups.json is read at runtime by backend/app/profile_groups.py and copied in frontend/Dockerfile + whitelisted in root .dockerignore; the spec's claim that the backend no longer needs it is not true for the current web stack — moving it breaks backend runtime and the prod Docker build unless both are adjusted (backend build context is ../backend, so repo-root schemas/ is outside it).
- include_str! with ../../../../schemas paths escapes the crate directory: fine for the workspace build and the Windows cargo-xwin build after rsync, but `cargo package` would fail; keep lumen-core publish = false.
- newMaskId uses randomness; keep lumen-core deterministic by injecting ids (MaskIdSource) — otherwise reference vectors of wireToMasks are not comparable (compare everything except id).
- Runtime TS MaskInstance stores the type twice (instance.type and mask.type); Rust enum removes that, so the exporter must strip the inner mask.type before comparing runtime fixtures.
- No WGSL<->TS constant sync test exists today (HSL_SIGMA, HSL_HUE_GAIN, HSL_LUM_GAIN, LOCAL_CONTRAST_GAIN, MAX_*_MASKS); once lumen-core owns these constants, add a test that greps lumen-gpu's WGSL for the literals.
- Stale test titles (mask.test.ts 'feather 0.4' while asserting 0; adjustments.test.ts '10 Scalar-Slider' with 14) — port the assertions, not the titles.
- f64 vs f32: TS numbers are f64; keep core math in f64 so epsilon comparisons against vectors stay tight (1e-12), and cast to f32 only in lumen-gpu. Mask factors computed in f32 on GPU will differ ~1e-7 from the CPU reference.

## Gruppe `tone`

### `frontend/src/editor/tonemap.ts` (221 LOC)

**Exporte**

- const TM_PIVOT: number = 0.18 — mid gray (linear), pivot for log exposure and contrast
- const TM_EPS: number = 0.00001 — floor of luminance before log2
- const TM_KNEE: number = 0.955 — shoulder knee; f is identity at or below it
- const TM_TAIL: number = 0.3 — shoulder tail exponent q
- const TM_PTW_EV: number = 5.0 — path-to-white desaturation runs over this many EV above norm 1.0
- const TM_SHADOWS_GAIN/LO/HI, TM_HIGHLIGHTS_GAIN/LO/HI, TM_BLACKS_GAIN/LO/HI, TM_WHITES_GAIN/LO/HI — tone-range mask ramps in log space (values under constants)
- const TONEMAP_GLSL_CONSTANTS: Readonly<Record<string, number>> — all 17 constants above, in declaration order, for the GLSL sync test
- type Rgb = readonly [number, number, number]
- interface ToneParams { readonly exposure; contrast; highlights; shadows; whites; blacks; temperature; tint: number } — tone sliders, global plus mask share already summed (effExposure/effContrast/effTemperature in the shader)
- const NEUTRAL_TONE_PARAMS: ToneParams — all eight fields 0
- function srgbToLinear(c: number): number — sRGB EOTF
- function linearToSrgb(c: number): number — sRGB OETF with input max(c,0)
- function smoothstep(edge0: number, edge1: number, x: number): number — GLSL smoothstep, also used with edge0 > edge1 (PV1) via the 1-smoothstep form
- function luminance(c: Rgb): number — Rec.709 weights
- function shoulder(x: number): number — C1 power shoulder, linear to [0,1)
- function toneRangeEv(ev: number, p: ToneParams): number — summed tone-range gains in EV
- function displayTransform(lin: Rgb): Rgb — shoulder on max(r,g,b), ratio scaling, path to white, sRGB output clamped to [0,1]
- function toneStage(srgb: Rgb, p: ToneParams, pv: ProcessVersion): Rgb — full CPU reference of the shader tone stage (sRGB in [0,1] to sRGB [0,1], before saturation/HSL/curve)
- (private) clamp01, whiteBalanceAndExposure, toneV1, evOf, toneV2

**Konstanten**

- TM_PIVOT = 0.18
- TM_EPS = 0.00001
- TM_KNEE = 0.955
- TM_TAIL = 0.3
- TM_PTW_EV = 5.0
- TM_SHADOWS_GAIN = 2.5
- TM_SHADOWS_LO = -3.0
- TM_SHADOWS_HI = 0.5
- TM_HIGHLIGHTS_GAIN = 1.5
- TM_HIGHLIGHTS_LO = -0.5
- TM_HIGHLIGHTS_HI = 2.5
- TM_BLACKS_GAIN = 2.0
- TM_BLACKS_LO = -4.5
- TM_BLACKS_HI = -1.5
- TM_WHITES_GAIN = 1.0
- TM_WHITES_LO = 1.0
- TM_WHITES_HI = 3.0
- sRGB thresholds: srgbToLinear uses c < 0.04045 ? c/12.92 : ((c+0.055)/1.055)^2.4; linearToSrgb uses v=max(c,0), v < 0.0031308 ? v*12.92 : 1.055*v^(1/2.4) - 0.055
- Luminance weights 0.2126, 0.7152, 0.0722
- White balance: tempK = temperature*0.4, tintK = tint*0.3
- PV1 mask edges: shadow 1-ss(0,0.55,L), highlight ss(0.45,1,L), black 1-ss(0,0.25,L), white ss(0.75,1,L); PV1 gains shadows 0.3, highlights 0.3, blacks 0.25, whites 0.25; PV1 pre-clamp [0,2]
- displayTransform black cutoff n <= 1e-6 returns [0,0,0]

**Semantik (muss erhalten bleiben)**

- All math is f64 (JS number). The port must be f64; the GPU runs f32, so lumen-core is the oracle, not a bit-exact copy of the GPU.
- whiteBalanceAndExposure (same for PV1 and PV2), in this order: r,g,b = srgbToLinear(each); r *= 1+tempK; b *= 1-tempK; g *= 1+tintK; r *= 1-tintK*0.5; b *= 1-tintK*0.5; e = 2^exposure; each channel = max(ch*e, 0). The clamp comes after the exposure multiply. Inputs are not clamped, so sRGB > 1 or < 0 passes through (srgbToLinear of a negative value is c/12.92, which stays negative and is then clamped to 0 by max).
- toneStage: pv === 2 runs toneV2, anything else runs toneV1 (WGSL uses process_version >= 2u). Rust enum ProcessVersion { V1, V2 } makes this exhaustive.
- toneV1: c_i = min(2, max(0, linearToSrgb(lin_i))); L = luminance(c) of the CLAMPED display values; add = shadows*0.3*(1-ss(0,0.55,L)) + highlights*0.3*ss(0.45,1,L) + blacks*0.25*(1-ss(0,0.25,L)) + whites*0.25*ss(0.75,1,L); out_i = clamp01((c_i + add - 0.5)*(1+contrast) + 0.5). One scalar add goes on all channels. In this path exposure +3 really does shift hue (the test relies on it).
- PV1 note: WGSL calls ss(0.55,0.0,l) (edge0 > edge1, GLSL formula clamp((x-e0)/(e1-e0))); TS writes 1 - smoothstep(0,0.55,L). These are mathematically identical (smoothstep symmetry); f64 rounding can differ by ulps. Port the TS form.
- evOf(lin) = log2(max(luminance(lin), TM_EPS) / TM_PIVOT). Luminance is taken on LINEAR values in PV2.
- toneRangeEv(ev,p) = shadows*2.5*(1-ss(-3,0.5,ev)) + highlights*1.5*ss(-0.5,2.5,ev) + blacks*2.0*(1-ss(-4.5,-1.5,ev)) + whites*1.0*ss(1,3,ev). Keep this summation order for f64 reproducibility.
- toneV2: g = 2^toneRangeEv(evOf(lin),p); ranged = lin*g (one factor for all channels, so hue is kept); k = 2^(evOf(ranged)*contrast), where ev is recomputed AFTER the range gain; then displayTransform(ranged*k). Contrast pivots at 0.18 linear: mid gray maps to itself. There is no hard clip before displayTransform.
- shoulder(x): if x <= TM_KNEE return max(x, 0) (the TS version clamps negatives to 0, the WGSL tm_shoulder returns x unclamped); else w = 1-TM_KNEE = 0.045 (computed as 1 - 0.955 in f64, not the literal 0.045); return 1 - w*(1 + (x-TM_KNEE)/(TM_TAIL*w))^(-TM_TAIL). f(0)=0, f(1) >= 0.97, f(8) < 1, f(8)-f(4) > 1e-3, monotone, slope 1 at the knee.
- displayTransform: n = max(r,g,b); n <= 1e-6 returns [0,0,0] (exactly 0, not tiny values); fn = shoulder(n); k = fn/n; d = smoothstep(0, TM_PTW_EV, log2(n)) (0 for n <= 1, 1 for n >= 32); white = linearToSrgb(fn); out_i = clamp01(s_i + (white - s_i)*d) with s_i = linearToSrgb(lin_i*k). The lerp is written s + (white-s)*d; keep that form, not s*(1-d)+white*d, for ulp stability. WGSL uses mix() then clamps.
- smoothstep: t = min(1, max(0, (x-e0)/(e1-e0))); t*t*(3-2*t). With e0 == e1: x == e0 gives 0/0 = NaN, so NaN; otherwise +/-Inf is clamped to 1 or 0. No production call uses equal edges.
- NaN semantics: JS Math.max/Math.min PROPAGATE NaN (Math.max(NaN,0) = NaN). Rust f64::max/min IGNORE NaN (NaN.max(0.0) = 0.0). f64::clamp propagates NaN. For a faithful port, add private helpers js_max(a,b) / js_min(a,b) that return NaN when either operand is NaN, or document NaN as out of contract (the wire validator rejects non-finite values; JSON has no NaN). Recommendation: document it as out of contract, with one debug_assert!(x.is_finite()) per public entry. Do not export NaN vectors (JSON cannot carry them anyway).
- Math.pow(2, x) maps to f64::exp2(x) or 2f64.powf(x). Both are correctly rounded for integer x, but can differ from V8 by 1 ulp for fractional x. Use powf(2.0, x) to mirror the TS literally; the epsilon absorbs the rest.
- Math.log2 maps to f64::log2. Math.pow(c, 1/2.4): the exponent 1/2.4 is computed in f64 (0.41666666666666669); use the same expression 1.0/2.4.
- Rgb output of toneV1/displayTransform is a fresh array; no in-place mutation is observable.

**Abhängigkeiten**

- frontend/src/editor/adjustments.ts (type ProcessVersion = 1 | 2 only)

**Tests**

- tonemap.test.ts: 26 cases (5 + 3 + 5 + 5 + 8)
- Schulter f (5): f(0)=0 and monotone over 0..64 step 0.01; f(x) <= 1 for x in {1,2,8,64,1e3,1e6}; identity below the knee for {0.01,0.18,0.5,TM_KNEE} (12 digits), numeric slope at the knee is 1 (3 digits, h=1e-6); f(1) >= 0.97; f(8) < 1 and f(8)-f(4) > 1e-3
- Default PV2 vs PV1 (3): gray ramp of 256 values, mean |PV1-PV2| < 0.02 and max < 0.06; gradient.png (200x100, tests-fixtures/test-samples/gradient.png) same bounds; primaries [1,0,0],[0,1,0],[0,0,1],[0.9,0.1,0.6] differ by < 0.06
- Lichter/Farbton (5): RED [0.85,0.2,0.1] at exposure 3 under PV2 keeps hue within 3 degrees; PV2 saturation < 0.75*input, V > 0.97, S > 0; PV1 hue shift > 10 degrees; exposure 2 with highlights -1 on grays 0.6..1.0: PV2 strictly monotone (>1e-4), 0.7 to 0.8 step > 1/255, PV1 equals exactly 1 at 0.8 and 1.0; px [0.7,0.4,0.2] keeps hue within 1 degree for highlights -1, shadows 1, whites 1, blacks -1, contrast 0.6
- Regler-Richtung PV2 (5), ramp [0.02,0.05,0.1,0.2,0.3,0.5,0.7,0.85,1.0]: shadows +1 lifts idx2 by >0.05 and moves idx8 by <0.01; highlights -1 lowers idx7 by >0.05 and moves idx1 by <0.01; blacks -1 lowers idx1 by >0.01 and moves idx6 by <0.01; whites +1 raises idx7 by >0.03 and moves idx3 by <0.01; contrast 0.5 keeps mid = linearToSrgb(0.18) fixed (5 digits), maps 0.15 into (0, 0.15) under PV2 and to exactly 0 under PV1
- Auto-Ton PV2 (8 = 4 variants x {1,2} clicks): variants original/dunkel (lin*0.25)/hell (min(1, lin*1.8))/flau (0.3+v*0.4); render then analyzePixels then computeAutoTone; |median PV2 - median PV1| <= 0.05 and PV2 clip <= PV1 clip + 0.005. This depends on the autoAdjust port (analyzePixels, computeAutoTone), so port it after or together with auto_adjust.
- Port the helpers hsv() and hueDelta() as test utilities in lumen-core/tests (not public API).

**Rust-API (Vorschlag)**

- pub mod tonemap; // desktop/crates/lumen-core/src/tonemap.rs
- pub type Rgb = [f64; 3];
- pub const TM_PIVOT: f64 = 0.18; /* ... all 17 as pub const f64 with the exact literals */
- pub const TONEMAP_SHADER_CONSTANTS: [(&str, f64); 17] = [("TM_PIVOT", TM_PIVOT), ...]; // same order as TONEMAP_GLSL_CONSTANTS, used by the WGSL sync test in lumen-gpu
- #[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)] #[serde(rename_all = "camelCase")] pub struct ToneParams { pub exposure: f64, pub contrast: f64, pub highlights: f64, pub shadows: f64, pub whites: f64, pub blacks: f64, pub temperature: f64, pub tint: f64 }
- impl ToneParams { pub const NEUTRAL: Self = Self { exposure: 0.0, /* ... */ tint: 0.0 }; pub fn from_adjustments(a: &crate::adjustments::Adjustments) -> Self }
- // ProcessVersion lives in crate::adjustments (shared with normalize/explicit semantics): #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub enum ProcessVersion { V1 = 1, #[default] V2 = 2 } with serde as number 1|2 via #[serde(try_from = "u8", into = "u8")]; pub fn normalize_process_version(v: Option<&serde_json::Value>) -> ProcessVersion; pub fn explicit_process_version(v: Option<&serde_json::Value>) -> Option<ProcessVersion>
- pub fn srgb_to_linear(c: f64) -> f64;
- pub fn linear_to_srgb(c: f64) -> f64;
- pub fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64;
- pub fn luminance(c: Rgb) -> f64;
- pub fn shoulder(x: f64) -> f64;
- pub fn tone_range_ev(ev: f64, p: &ToneParams) -> f64;
- pub fn display_transform(lin: Rgb) -> Rgb;
- pub fn tone_stage(srgb: Rgb, p: &ToneParams, pv: ProcessVersion) -> Rgb;
- fn white_balance_and_exposure(srgb: Rgb, p: &ToneParams) -> Rgb; fn tone_v1(lin: Rgb, p: &ToneParams) -> Rgb; fn ev_of(lin: Rgb) -> f64; fn tone_v2(lin: Rgb, p: &ToneParams) -> Rgb; fn clamp01(x: f64) -> f64 // private, same as TS

**Referenzvektor-Eingaben**

- shoulder: x in {-0.5, 0, 1e-6, 0.01, 0.18, 0.5, 0.9549999, TM_KNEE, TM_KNEE+1e-6, 0.96, 1, 1.5, 2, 4, 8, 16, 32, 64, 1e3, 1e6} plus 0..64 step 0.25
- srgb_to_linear / linear_to_srgb: {-0.1, 0, 0.0031308 (and +/-1e-9 around it), 0.04045 (and +/-1e-9), 0.1, 0.5, 0.18, 1, 1.5, 2} plus 0..1 step 1/255
- smoothstep: (0,0.55,x), (0.55,0,x) (inverted, GLSL form, to document equivalence), (-3,0.5,x), (0,5,x) for x on a grid -6..6 step 0.25
- tone_range_ev: ev on -12..6 step 0.25, crossed with param sets {each of shadows/highlights/blacks/whites = +1 and -1, all four = 0.5}
- display_transform: [0,0,0], [1e-7,1e-7,1e-7], [1e-6,0,0], [0.5,0.5,0.5], [1,1,1], [2,1,0.5], [8,2,1], [31.9,1,1], [32,4,1], [64,64,64], [6.8,0.32,0.08] (RED*8 in linear)
- tone_stage, per PV in {1,2}: inputs = gray ramp i/255 (256) + primaries [1,0,0],[0,1,0],[0,0,1],[0.9,0.1,0.6] + RED [0.85,0.2,0.1] + [0.7,0.4,0.2] + out-of-gamut [-0.05,0.5,1.2] + a ~1000-pixel stride sample of gradient.png; param sets = NEUTRAL, exposure {-3,-1,1,2,3}, contrast {-0.5,0.5,0.6,1,-1}, each of highlights/shadows/whites/blacks {-1,1}, temperature {-1,1}, tint {-1,1}, combos {exposure 2, highlights -1}, {exposure 0.7, contrast 0.3, highlights -0.6, shadows 0.4, temperature 0.2, tint -0.1} (= lumen-gpu params test), extreme {exposure 5, contrast 1, whites 1}
- constants: dump TONEMAP_GLSL_CONSTANTS as JSON so the Rust test compares names and values exactly (==, not epsilon)

**Nicht nach lumen-core**

- TONEMAP_GLSL_CONSTANTS as a GLSL sync source (frontend shader-limits-sync.test.ts stays frontend-only); on the Rust side it becomes a WGSL sync test inside lumen-gpu
- Auto-Ton acceptance tests need autoAdjust (analyzePixels, computeAutoTone) and PNG decoding of gradient.png; PNG I/O stays in the test harness / exporter, not in lumen-core

### `frontend/src/editor/toneCurve.ts` (148 LOC)

**Exporte**

- const TONE_CURVE_LUT_SIZE: number = 256
- function evaluateToneCurve(curve: ToneCurve, x: number): number — monotone cubic Hermite (Fritsch-Carlson) at x, clamped to the endpoints and to [0,1]
- function computeToneCurveLut(curve: ToneCurve): Uint8Array — 256-entry LUT, lut[i] = round(clamp01(y(i/255))*255)
- (private) clamp01(v) = max(0, min(1, v)); tangents(points): Float64Array; tangentCache: WeakMap<ToneCurve, Float64Array>; tangentsCached(curve)

**Konstanten**

- TONE_CURVE_LUT_SIZE = 256
- Degenerate dx/secant threshold 1e-9 (three places: secant dx > 1e-9, |d_k| < 1e-9, segment h < 1e-9 / h > 1e-9)
- Fritsch-Carlson circle radius: s = a^2 + b^2 > 9, then t = 3/sqrt(s)
- (adjustments.ts) TONE_CURVE_MIN_POINTS = 2, TONE_CURVE_MAX_POINTS = 8; isToneCurveIdentity tolerance 1e-4
- Backend schema: x,y in [0,1] (ge/le), 2..8 points, xs sorted NON-strictly (duplicate x is legal on the wire), extra=forbid

**Semantik (muss erhalten bleiben)**

- tangents(points), n = len: n < 2 gives all-zero m (length n). Secants d[i] = dx > 1e-9 ? (y[i+1]-y[i])/dx : 0 (duplicate or descending x gives 0). Endpoints are one-sided: m[0] = d[0], m[n-1] = d[n-2]. Interior: m[i] = d[i-1]*d[i] <= 0 ? 0 : (d[i-1]+d[i])/2 (sign change or a zero secant gives a flat tangent, so the curve does not overshoot a peak or valley).
- Fritsch-Carlson pass runs SEQUENTIALLY for i in 0..n-1 and mutates m[i+1], which feeds the next iteration's a = m[i]/dk. Keep this order; do not parallelise or compute from a copy. If |dk| < 1e-9: m[i] = 0, m[i+1] = 0, continue (this overwrites a value written by the previous iteration). Else a = m[i]/dk, b = m[i+1]/dk, s = a*a+b*b; if s > 9: t = 3/sqrt(s), m[i] = t*a*dk, m[i+1] = t*b*dk.
- evaluateToneCurve: empty points returns clamp01(x). x <= first.x returns clamp01(first.y); x >= last.x returns clamp01(last.y) (so a 1-point curve returns clamp01(y) everywhere; first-check order matters when first.x == last.x). Segment search: i = 0; while i < len-1 && pts[i+1].x < x: i++ (strict <, so x equal to an interior knot x_{i+1} stays in segment i with t = 1 and returns exactly p1.y up to Hermite rounding). h = p1.x - p0.x; h < 1e-9 returns clamp01(p0.y). t = (x-p0.x)/h; h00 = 2t^3-3t^2+1, h10 = t^3-2t^2+t, h01 = -2t^3+3t^2, h11 = t^3-t^2 (t2 = t*t, t3 = t2*t); y = h00*p0.y + h10*h*m[i] + h01*p1.y + h11*h*m[i+1] (keep this summation order); return clamp01(y).
- NaN x: all comparisons are false, so i = 0, t = NaN, and the result is NaN (TS clamp01 = Math.max(0, Math.min(1, NaN)) = NaN). Rust f64::clamp also returns NaN, but if clamp01 is written with .max/.min it returns 0. Write clamp01 as v.clamp(0.0, 1.0) to keep NaN propagation, or document NaN as out of contract.
- computeToneCurveLut: tangents come from the same cache. For i in 0..256: x = i/255 (f64 division, so i=255 gives exactly 1.0). The segment pointer is monotone: while seg < len-2 && pts[seg+1].x < x: seg++. Then: x <= first.x gives y = first.y; else x >= last.x gives y = last.y; else Hermite on seg with t = h > 1e-9 ? (x-p0.x)/h : 0 (a degenerate segment gives t = 0, so y = p0.y, the same as evaluate). lut[i] = max(0, min(255, Math.round(clamp01(y)*255))).
- LUT rounding: Math.round is round-half-toward-+infinity; Rust f64::round is half-away-from-zero. They agree for the non-negative values here (clamp01(y)*255 is in [0,255]). Use (v * 255.0).round() as u8. Uint8Array conversion of NaN gives 0; Rust `NaN as u8` is also 0.
- Endpoint branches in the LUT are NOT clamped before the final clamp01, which is harmless because the final clamp01 covers them. evaluate clamps the endpoint y too; with wire-valid y in [0,1] both are identical.
- Empty curve: computeToneCurveLut THROWS (TypeError on curve.points[0]!.x) while evaluate returns clamp01(x). Unreachable over the wire (min 2 points). Rust proposal: return the identity ramp lut[i] = i (matches the WebGL init texture) with a debug_assert!, and document the deviation. A 1-point curve works in both: constant LUT.
- evaluate and LUT must agree: for every i, lut[i] == round(evaluateToneCurve(curve, i/255)*255). Add this as a Rust property test.
- The WeakMap tangent cache is a JS performance detail. In Rust, precompute tangents once in a prepared spline struct (evaluate, then LUT from the same struct); there are no identity-cache semantics to keep. Results must be identical with or without the cache.
- Duplicate x (legal: the backend only checks sorted, non-strict): e.g. [(0,0),(0.5,0.2),(0.5,0.8),(1,1)]: d[1] = 0, so FC sets m[1] = m[2] = 0; evaluate(0.5) stays in segment 0 (pts[1].x < 0.5 is false), t = 1, returns 0.2; x slightly > 0.5 lands in segment 2 starting at y = 0.8 (a jump). Export this as a vector.
- Frontend consumer semantics (webgl.ts, for lumen-gpu): toneCurve null means the curve is inactive (u_toneCurveActive = 0), the LUT is not recomputed, and the old texture stays (sampling skipped). Upload is an R8 256x1 texture with LINEAR filtering and CLAMP_TO_EDGE; the shader samples texture(lut, vec2(L, 0.5)).r with L = luminance(c) of display-space c (after HSL), and if L > 1e-4: c *= newL/L, then clamps to [0,1]. Linear filtering between texel centres means the GPU result is NOT exactly lut[round(L*255)]; texel i sits at u = (i+0.5)/256.

**Abhängigkeiten**

- frontend/src/editor/adjustments.ts (types ToneCurve { points: ReadonlyArray<ToneCurvePoint> }, ToneCurvePoint { x, y }; related: TONE_CURVE_MIN_POINTS = 2, TONE_CURVE_MAX_POINTS = 8, defaultToneCurve(), isToneCurveIdentity())

**Tests**

- toneCurve.test.ts: 7 cases
- evaluateToneCurve (3): identity gives exactly 0 at x=0 and 1 at x=1, and 0.5 (4 digits) at 0.5; S-curve [(0,0),(0.25,0.15),(0.75,0.85),(1,1)] gives 0.15/0.85 at the knots (2 digits), f(0.125) < 0.125, f(0.875) > 0.875; clamp curve [(0.2,0.3),(0.8,0.7)] gives exactly 0.3 at x=0 and exactly 0.7 at x=1
- computeToneCurveLut (4): length 256 with all values in [0,255]; identity LUT within +/-1 of i; S-curve lut[0]=0, lut[255]=255, lut[64] < 64, lut[192] > 192; S-curve LUT is non-decreasing
- core-toneCurve-signchange.test.ts: 2 cases
- peak [(0,0),(0.5,0.8),(1,0.2)]: evaluate on 0.4..0.6 step 0.01 stays <= 0.8+1e-9; max(LUT) <= round(0.8*255) = 204
- valley [(0,1),(0.5,0.3),(1,0.6)]: evaluate on 0.4..0.6 stays >= 0.3-1e-9
- Add in Rust: evaluate vs LUT agreement (property test); a 1-point curve; empty curve (identity fallback); duplicate-x jump; serde round-trip of {"points":[{"x":0,"y":0},...]} with deny_unknown_fields

**Rust-API (Vorschlag)**

- pub mod tone_curve; // desktop/crates/lumen-core/src/tone_curve.rs
- pub const TONE_CURVE_LUT_SIZE: usize = 256;
- // in crate::adjustments: #[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)] #[serde(deny_unknown_fields)] pub struct ToneCurvePoint { pub x: f64, pub y: f64 }
- #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)] #[serde(rename_all = "camelCase", deny_unknown_fields)] pub struct ToneCurve { pub points: Vec<ToneCurvePoint> }  // validate(): 2..=8 points, x,y in [0,1], sorted non-strict, like schemas.py
- pub const TONE_CURVE_MIN_POINTS: usize = 2; pub const TONE_CURVE_MAX_POINTS: usize = 8; pub fn default_tone_curve() -> ToneCurve; pub fn is_tone_curve_identity(c: Option<&ToneCurve>) -> bool  // from adjustments.ts
- pub struct PreparedToneCurve<'a> { points: &'a [ToneCurvePoint], tangents: Vec<f64> }  // replaces the WeakMap cache
- impl<'a> PreparedToneCurve<'a> { pub fn new(curve: &'a ToneCurve) -> Self; pub fn evaluate(&self, x: f64) -> f64; pub fn lut(&self) -> [u8; TONE_CURVE_LUT_SIZE] }
- pub fn evaluate_tone_curve(curve: &ToneCurve, x: f64) -> f64;  // convenience wrapper, builds the tangents each call
- pub fn compute_tone_curve_lut(curve: &ToneCurve) -> [u8; TONE_CURVE_LUT_SIZE];  // empty points give the identity ramp (documented deviation, TS throws)
- fn tangents(points: &[ToneCurvePoint]) -> Vec<f64>;  // pub(crate), exported in vectors for a direct check
- fn hermite(p0: ToneCurvePoint, p1: ToneCurvePoint, m0: f64, m1: f64, t: f64) -> f64;  // shared by evaluate and lut, same term order

**Referenzvektor-Eingaben**

- curves: identity [(0,0),(1,1)]; sCurve [(0,0),(0.25,0.15),(0.75,0.85),(1,1)]; clamp [(0.2,0.3),(0.8,0.7)]; peak [(0,0),(0.5,0.8),(1,0.2)]; valley [(0,1),(0.5,0.3),(1,0.6)]; FC-limited steep [(0,0),(0.1,0),(0.15,0.9),(1,1)] (forces s > 9 and the flat-secant branch); flat plateau [(0,0),(0.3,0.5),(0.7,0.5),(1,1)]; duplicate x [(0,0),(0.5,0.2),(0.5,0.8),(1,1)]; near-duplicate x [(0,0),(0.5,0.2),(0.5+5e-10,0.8),(1,1)] (below the 1e-9 threshold); 8-point zigzag [(0,0.1),(0.14,0.9),(0.28,0.2),(0.42,0.7),(0.57,0.3),(0.71,0.95),(0.85,0.05),(1,1)]; 1-point [(0.4,0.6)]; inverted [(0,1),(1,0)]
- per curve: tangents() array (export via a test-only hook or recompute in the exporter from the same formula), evaluate at x = -0.1, 1.1 and 0..1 step 0.001 plus every knot x exactly, and the full 256-byte LUT (compare bytes exactly, ==)
- identity check inputs for is_tone_curve_identity: null, identity, [(0.00005,0),(1,0.99995)] (true within 1e-4), 3-point identity (false)

**Nicht nach lumen-core**

- WeakMap tangentCache (JS GC detail), replaced by PreparedToneCurve
- Uint8Array return type (becomes [u8; 256])
- webgl.ts LUT upload, skip-if-unchanged cache, R8 texture (goes to lumen-gpu in N2)
- ui-ToneCurvePanel.test.tsx / ToneCurvePanel.tsx (SVG editor UI)

### `desktop/crates/lumen-gpu/src/params.rs + src/shaders/develop.wgsl (overlap analysis, not ported)` (378 LOC)

**Exporte**

- pub struct ToneParams { process_version: u32, exposure, contrast, highlights, shadows, whites, blacks, temperature, tint: f32 } — duplicate of the TS ToneParams plus the PV field, in f32
- impl Default for ToneParams — neutral values, process_version 2
- ToneParams::from_adjustments_json(v: &serde_json::Value) -> Self — a missing scalar is 0; processVersion only for exactly 2.0, else 1 (= normalizeProcessVersion)
- pub(crate) struct Uniforms (repr(C), Pod; 48 bytes; offsets 0..28 scalars, 32 process_version, 36 _pad0, 40 target_size vec2)
- develop.wgsl: const TM_* (17, identical values), ss(), srgb_to_linear, linear_to_srgb, luminance, tone_process_v1, tm_ev, tm_shoulder, tone_process_v2, fs_main (WB, exposure, PV branch); tone curve/HSL/etc. marked N2

**Konstanten**

- develop.wgsl TM_* values are identical to tonemap.ts (checked: all 17 match)

**Semantik (muss erhalten bleiben)**

- Overlap: lumen-gpu::ToneParams = lumen-core tonemap::ToneParams + ProcessVersion, as f32. from_adjustments_json duplicates the adjustments deserialisation and normalize_process_version.
- Differences TS vs WGSL to keep in mind: (1) the TS shoulder clamps max(x,0) below the knee, WGSL does not; unreachable because n > 1e-6 is checked first. (2) PV1 masks: TS 1-smoothstep(0,0.55,L) vs WGSL ss(0.55,0,L): equal in exact math. (3) WGSL uses select(...) per component instead of a < branch; same thresholds. (4) WGSL eff_* = global only (no masks yet, N2), shadows/highlights/whites/blacks/tint read straight from u.*. (5) f32 vs f64.
- There is no sync test between the WGSL constants and tonemap.ts (CLAUDE.md gotcha). Once lumen-core exists, add a lumen-gpu test that parses `const NAME: f32 = V;` lines in develop.wgsl and compares them to lumen_core::tonemap::TONEMAP_SHADER_CONSTANTS (names, count 17, and value as f32 == const as f32).
- What lumen-gpu should consume from lumen-core later: (a) ProcessVersion plus normalize semantics, in place of the u32 and the hand-rolled JSON parse; (b) lumen_core::adjustments::Adjustments (serde, camelCase), in place of from_adjustments_json, with ToneParams::from_adjustments in core and only the Uniforms conversion (f64 to f32, enum to u32) in gpu; (c) TONEMAP_SHADER_CONSTANTS for the WGSL sync test; in a later step the WGSL const block could be generated from core via a build.rs/format! prelude so the literal lives in one place; (d) compute_tone_curve_lut / PreparedToneCurve::lut for the N2 tone-curve stage (R8Unorm 256x1 texture, linear filter, clamp-to-edge, plus a curve_active flag = toneCurve.is_some()); (e) tone_stage as a CPU oracle in lumen-gpu tests: render synthetic ramps or single pixels through wgpu and compare to tone_stage within 2/255, which works without fixtures or goldens; (f) later the mask/lens/HSL constants (MAX_*_MASKS, HSL_CHANNELS, DISTORTION_GAIN, VIGNETTE_GAIN) the same way.
- Dependency direction: lumen-gpu depends on lumen-core, never the reverse. lumen-core keeps no wgpu, bytemuck or I/O; serde + serde_json only.

**Abhängigkeiten**

- lumen-raw
- wgpu
- bytemuck
- serde_json

**Tests**

- params.rs: 4 tests — std140 offsets/size 48; WGSL struct field order; adjustments JSON read (exposure 0.7, processVersion 2, ...); missing/null processVersion gives 1
- After N1: replace the JSON tests with lumen-core Adjustments deserialisation tests, and add a WGSL<->core constant sync test and a GPU-vs-tone_stage CPU oracle test

**Rust-API (Vorschlag)**

- // lumen-gpu after N1:
- impl Uniforms { pub(crate) fn new(p: &lumen_core::tonemap::ToneParams, pv: lumen_core::adjustments::ProcessVersion, size: (u32, u32)) -> Self }  // f64 to f32 cast here only
- // remove lumen_gpu::ToneParams or make it a thin re-export: pub use lumen_core::tonemap::ToneParams;
- pub fn tone_curve_texture_data(c: Option<&lumen_core::adjustments::ToneCurve>) -> Option<[u8; 256]>  // N2

**Referenzvektor-Eingaben**

- Reuse the tone_stage vectors from lumen-core fixtures as the GPU oracle input (same param sets; tolerance 2/255 because of f32 and the GPU's pow/log2)

**Nicht nach lumen-core**

- Uniforms layout, bytemuck, WGSL, the pipeline: these stay in lumen-gpu
- Texture upload and the sampler for the tone-curve LUT

**Risiken**

- Precision: the TS reference is f64, the GPU is f32. lumen-core must be f64 to serve as the oracle. Vector compare epsilon: 1e-12 abs is too tight for pow/log2 chains (V8 libm vs Rust/system libm can differ by 1 ulp per call, and that adds up across exp2/log2/pow in PV2). Use ~1e-9 abs for tonemap floats, 1e-12 for tone-curve evaluate (only + * /), and exact == for LUT bytes and constants.
- LUT byte exactness: a ulp difference landing exactly on a .5 boundary of clamp01(y)*255 would flip one byte. That is unlikely with pure + * / arithmetic, but if a flip shows up, allow +/-1 on those entries only and log the count. Do not loosen tolerances globally.
- NaN semantics: JS Math.max/min propagate NaN, Rust f64::max/min drop it. Decide and document once (recommendation: non-finite input is out of contract, f64::clamp for clamp01, no NaN vectors since JSON cannot encode them anyway).
- Empty tone curve: TS computeToneCurveLut throws, evaluate returns clamp01(x). Rust needs a deliberate choice (identity ramp proposed). The wire requires >= 2 points, so this is only reachable from in-process callers.
- Duplicate x is legal on the wire (the backend checks sorted only, non-strict) and produces a step discontinuity. The port must reproduce the strict `<` segment search exactly, otherwise knot-x values return the wrong side.
- Fritsch-Carlson pass order matters (iteration i overwrites m[i+1] used by i+1). A 'cleaner' functional rewrite would change results for the steep/zigzag curves.
- ProcessVersion belongs in the adjustments module, not tonemap. Port tonemap after (or with) the adjustments serde types to avoid a temporary enum; keep the toneStage rule pv==2 -> V2 else V1 and the wire rules (edit without version = 1, preset null = leave unchanged, new = 2).
- Auto-Ton acceptance tests (8 of 26 tonemap cases) depend on autoAdjust.analyzePixels/computeAutoTone and PNG decoding of tests-fixtures/test-samples/gradient.png. Either port auto_adjust in the same step or export the rendered stats as vectors; png is a dev-dependency only.
- Exporter tooling: frontend has no tsx/vite-node runner and src imports are extensionless ESM, so plain `node --experimental-strip-types` will not resolve './adjustments'. Run export-reference-vectors.ts through vitest (e.g. a dedicated vitest config or `vitest run scripts/...`) or add a pinned vite-node/tsx devDependency. Also keep the script inside tsconfig/eslint scope or lint will flag it.
- JSON number fidelity: JSON.stringify writes the shortest round-trip f64 representation and serde_json parses it exactly (float_roundtrip is not required for shortest repr, but enable serde_json's `float_roundtrip` feature in dev-deps to be safe). Check the workspace pin serde_json =1.0.154 supports the feature.
- Drift: no WGSL<->tonemap constant sync test exists today. Until lumen-gpu consumes TONEMAP_SHADER_CONSTANTS, a constant change in tonemap.ts silently diverges the desktop renderer (shows up only on golden regeneration).
- The TS shoulder has max(x,0) below the knee, the WGSL one does not. Equivalent on the reachable path; do not 'fix' the WGSL toward TS or vice versa without a golden check (PV1 is snapshot-frozen, PV2 is golden-checked).
- GPU tone-curve sampling uses linear filtering at texel centres (u=(i+0.5)/256 vs LUT x=i/255), so GPU output is not lut[round(L*255)]. The CPU oracle for the N2 curve stage must model the bilinear sample, or tolerances must absorb it.

## Gruppe `geometry-lens`

### `frontend/src/editor/transform.ts` (228 LOC)

**Exporte**

- interface CropRect { readonly x0: number; readonly y0: number; readonly x1: number; readonly y1: number } — crop in normalised source UV
- const defaultCropRect = (): CropRect => ({x0:0,y0:0,x1:1,y1:1}) — identity crop
- function isIdentityCrop(rect: CropRect): boolean — all four edges within 1e-6 of 0/0/1/1
- function clampCropRect(rect: CropRect, minSize = 0.05): CropRect — NaN guard plus clamp to [0,1] with minimum size
- function cropOutputSize(width: number, height: number, crop: CropRect): { width: number; height: number } — output pixel size of the cropped rectangle (preview and full-res export)
- function uvTransformMatrix(crop: CropRect, angle: number, aspect = 1): Float32Array — 3x3 column-major output-UV -> source-UV (GLSL mat3)
- function applyUv(m: Float32Array, uvX: number, uvY: number): { x: number; y: number } — apply the affine matrix to a point
- function invertUvTransform(m: Float32Array): Float32Array — affine inverse, identity if singular
- type CropHandle = 'nw'|'n'|'ne'|'e'|'se'|'s'|'sw'|'w'
- type AspectRatio = 'free'|'1:1'|'3:2'|'4:3'|'16:9'
- function aspectValue(ratio: AspectRatio): number | null
- function updateCropOnDrag({ current, handle, dx, dy, aspect, imageAspect }: DragArgs): CropRect — new crop after dragging a handle, keeps the aspect ratio the Lightroom way (DragArgs is not exported: current, handle, dx, dy in normalised source UV, aspect, imageAspect = srcW/srcH)

**Konstanten**

- clampCropRect default minSize = 0.05
- isIdentityCrop tolerance = 1e-6 (strict <)
- cropOutputSize min crop extent = 0.05, min pixels = 1
- invertUvTransform singular threshold: Math.abs(det) < 1e-12
- aspectValue: '1:1'=1, '3:2'=3/2, '4:3'=4/3, '16:9'=16/9, 'free'=null
- uvTransformMatrix aspect default = 1

**Semantik (muss erhalten bleiben)**

- clampCropRect: f(v,fb) = Number.isFinite(v) ? v : fb, so NaN, +-Infinity, undefined, null and strings all fall back (x0/y0 -> 0, x1/y1 -> 1). Note that +Infinity becomes the fallback, NOT 1.
- clampCropRect order (keep it exactly): x0 = max(0, min(f(x0,0), 1-minSize)); y0 the same; x1 = max(x0+minSize, min(f(x1,1), 1)); y1 = max(y0+minSize, min(f(y1,1), 1)). x0/y0 win: if x1 < x0, x1 is pushed to x0+minSize, never the other way round. minSize itself has no guard.
- JS Math.max(0,-0) returns +0. A Rust f64::max may give -0.0, which serde_json prints as "-0.0". If byte-identical JSON matters, normalise with `v + 0.0`.
- isIdentityCrop: a NaN field gives false (the comparison fails), no clamping first.
- cropOutputSize: cw = max(0.05, x1-x0), ch = max(0.05, y1-y0). The crop is NOT clamped to <= 1 (x1-x0 = 1.5 is possible). width = max(1, Math.round(width*cw)). Math.round rounds .5 up (toward +inf); for positive values that equals Rust f64::round (e.g. 101*0.5 = 50.5 -> 51). JS divergence: NaN in the crop propagates (Math.max(0.05,NaN) = NaN, so the result is NaN), while Rust f64::max ignores NaN and gives 0.05. Rust must define this explicitly (recommended: treat a non-finite crop as 0.05 or clamp first) and leave NaN out of the vectors.
- uvTransformMatrix: cw = x1-x0, ch = y1-y0, cx = (x0+x1)/2, cy = (y0+y1)/2, c = cos(-angle), s = sin(-angle), a = (isFinite(aspect) && aspect > 0) ? aspect : 1. m0 = c*cw; m1 = s*a*cw; m3 = (-s*ch)/a; m4 = c*ch; tx = cx - 0.5*(m0+m3); ty = cy - 0.5*(m1+m4). Result [m0,m1,0, m3,m4,0, tx,ty,1]. The crop is not clamped and the angle has no NaN guard (NaN angle -> NaN matrix). Positive angle = the image turns clockwise. Rotation happens in pixel space (D^-1 R D with D = diag(aspect,1)).
- The precision of uvTransformMatrix/invertUvTransform matters: the computation runs in f64 (JS double) and every element is rounded to f32 on store (Float32Array). Rust: compute in f64 and return [f32;9] with `as f32`. Math.cos/sin can differ by 1 ulp between V8 and Rust libm; f32 rounding hides most of it, so compare with epsilon (1e-6 abs).
- applyUv: x = m[0]*u + m[3]*v + m[6]; y = m[1]*u + m[4]*v + m[7]. The f32 elements are widened to f64 and the arithmetic is f64. m[2], m[5] and m[8] are ignored.
- invertUvTransform: reads a=m0, b=m1, c=m3, d=m4, tx=m6, ty=m7 (f32 -> f64). det = a*d - b*c. If |det| < 1e-12, return exactly [1,0,0,0,1,0,0,0,1]. Otherwise inv = 1/det; ai = d*inv; bi = -b*inv; ci = -c*inv; di = a*inv; txi = -(ai*tx + ci*ty); tyi = -(bi*tx + di*ty). Result [ai,bi,0, ci,di,0, txi,tyi,1] as f32.
- aspectValue: everything that is not a known ratio (default branch) -> null. In Rust the enum is closed, so 'free' -> None.
- updateCropOnDrag step 1: handle.includes('w') -> x0 = cur.x0+dx; includes('e') -> x1 = cur.x1+dx; includes('n') -> y0 = cur.y0+dy; includes('s') -> y1 = cur.y1+dy.
- updateCropOnDrag with a ratio: cropW = x1-x0 (after the drag); targetCropH = cropW*imageAspect/ratio. Edge handle e/w: centred on cy = (cur.y0+cur.y1)/2, so y0 = cy-targetH/2 and y1 = cy+targetH/2. Edge handle n/s: cropH = y1-y0, targetW = cropH*ratio/imageAspect, centred on cx = (cur.x0+cur.x1)/2. Corner: X is the master and dy is IGNORED. For 'nw'/'ne' the anchor is y1 (= cur.y1) and y0 = anchor - targetH; for 'se'/'sw' the anchor is y0 (= cur.y0) and y1 = anchor + targetH.
- updateCropOnDrag always ends with clampCropRect(...) using the default minSize 0.05. After clamping, the aspect ratio can be violated; it is NOT enforced again. imageAspect has no guard (0 -> targetH 0 / division by 0 -> Inf -> the clamp fallback catches it).
- Serde wire: CropRect {x0,y0,x1,y1} (rename_all camelCase changes nothing). AspectRatio needs an explicit #[serde(rename = "1:1")] etc. and 'free'. CropHandle lowercase 'nw','n',...

**Tests**

- frontend/tests/transform.test.ts: 21 cases. uvTransformMatrix (4): identity; centre crop 0.25..0.75 maps (0.5,0.5) to the centre; (0,0)->(0.25,0.25) and (1,1)->(0.75,0.75); a 90 deg rotation keeps the centre. isIdentityCrop (2). clampCropRect (3): <0 -> 0 (toBe, i.e. Object.is, so +0), >1 -> 1, minimum size 0.05 for x0=0.5,x1=0.51. aspectValue (2). invertUvTransform (5): identity; round trip for crop 0.2/0.3/0.8/0.7; source (0.5,0.5) -> out (0.5,0.5) and source (0.25,0.25) -> (0,0); round trip with angle 0.05 and crop 0.1..0.9 at point (0.3,0.7) to 4 digits; degenerate [0,0,0,0,0,0,0.5,0.5,1] -> exact identity. updateCropOnDrag (4): free 'se' dx=-0.1 dy=-0.2 -> x1=0.9, y1=0.8; 1:1 on imageAspect 1 'e' dx=-0.4 -> 0.6x0.6 centred at 0.5; 1:1 on imageAspect 1.5 -> w 0.6, h 0.9; cropOutputSize 6000x4000 identity -> 6000x4000, half crop -> 3000x2000, zero crop on 100x100 -> >=1. NaN guard (1): {x0:NaN, y0:undefined, x1:'x', y1:null} -> finite, x1>x0, y1>y0. toBeCloseTo(_,5) = |diff| < 5e-6.
- frontend/tests/core-transform-aspect.test.ts: 6 cases with W=3000, H=1000, aspect 3. For 2 crops ({0,0,1,1} and {0.1,0.2,0.7,0.9}): angle 0.12 keeps pixel distances between all pairs of 5 points to 3 digits (output pixel = u*W*cropW, v*H*cropH). Right angle kept (cos ~ 0, 5 digits) at angle 0.1. Measured pixel angle = -angle (0.08, 6 digits). Crop centre fixed: crop {0.1,0.2,0.7,0.9}, angle -0.15 -> (0.4,0.55), plus round trip at (0.2,0.9). Default aspect equals aspect 1, bit-identical.

**Rust-API (Vorschlag)**

- #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] #[serde(rename_all = "camelCase")] pub struct CropRect { pub x0: f64, pub y0: f64, pub x1: f64, pub y1: f64 }
- impl Default for CropRect { fn default() -> Self { CropRect { x0: 0.0, y0: 0.0, x1: 1.0, y1: 1.0 } } }
- pub const DEFAULT_MIN_CROP_SIZE: f64 = 0.05; pub const IDENTITY_EPS: f64 = 1e-6; pub const SINGULAR_DET_EPS: f64 = 1e-12;
- impl CropRect { pub fn is_identity(&self) -> bool; pub fn clamped(&self, min_size: f64) -> CropRect }  // or free fns below
- pub fn clamp_crop_rect(rect: CropRect, min_size: f64) -> CropRect
- #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)] pub struct PixelSize { pub width: u32, pub height: u32 }
- pub fn crop_output_size(width: u32, height: u32, crop: &CropRect) -> PixelSize
- pub type UvMat3 = [f32; 9];  // column-major, matches GLSL/WGSL mat3x3
- pub const IDENTITY_MAT3: UvMat3 = [1.,0.,0., 0.,1.,0., 0.,0.,1.];
- pub fn uv_transform_matrix(crop: &CropRect, angle: f64, aspect: f64) -> UvMat3  // caller passes 1.0 for the TS default
- pub fn apply_uv(m: &UvMat3, u: f64, v: f64) -> (f64, f64)  // or a small Vec2 { x, y } struct
- pub fn invert_uv_transform(m: &UvMat3) -> UvMat3
- #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum CropHandle { Nw, N, Ne, E, Se, S, Sw, W }  // + fn has_n/has_s/has_e/has_w, is_horizontal_edge (E|W), is_vertical_edge (N|S)
- #[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)] pub enum AspectRatio { #[default] #[serde(rename="free")] Free, #[serde(rename="1:1")] Square, #[serde(rename="3:2")] R3x2, #[serde(rename="4:3")] R4x3, #[serde(rename="16:9")] R16x9 }
- impl AspectRatio { pub fn value(self) -> Option<f64> }
- pub struct CropDrag { pub current: CropRect, pub handle: CropHandle, pub dx: f64, pub dy: f64, pub aspect: AspectRatio, pub image_aspect: f64 }
- pub fn update_crop_on_drag(d: &CropDrag) -> CropRect

**Referenzvektor-Eingaben**

- clamp_crop_rect: {-0.5,-0.5,0.5,0.5}, {0.5,0.5,1.5,1.5}, {0.5,0.5,0.51,0.51}, inverted {0.8,0.8,0.2,0.2}, {0.97,0,1,1}, minSize 0.1 and 0.05, non-finite NaN/+Inf/-Inf per field (encode as strings "NaN"/"Infinity"/"-Infinity" because JSON has no NaN; read them in Rust with a lenient deserializer)
- is_identity_crop: default, {1e-7,0,1,1} (true), {1e-6,0,1,1} (false, strict <), {0.1,0,1,1}
- crop_output_size: 6000x4000 x {identity, 0.25..0.75, zero crop, x1<x0, 0..1.5}, rounding edge 101x101 with crop width 0.5 (50.5 -> 51), 1x1 with a tiny crop
- uv_transform_matrix: crops {identity, 0.25..0.75, 0.2/0.3/0.8/0.7, 0.1/0.2/0.7/0.9, degenerate x0=x1} x angles {0, 0.05, -0.05, 0.08, 0.12, -0.15, pi/2, -pi/4} x aspects {1, 1.5, 3, 2/3, 0 (guard), -1 (guard), NaN/Inf (guard)} -> matrix as an array of f32 values (Array.from(Float32Array)); also apply_uv at points (0,0),(1,0),(0,1),(1,1),(0.5,0.5),(0.3,0.7),(0.2,0.9) and invert_uv_transform of each matrix plus the degenerate matrix [0,0,0,0,0,0,0.5,0.5,1]
- update_crop_on_drag: all 8 handles x all 5 AspectRatio x imageAspect {1, 1.5, 2/3} x (dx,dy) {(-0.1,-0.2), (0.1,0.05), (-0.4,0), (0,-0.3), (0.9,0.9) overshoot} with current {identity, 0.2/0.2/0.8/0.8}

**Nicht nach lumen-core**

- CropOverlay.tsx pointer/drag handling, EditorOverlayCanvas.tsx memoisation of the matrix, Canvas.tsx aspectOf(renderer)/uniform upload (GPU side goes to lumen-gpu/N2)
- store.ts calls clampCropRect when state is set/loaded (state reducer, a later module)

### `frontend/src/editor/lens.ts` (80 LOC)

**Exporte**

- interface LensCorrection { readonly distortion: number; readonly vignette: number; readonly tcaR: number; readonly tcaB: number } — slider values -1..+1
- const defaultLensCorrection = (): LensCorrection => ({distortion:0,vignette:0,tcaR:0,tcaB:0})
- const DISTORTION_GAIN = 0.4 — k1 = distortion * gain (Brown-Conrady)
- const VIGNETTE_GAIN = 2.0
- const TCA_GAIN = 0.05
- function clampLens(c: LensCorrection): LensCorrection — non-finite -> 0, otherwise clamp to [-1,1]
- function applyDistortion(u: number, v: number, distortion: number): { u: number; v: number } — 1-term Brown-Conrady in UV
- function vignetteMultiplier(u: number, v: number, vignette: number): number — 1 + vignette*VIGNETTE_GAIN*r^2

**Konstanten**

- DISTORTION_GAIN = 0.4
- VIGNETTE_GAIN = 2.0
- TCA_GAIN = 0.05
- clamp range for all LensCorrection fields = [-1, 1]

**Semantik (muss erhalten bleiben)**

- clampLens: f(v) = Number.isFinite(v) ? max(-1, min(1, v)) : 0. NaN, +Infinity and -Infinity ALL become 0 (not +-1), and so do undefined, null and strings. Rust: if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 }.
- applyDistortion: cu = u-0.5, cv = v-0.5, r2 = cu^2+cv^2, k1 = distortion*DISTORTION_GAIN, factor = 1+k1*r2, result (cu*factor+0.5, cv*factor+0.5). distortion is NOT clamped. The output may leave [0,1] (the sampler clamps with CLAMP_TO_EDGE). Identical to GLSL main() in shaders.ts:236-239.
- vignetteMultiplier: 1 + vignette*VIGNETTE_GAIN*r2, not clamped (it can go negative for vignette < -1 or u/v outside 0..1). The shader clamps afterwards with c = clamp(c,0,1) (shaders.ts:434-436); that is not part of lens.ts.
- TCA exists in lens.ts ONLY as data plus the constant. The formula lives only in the shader: if |tcaR| > 0.001 || |tcaB| > 0.001 then kr = kg + tcaR*TCA_GAIN, kb = kg + tcaB*TCA_GAIN, per-channel UV = dc*(1+k*dr2)+0.5; G and A use the shared src_uv. Recommendation: lumen-core gets an extra apply_distortion_k(u,v,k) / tca_uvs(...) as the CPU reference for WGSL (the spec lists 'lens (Brown-Conrady, Vignette, TCA)'), clearly marked as an addition, not part of the 1:1 port.
- Serde wire camelCase: {distortion, vignette, tcaR, tcaB}. The backend (LensCorrectionData) requires all 4 fields with ge=-1/le=1. In presets the field is optional (lensCorrection: null).

**Tests**

- frontend/tests/lens.test.ts: 9 cases. defaultLensCorrection all 0 (1). clampLens (2): {99,-99,5,-5} -> {1,-1,1,-1}; in-range values unchanged. applyDistortion (3): centre fixed at distortion 0.7; distortion 0 is the identity on a 5x5 grid; (0,0) at distortion 1 -> -0.5*(1+0.4*0.5)+0.5 = -0.1. vignetteMultiplier (2): centre = 1 for 0/0.5/-0.5; corner (0,0) at +-0.5 -> 1 +- 0.5*2*0.5. NaN guard (1): {NaN, undefined, 'x', null} -> finite, distortion exactly 0.
- frontend/tests/shader-limits-sync.test.ts (not in scope but relevant): regex checks DISTORTION_GAIN/VIGNETTE_GAIN/TCA_GAIN in FRAG_SRC against lens.ts (toBeCloseTo 5). There is no equivalent for WGSL (develop.wgsl has N2 placeholders at lines 156/196).

**Rust-API (Vorschlag)**

- #[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)] #[serde(rename_all = "camelCase")] pub struct LensCorrection { pub distortion: f64, pub vignette: f64, pub tca_r: f64, pub tca_b: f64 }
- pub const DISTORTION_GAIN: f64 = 0.4; pub const VIGNETTE_GAIN: f64 = 2.0; pub const TCA_GAIN: f64 = 0.05;
- pub fn clamp_lens(c: LensCorrection) -> LensCorrection  // or impl LensCorrection { pub fn clamped(self) -> Self }
- pub fn apply_distortion(u: f64, v: f64, distortion: f64) -> (f64, f64)
- pub fn vignette_multiplier(u: f64, v: f64, vignette: f64) -> f64
- // optional addition (shader reference): pub const TCA_ACTIVE_EPS: f64 = 0.001; pub fn apply_distortion_k(u: f64, v: f64, k1: f64) -> (f64, f64); pub fn tca_uvs(u: f64, v: f64, c: &LensCorrection) -> [(f64, f64); 3]

**Referenzvektor-Eingaben**

- apply_distortion: u,v in {0, 0.25, 0.5, 0.75, 1, -0.1, 1.1} squared x distortion {-1, -0.5, 0, 0.3, 0.7, 1, 2 (unclamped)}
- vignette_multiplier: same grid x vignette {-1, -0.5, 0, 0.5, 1, 1.5}
- clamp_lens: {99,-99,5,-5}, {0.5,-0.3,0.1,-0.2}, {1,-1,1,-1} boundary, non-finite NaN/Infinity/-Infinity per field (string encoding)
- constants: {DISTORTION_GAIN, VIGNETTE_GAIN, TCA_GAIN} as their own vector so drift between Rust and TS shows up

**Nicht nach lumen-core**

- GLSL uniform binding (u_lensDistortion etc.) in Canvas/webgl.ts, the TCA texture sampling in the shader (lumen-gpu, N2)
- store.ts clampLens on merge (reducer, a later module)

### `frontend/src/editor/lensProfile.ts` (76 LOC)

**Exporte**

- interface LensProfile { readonly id: string; readonly make: string; readonly modelMatch: string; readonly focalMin?: number; readonly focalMax?: number; readonly k1: number; readonly vignette: number; readonly comment?: string }
- interface LensProfileBundle { readonly version: number; readonly profiles: ReadonlyArray<LensProfile> }
- const PROFILES: ReadonlyArray<LensProfile> — profiles from profiles.json (cast without validation)
- type LookupReason = 'matched' | 'no-make' | 'no-model' | 'no-match'
- interface LookupResult { readonly profile: LensProfile | null; readonly reason: LookupReason }
- function findLensProfile(make: string | null | undefined, model: string | null | undefined, focalLen: number | null | undefined, profiles: ReadonlyArray<LensProfile> = PROFILES): LookupResult — first match in list order
- function profileToCorrection(profile: LensProfile): LensCorrection — distortion = clamp(k1/DISTORTION_GAIN), vignette = clamp(vignette), tcaR = tcaB = 0

**Konstanten**

- profiles.json: version = 1, 18 profiles, top-level keys '$comment', 'version', 'profiles'
- Profile order (index id make modelMatch focalMin focalMax k1 vignette):
- 0 canon-eos-600d-kit-wide Canon 'EOS 600D' - 30 -0.30 0.30
- 1 canon-eos-600d-kit-mid Canon 'EOS 600D' 30 70 -0.10 0.15
- 2 canon-eos-600d-kit-tele Canon 'EOS 600D' 70 - 0.05 0.10
- 3 canon-eos-r-rf-wide Canon 'EOS R' - 35 -0.20 0.35
- 4 canon-eos-r-rf-mid Canon 'EOS R' 35 80 -0.08 0.20
- 5 canon-eos-r-rf-tele Canon 'EOS R' 80 - 0.04 0.10
- 6 sony-a7m3-fe-wide Sony 'ILCE-7M3' - 35 -0.25 0.40
- 7 sony-a7m3-fe-mid Sony 'ILCE-7M3' 35 85 -0.05 0.20
- 8 sony-a7m3-fe-tele Sony 'ILCE-7M3' 85 - 0.06 0.10
- 9 nikon-d7100-dx-wide Nikon 'D7100' - 35 -0.28 0.30
- 10 nikon-d7100-dx-mid Nikon 'D7100' 35 105 -0.05 0.15
- 11 nikon-d7100-dx-tele Nikon 'D7100' 105 - 0.04 0.08
- 12 fujifilm-x-pro1-wide Fujifilm 'X-Pro1' - 24 -0.22 0.35
- 13 fujifilm-x-pro1-mid Fujifilm 'X-Pro1' 24 60 -0.06 0.18
- 14 olympus-em5-mft-wide Olympus 'E-M5' - 24 -0.20 0.25
- 15 olympus-em5-mft-mid Olympus 'E-M5' 24 60 -0.05 0.15
- 16 panasonic-g9-mft-wide Panasonic 'DC-G9' - 25 -0.20 0.25
- 17 panasonic-g9-mft-mid Panasonic 'DC-G9' 25 60 -0.05 0.15

**Semantik (muss erhalten bleiben)**

- Check order: !make -> 'no-make' (the empty string '' counts as missing) BEFORE !model -> 'no-model' ('' also counts as missing). Both missing -> 'no-make'.
- make: p.make.toLowerCase() !== make.toLowerCase(). EXACT comparison after lowercasing, no trim (a trailing space breaks the match).
- model: model.toLowerCase().includes(p.modelMatch.toLowerCase()). Substring, case-insensitive. An empty modelMatch always matches. Consequence that must be kept: 'EOS R' also matches 'EOS RP', 'EOS R5', 'EOS R6' and even 'EOS Rebel T3i' (contains 'eos r').
- focal = typeof focalLen === 'number' ? focalLen : null. NaN counts as a number: NaN < min and NaN > max are false, so nothing is skipped and the first profile with the right make/model wins (same as null). Rust: Option<f64>; NaN behaves identically through IEEE comparisons, so don't filter it out. +Infinity is skipped by any profile with focalMax.
- Range boundaries are INCLUSIVE on both sides: skip only if focal < focalMin or focal > focalMax. With overlapping boundaries the list order decides: Canon 600D @30 -> kit-wide (not mid), @70 -> kit-mid; EOS R @35 -> wide, @80 -> mid; Sony @35 -> wide, @85 -> mid; Nikon @35 -> wide, @105 -> mid; Fuji/Olympus @24 -> wide; Panasonic @25 -> wide. Above the mid range for Fuji/Olympus/Panasonic (>60) -> 'no-match'.
- focal === null: the range filter is ignored completely, so the first make/model profile matches (usually '*-wide').
- Lowercasing: JS toLowerCase vs Rust str::to_lowercase are the same for ASCII. For non-ASCII (e.g. Turkish I, special characters) there are theoretical differences; irrelevant in the corpus.
- profileToCorrection: distortion = max(-1, min(1, k1/0.4)), vignette = max(-1, min(1, vignette)), tcaR = tcaB = 0 always. No NaN guard (NaN stays NaN; same with Rust f64::clamp). Float detail: -0.30/0.4 = -0.7499999999999999 and 0.05/0.4 = 0.125 in IEEE; identical in Rust.
- PROFILES is cast without validation ('as unknown as'). The Rust port should parse with serde, panic on error, and have a test that parses it. The bundle contains '$comment', so do NOT use deny_unknown_fields at bundle level (or add an explicit #[serde(rename = "$comment")] field).
- Serde wire: LensProfile camelCase (modelMatch, focalMin, focalMax), optional fields with #[serde(default, skip_serializing_if = "Option::is_none")]. LookupReason with rename_all = "kebab-case" gives exactly 'matched'/'no-make'/'no-model'/'no-match'. LookupResult {profile: LensProfile|null, reason}.
- Caller (only here): pages/Editor.tsx:614 findLensProfile(decoded.cameraMake, decoded.cameraModel, decoded.focalLen), then setLensCorrection(profileToCorrection(p), 'auto') and setLensProfile(p.id). Backend lensProfileId max_length=80.

**Abhängigkeiten**

- frontend/src/editor/lens.ts (DISTORTION_GAIN, LensCorrection)
- infra/lensfun/profiles.json

**Tests**

- frontend/tests/lensProfile.test.ts: 9 cases. findLensProfile (6) against SAMPLE (x-wide Sony ILCE-7 max35; x-tele min80; x-mid 35..80, deliberately AFTER tele; fuji-wide): Sony ILCE-7M3 @24 -> x-wide; @79 -> x-mid, @100 -> x-tele; lowercase 'sony'/'ilce-7m3' -> x-wide; null make -> no-make, null model -> no-model; Hasselblad X1D -> no-match; focal null -> x-wide (first match). profileToCorrection (2): k1 -0.2 -> -0.5 (close 5), vignette 0.3; k1 -2 -> -1, vignette 99 -> 1 (toBe). Corpus (1): real PROFILES, all 'matched' for Canon EOS 600D@25, Canon EOS R@70, Sony ILCE-7M3@32, Nikon D7100@135, Fujifilm X-Pro1@24, Olympus E-M5@38, Panasonic DC-G9@25.

**Rust-API (Vorschlag)**

- #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] #[serde(rename_all = "camelCase")] pub struct LensProfile { pub id: String, pub make: String, pub model_match: String, #[serde(default, skip_serializing_if = "Option::is_none")] pub focal_min: Option<f64>, #[serde(default, skip_serializing_if = "Option::is_none")] pub focal_max: Option<f64>, pub k1: f64, pub vignette: f64, #[serde(default, skip_serializing_if = "Option::is_none")] pub comment: Option<String> }
- #[derive(Clone, Debug, Deserialize)] pub struct LensProfileBundle { pub version: u32, pub profiles: Vec<LensProfile> }  // ignores '$comment'
- const PROFILES_JSON: &str = include_str!("../../../../schemas/lensfun/profiles.json");  // from desktop/crates/lumen-core/src/lens_profile.rs
- pub static PROFILES: std::sync::LazyLock<Vec<LensProfile>>  // serde_json::from_str(PROFILES_JSON).expect(...)
- pub fn profiles() -> &'static [LensProfile]
- #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "kebab-case")] pub enum LookupReason { Matched, NoMake, NoModel, NoMatch }
- #[derive(Clone, Copy, Debug, PartialEq, Serialize)] pub struct LookupResult<'a> { pub profile: Option<&'a LensProfile>, pub reason: LookupReason }
- pub fn find_lens_profile<'a>(make: Option<&str>, model: Option<&str>, focal_len: Option<f64>, profiles: &'a [LensProfile]) -> LookupResult<'a>  // Some("") must give NoMake/NoModel, like JS !''
- pub fn find_lens_profile_default(make: Option<&str>, model: Option<&str>, focal_len: Option<f64>) -> LookupResult<'static>
- pub fn profile_to_correction(profile: &LensProfile) -> LensCorrection

**Referenzvektor-Eingaben**

- find_lens_profile against the real profiles: the 7 corpus cases; every range boundary (Canon 600D @29.9/30/30.1/70/70.1; EOS R @35/80; Sony @35/85; Nikon @35/105; Fuji/Olympus @24/60/61; Panasonic @25/60/61); focal null and NaN (string encoding); 'EOS RP', 'EOS R5', 'Canon EOS Rebel T3i', 'EOS 600D ' with trailing space; make in upper/lower case, make ' Canon' with leading space -> no-match; make ''/null -> no-make; model ''/null -> no-model; both null -> no-make; Hasselblad X1D -> no-match
- find_lens_profile against the SAMPLE list from the test (ordering effect x-tele before x-mid)
- profile_to_correction for all 18 profiles plus {k1:-2, vignette:99} and {k1:0.4, vignette:-1.5}

**Nicht nach lumen-core**

- Editor.tsx orchestration (setLensCorrection 'auto', setLensProfile) and decoded.cameraMake/Model/focalLen from libraw-wasm; on desktop that data comes from lumen-raw (LibRaw FFI)

### `infra/lensfun/profiles.json` (159 LOC)

**Exporte**

- JSON {"$comment": string, "version": 1, "profiles": LensProfile[]}

**Konstanten**

- version = 1
- 18 profiles (see lensProfile.ts constants)
- '$comment' documents: distortion = k1 / DISTORTION_GAIN, vignette = slider value (positive = brighten the corners)

**Semantik (muss erhalten bleiben)**

- File order is semantically relevant (first match wins with overlapping focal boundaries): the move must not reorder entries or reformat with sorting.
- Code import today: ONLY frontend/src/editor/lensProfile.ts:9 `import profilesData from "../../../infra/lensfun/profiles.json"` (Vite JSON import, also used by vitest; tests use it indirectly through PROFILES).
- Docker/build paths that depend on the location: frontend/Dockerfile:3-4 (comment), :16-17 `COPY infra/ /app/infra/` (copies all of infra/ only for this import); deployment/docker-compose.prod.yml:258-259 (comment: build context is the repo root because of infra/lensfun/profiles.json); .dockerignore does NOT exclude infra/ today. With a move to schemas/: Dockerfile needs `COPY schemas/ /app/schemas/` (or only the JSON files) instead of/as well as infra/. If .dockerignore later excludes schemas/*, add a re-include like edit-groups.json.
- Comment/doc references that must be updated: frontend/src/editor/lensProfile.ts:378 (comment in profileToCorrection), frontend/src/editor/profileGroups.ts:6 (comment 'pattern like lensProfile.ts with infra/lensfun/profiles.json'), CLAUDE.md:119 (key files table) and :213-220 (edit-groups Docker trap, which explicitly compares with lensProfile.ts/infra/), docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md:161, plus historical specs (2026-04-27-lensfun-autodetect-design.md, 2026-04-28-phase-g-pro-corrections.md, 2026-06-05-preset-profile-export-batch-design.md and plan) — leave those historical files alone.
- The backend does NOT use profiles.json (no Python import). infra/ is not in the backend image anyway.
- infra/ keeps other content (keycloak, caddy, garage/*.toml used by backend/tests/conftest.py:159 and deployment/docker-compose.*.yml), so only the lensfun/ subfolder moves.

**Tests**

- No tests of its own. Indirectly the corpus case in lensProfile.test.ts. Recommendation for Rust: a test that parses the include_str data, checks version == 1, len == 18, unique ids and k1/vignette within [-1,1].

**Rust-API (Vorschlag)**

- Target path proposal: schemas/lensfun/profiles.json (or flat schemas/lensfun-profiles.json); from lumen-core/src/*.rs: include_str!("../../../../schemas/lensfun/profiles.json")
- Note: include_str! outside the crate directory works in the workspace but breaks `cargo package` (crate is unpublished, so acceptable) — or set CARGO_MANIFEST_DIR-relative with concat!(env!("CARGO_MANIFEST_DIR"), "/../../../schemas/lensfun/profiles.json")

**Nicht nach lumen-core**

- Vite/Docker build integration of the new path (web-frontend change, not lumen-core)

**Risiken**

- The 'EOS R' substring also matches EOS RP/R5/R6/R7 and 'EOS Rebel ...' (lowercase contains 'eos r'). This is a latent bug in the original. A 1:1 port must keep it; any fix belongs in both implementations at the same time, or the vectors drift.
- cropOutputSize NaN divergence: JS Math.max(0.05, NaN) = NaN propagates through to the result, while Rust f64::max ignores NaN. The Rust side has to define the behaviour deliberately (recommended: non-finite -> 0.05) and the vector set must not contain NaN crops, or it must document the deviation.
- Float32 rounding: uvTransformMatrix/invertUvTransform compute in f64 and store as f32. Rust must use exactly that order (f64 computation, `as f32` at the end, inputs to invert as f32 -> f64). Otherwise results differ by up to f32 ulp. V8 Math.sin/cos vs Rust libm can differ by 1 ulp, so compare with epsilon (about 1e-6 abs), not bit-exactly.
- JSON reference vectors can't carry NaN/Infinity. The non-finite guards (clampCropRect, clampLens, uvTransformMatrix aspect, findLensProfile focal NaN) need a string encoding ('NaN','Infinity','-Infinity') in the export script plus a lenient deserializer in the Rust tests. Without that, exactly the guard paths go untested.
- Garbage inputs (undefined, null, 'x') in clampCropRect/clampLens are a deserialization question in Rust (struct fields f64). Decision needed: reject strictly (like the backend's Pydantic, ge/le 0..1 or -1..1) or deserialize leniently to NaN and then clamp. The TS behaviour (fallback to identity / 0) only maps 1:1 with the lenient variant.
- Sign of zero: JS Math.max(0,-0) = +0; Rust f64::max/clamp can return -0.0, which serde_json serialises as '-0.0'. Matters only for byte-exact JSON roundtrips (presets/YAML); normalise with `+ 0.0` if needed.
- Moving profiles.json to schemas/ breaks the prod Docker build of the web frontend unless frontend/Dockerfile (COPY infra/ -> COPY schemas/) is adjusted. As with edit-groups.json it only shows up in the Docker build, not in local pnpm build/vitest. Do the move together with edit-groups.json/adjustments.schema.json (shared schemas/ folder) and update the backend paths for edit-groups.json at the same time (another module).
- There is no constant sync test for WGSL: DISTORTION_GAIN/VIGNETTE_GAIN/TCA_GAIN are only checked against GLSL (shader-limits-sync.test.ts). When N2 adds the lens block to develop.wgsl, add a Rust test that compares lumen-core::lens constants with the WGSL literals, plus a reference vector of the constants against lens.ts.
- TCA has no TS function: the per-channel UV formula and the activation threshold 0.001 exist only in the GLSL shader (shaders.ts:244-250). With a pure 1:1 port of lens.ts, lumen-core has no CPU reference for TCA, so the export script cannot produce TCA vectors without a new TS helper function.
- updateCropOnDrag is not exactly aspect-preserving (corner ignores dy, the final clamp can break the ratio, x0/y0 take priority over x1/y1). The port must NOT 'correct' this, otherwise the vectors over all handle x ratio combinations fail.
- The export script (frontend/scripts/export-reference-vectors.ts) imports lensProfile.ts and therefore the JSON through a relative path. It needs a runner that supports JSON imports (vite-node/tsx with resolveJsonModule) and must change its import path along with the data-file move.

## Gruppe `analysis`

### `frontend/src/editor/histogram.ts` (53 LOC)

**Exporte**

- interface HistogramBins { readonly r: Uint32Array; readonly g: Uint32Array; readonly b: Uint32Array; readonly max: number } - per-channel counts plus max bin count for scaling
- const HISTOGRAM_BIN_COUNT = 64
- function computeHistogram(data: Uint8ClampedArray | Uint8Array, binCount: number = HISTOGRAM_BIN_COUNT): HistogramBins - RGB histogram from RGBA8 bytes (alpha ignored)

**Konstanten**

- HISTOGRAM_BIN_COUNT = 64 (exported default binCount)
- SAMPLE_DIM = 128 (Histogram.tsx caller, not in module: canvas drawn into 128x128 before computeHistogram)

**Semantik (muss erhalten bleiben)**

- Input: RGBA8 interleaved, 4 bytes/pixel, alpha byte ignored entirely (no premultiply handling).
- Guard order: first binCount <= 0 || binCount > 256 -> throw Error('binCount muss in (0, 256] liegen, war X'); then data.length % 4 !== 0 -> throw 'Pixel-Daten muessen ein Vielfaches von 4 (RGBA) sein'. Valid range is 1..=256 inclusive.
- Bin index = Math.min(binCount-1, Math.floor(v / (256 / binCount))) computed in f64; shift is f64 (non-power-of-two binCount gives inexact shift, e.g. 256/3). The min clamp never triggers for v<=255 but keep it. Port either as f64 identical expression, or as integer (v*binCount)>>8 / 256 ONLY after an exhaustive test over all binCount 1..=256 x v 0..=255 proving equality.
- max = largest count over all three channels and all bins; if 0 (empty input) returns 1 (`max || 1`), so empty data is valid and yields all-zero bins with max 1.
- Empty buffer (length 0) is valid, not an error.
- Counts are Uint32 (wrap at 2^32 in TS); Rust: u32 with wrapping_add or just u32 (unreachable in practice).
- TS NaN/fractional binCount pass the guard (NaN) or throw RangeError from Uint32Array (fractional) - irrelevant in Rust with usize.

**Tests**

- frontend/tests/histogram.test.ts: 6 cases
- liefert drei Channels mit binCount Bins (len 8 each)
- 0 -> bin 0, 255 -> last bin (binCount 4)
- max = highest count across channels (10 px R=0,G=255,B=128 -> max 10)
- empty input -> max 1
- length 7 -> error 'Vielfaches von 4'
- binCount 0 and 257 -> error 'binCount'

**Rust-API (Vorschlag)**

- pub const HISTOGRAM_BIN_COUNT: usize = 64;
- #[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)] pub struct HistogramBins { pub r: Vec<u32>, pub g: Vec<u32>, pub b: Vec<u32>, pub max: u32 }
- #[derive(Debug, thiserror::Error, PartialEq, Eq)] pub enum HistogramError { #[error("binCount muss in (0, 256] liegen, war {0}")] InvalidBinCount(usize), #[error("Pixel-Daten muessen ein Vielfaches von 4 (RGBA) sein")] NotRgba { len: usize } }
- pub fn compute_histogram(rgba: &[u8], bin_count: usize) -> Result<HistogramBins, HistogramError>  // check bin_count before length, iterate rgba.chunks_exact(4)
- fn bin_index(v: u8, bin_count: usize) -> usize { ((v as f64 / (256.0 / bin_count as f64)).floor() as usize).min(bin_count - 1) }

**Referenzvektor-Eingaben**

- Ramp buffer: 256 pixels with R=i, G=255-i, B=(i*7)&255, A=255; binCount in {1,2,3,4,5,7,13,64,100,128,255,256} -> exact integer equality
- Constant buffers (all 0, all 255, all 128) at binCount 64
- Empty buffer -> {r:[0..],max:1}
- Seeded random 64x64 RGBA (store bytes base64 in JSON, do not reimplement PRNG) at binCount 64
- Error cases: binCount 0/257, length 7 (Rust: expect Err variant; only error kind compared, not message)

**Nicht nach lumen-core**

- Histogram.tsx: requestAnimationFrame, canvas drawImage to 128x128 (SAMPLE_DIM) and getImageData; React state. Desktop does its own downscale/readback (wgpu RGBA8 readback) and calls compute_histogram.

### `frontend/src/editor/autoAdjust.ts` (245 LOC)

**Exporte**

- interface HistogramStats { readonly p005: number; readonly p500: number; readonly p995: number; readonly meanR: number; readonly meanG: number; readonly meanB: number; readonly trimmedMeanR: number; readonly trimmedMeanG: number; readonly trimmedMeanB: number } - luminance quantiles + raw and trimmed channel means, all in 0..1
- function analyze(canvas: HTMLCanvasElement): HistogramStats | null - canvas -> 200x200 RGBA -> analyzePixels (DOM, out of scope)
- function analyzePixels(data: Uint8ClampedArray | Uint8Array): HistogramStats | null - pure stats over RGBA8
- function computeAutoTone(stats: HistogramStats, current: Adjustments): Partial<Adjustments> - NEW absolute values for exposure/whites/blacks (+contrast if range<0.5), i.e. current+delta clamped
- function computeAutoWb(stats: HistogramStats, current: Adjustments): Partial<Adjustments> - new absolute temperature/tint from trimmed gray-world

**Konstanten**

- ANALYSIS_SIZE = 200 (private; canvas squashed to 200x200 without aspect preservation in readDownscaled)
- Rec.709 luma weights 0.2126 / 0.7152 / 0.0722
- Quantile fractions 0.005 / 0.05 / 0.5 / 0.95 / 0.995
- targetMedian = 0.45; median floor 0.02; dExposure clamp [-1.5, 1.5]; exposure clamp [-5, 5]
- whites: trigger p995 < 0.85; dWhites = min(0.4, (0.95 - p995) * 1.2); clamp [-1, 1]
- blacks: trigger p005 > 0.15; dBlacks = -min(0.3, (p005 - 0.05) * 1.0); clamp [-1, 1]
- contrast: trigger range = p995 - p005 < 0.5; dContrast = (0.5 - range) * 0.5; clamp [-1, 1]
- WB: sumRb floor 0.001, g floor 0.001; temp gain 0.4, tint gain 0.3 (same literals as shaders.ts:312-313 and tonemap.ts:144-145); clamp [-1, 1]

**Semantik (muss erhalten bleiben)**

- analyzePixels: data.length < 4 -> null. No %4 check: n = data.length/4 may be fractional and trailing bytes read undefined -> NaN sums (garbage). Rust: require len % 4 == 0 (return None otherwise) and iterate chunks_exact(4); document as intentional divergence, vectors only with valid lengths.
- Alpha ignored. Input is the RENDERED 8-bit sRGB output (after all adjustments), not the source; iterative semantics: clicking again refines.
- lum = Math.round(0.2126*r + 0.7152*g + 0.0722*b) in f64, evaluated left to right ((a+b)+c), no FMA. Math.round = half toward +inf; for these non-negative values f64::round (half away from zero) is identical. Max value 255 (weights sum to 1), index 0..=255.
- Per-bin Uint32 counts and Float64 per-bin channel sums; sumR/G/B are f64 sums of integers -> exact (< 2^53), so summation order does not matter here.
- Quantile scan i = 0..255 with cum += bins[i]; thresholds targetX = total * fraction (f64); condition cum >= target; each flag set once at first crossing; p005/p500/p995 = i / 255 (f64); trimLow/trimHigh are integer bin indices (defaults 0 / 255). Loop breaks at first cum >= target995, after all other checks in the same iteration (so all lower quantiles are set by then).
- Trimmed mean sums bins trimLow..=trimHigh INCLUSIVE (whole quantile bins, not exact 5%/95% cut). Fallback to untrimmed mean if tCount == 0 is effectively dead for valid input (crossing bin always has count > 0) but must be kept.
- Division order matters for bit-exactness: mean = sumR / n / 255 (two divisions, not sumR/(n*255)); trimmed = tR / tCount / 255.
- computeAutoTone returns Partial: exposure, whites, blacks ALWAYS present; contrast present ONLY when range < 0.5 (strict). Values are absolute (current + delta, clamped), caller spreads them over current.
- median = Math.max(0.02, p500); dExposure = clamp(log2(0.45 / median), -1.5, 1.5); exposure = clamp(current.exposure + dExposure, -5, 5). Clamp literals are hardcoded (not read from ADJUSTMENTS metadata).
- dWhites jumps discontinuously at p995 = 0.85 (0 above, >= 0.12 below). dBlacks: '* 1.0' is a no-op, keep or drop (exact either way).
- computeAutoWb: r,g,b = trimmedMean*; sumRb = max(0.001, r+b); dTempK = (b - r)/sumRb; rEff = r*(1+dTempK); bEff = b*(1-dTempK); meanRb = (rEff+bEff)/2; dTintK = meanRb / max(0.001, g) - 1; dTempSlider = dTempK / 0.4; dTintSlider = dTintK / 0.3 (division, NOT multiply by 2.5 / 3.333 - not bit-identical); temperature/tint = clamp(current + d, -1, 1). Note: ignores the shader's '* 0.5' tint split on R/B - port as-is.
- NaN: JS Math.max/Math.min propagate NaN; Rust f64::max/min drop NaN. f64::clamp propagates NaN (matches JS for the outer clamps) but Math.max(0.02, p500) and Math.max(0.001, x) with NaN would differ. Inputs from analyze_pixels are never NaN; Adjustments are schema-validated. Either add a js_max/js_min helper or document the divergence.
- Math.log2 (V8 fdlibm port) vs Rust f64::log2 (platform libm) can differ by 1 ulp -> compare exposure with epsilon ~1e-12, not bit-exact.

**Abhängigkeiten**

- frontend/src/editor/adjustments.ts (Adjustments: exposure, contrast, whites, blacks, temperature, tint)

**Tests**

- frontend/tests/autoAdjust.test.ts: 9 cases (5 computeAutoTone, 4 computeAutoWb); analyzePixels has NO direct tests - vectors must cover it
- AutoTone: dark p500=0.15 -> exposure > 0.5; bright p500=0.7 -> exposure < -0.3; flat range 0.4 -> contrast > 0; full range 0.9 -> contrast absent/0; exposure 4.5 + big delta -> exactly 5 (clamp)
- AutoWb: warm (R .6 > B .4) -> temperature < 0; cool -> > 0; gray -> temperature/tint ~0 (2 decimals); trimmed neutral while raw meanR .7 -> temperature ~0 (trimmed wins)
- Helper statsOf copies means into trimmedMeans unless set; ZERO = defaultAdjustments()

**Rust-API (Vorschlag)**

- pub const ANALYSIS_SIZE: u32 = 200; // documented contract for the caller's downscale
- #[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)] #[serde(rename_all = "camelCase")] pub struct HistogramStats { pub p005: f64, pub p500: f64, pub p995: f64, pub mean_r: f64, pub mean_g: f64, pub mean_b: f64, pub trimmed_mean_r: f64, pub trimmed_mean_g: f64, pub trimmed_mean_b: f64 }  // wire keys p005, meanR, trimmedMeanR ...
- pub fn analyze_pixels(rgba: &[u8]) -> Option<HistogramStats>
- #[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)] #[serde(rename_all = "camelCase")] pub struct AutoTone { pub exposure: f64, pub whites: f64, pub blacks: f64, #[serde(skip_serializing_if = "Option::is_none")] pub contrast: Option<f64> }
- impl AutoTone { pub fn apply_to(&self, adj: &mut Adjustments) }
- pub fn compute_auto_tone(stats: &HistogramStats, current: &Adjustments) -> AutoTone
- #[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)] pub struct AutoWb { pub temperature: f64, pub tint: f64 }  impl AutoWb { pub fn apply_to(&self, adj: &mut Adjustments) }
- pub fn compute_auto_wb(stats: &HistogramStats, current: &Adjustments) -> AutoWb
- Suggest: reuse pub const TEMP_GAIN: f64 = 0.4; pub const TINT_GAIN: f64 = 0.3; from the tonemap module so auto_wb, eyedropper and WGSL share one source (add a WGSL sync test).

**Referenzvektor-Eingaben**

- analyzePixels on 200x200 RGBA (store bytes base64 or as .bin next to JSON): solid gray 128, solid black, solid white, horizontal luminance ramp, two-tone 50/50 (quantile edge), warm-cast gradient, seeded random noise, image with 6% blown highlights (exercises trim), 1-pixel buffer (n=1), length < 4 -> null
- computeAutoTone grid: p005 in {0, 0.05, 0.15, 0.1500001, 0.3}, p500 in {0, 0.01, 0.02, 0.15, 0.45, 0.7, 1}, p995 in {0.4, 0.8499999, 0.85, 0.95, 1}, current.exposure in {0, 4.5, -4.9}, whites/blacks/contrast in {0, 0.9, -0.9}; compare presence of contrast exactly, values epsilon 1e-12
- computeAutoWb grid: trimmed (r,g,b) over {0, 0.0005, 0.2, 0.5, 0.8, 1}^3 incl. r+b=0 and g=0 (floor branches), current temperature/tint in {0, 0.95, -0.95}; epsilon 1e-12
- End-to-end: analyzePixels -> computeAutoTone/Wb on the same pixel fixtures with defaultAdjustments()

**Nicht nach lumen-core**

- readDownscaled(canvas): OffscreenCanvas/HTMLCanvasElement drawImage to 200x200 + getImageData (browser resampling, non-reproducible; aspect ratio squashed)
- analyze(canvas)
- Editor.tsx onAutoTone/onAutoWb glue: store read, {...cur, ...delta} merge, applyAdjustments (history)

### `frontend/src/editor/autoStraighten.ts` (139 LOC)

**Exporte**

- const ANALYSIS_SIZE = 256; const MAX_TILT_DEG = 10; const BIN_DEG = 0.5; const BIN_COUNT = 40
- interface StraightenResult { readonly angleRad: number; readonly confidence: number; readonly edgePixels: number } - signed correction angle (rad), 0..1 peak confidence, counted edge samples
- function analyzeStraightenAngle(rgba: Uint8ClampedArray | Uint8Array): StraightenResult | null - Sobel + angle-only Hough vote on a 256x256 RGBA8 buffer
- function analyzeCanvasStraightenAngle(canvas: HTMLCanvasElement): StraightenResult | null - canvas -> 256x256 -> analyze (DOM, out of scope)

**Konstanten**

- ANALYSIS_SIZE = 256
- MAX_TILT_DEG = 10
- BIN_DEG = 0.5
- BIN_COUNT = Math.round((2 * MAX_TILT_DEG) / BIN_DEG) = 40
- SOBEL_MIN_MAGNITUDE = 0.04 (private)
- Min edge samples 200 (edgePixels < 200 -> null), min total weight 5 (totalWeight < 5 -> null)
- Smoothing kernel [0.5, 1, 0.5]; confidence scale BIN_COUNT / 6 = 6.666...
- Caller (Editor.tsx onAutoStraighten): apply only if confidence >= 0.15; new angle = current straightenAngle + angleRad (residual, accumulative)

**Semantik (muss erhalten bleiben)**

- Input: RGBA8, row-major, y down, exactly ANALYSIS_SIZE x ANALYSIS_SIZE. rgba.length < 256*256*4 -> null; LONGER buffers are accepted and only the first 65536 pixels are read. Alpha ignored.
- Mixed precision that a port MUST reproduce for bit-exactness: lum[i] = f32( 0.2126*(r/255) + 0.7152*(g/255) + 0.0722*(b/255) ) computed in f64 then stored into Float32Array (rounded to f32). Sobel reads f32 -> f64; gx, gy, mag in f64. bins is Float32Array: bins[bin] = f32(f64(bins[bin]) + mag) on every add. totalWeight is f64. Smoothing/peakNeighbor/confidence computed in f64 from f32 bin values.
- Sobel (3x3) on interior pixels only: y in 1..N-1, x in 1..N-1 (borders skipped). a=(-1,-1) b2=(0,-1) c=(+1,-1) d=(-1,0) f=(+1,0) g=(-1,+1) h=(0,+1) j=(+1,+1); gx = -a - 2*d - g + c + 2*f + j; gy = -a - 2*b2 - c + g + 2*h + j (exact left-to-right order). mag = sqrt(gx^2+gy^2) as gx*gx + gy*gy; skip if mag < 0.04 (strict).
- aDeg = ((atan2(gy, gx) + PI/2) * 180) / PI (this operation order); aDeg = ((aDeg + 540) % 180) - 90. aDeg+540 is always positive so JS % (fmod) == Rust f64 %. tilt: aDeg > 45 -> aDeg - 90; aDeg < -45 -> aDeg + 90; else aDeg. Exclude if tilt <= -10 || tilt >= 10 (open interval).
- bin = clamp(floor((tilt + 10) / 0.5), 0, 39); bins[bin] += mag; totalWeight += mag; edgePixels++ (only in-range edges counted).
- Null if edgePixels < 200 || totalWeight < 5.
- Peak: for b in 0..40, v = bins[b] + 0.5*left + 0.5*right (missing neighbors = 0, order (bins[b] + 0.5*l) + 0.5*r); strict '>' with bestSmoothed init -1 -> FIRST (lowest index) max wins on ties.
- tiltDeg = (bestBin + 0.5) * 0.5 - 10 (bin centers -9.75..+9.75, never exactly 0); angleRad = (-tiltDeg * PI) / 180 (negated = correction). Sign convention: tilt positive = clockwise in y-down image -> negative angleRad.
- peakNeighbor = (bins[best] + left) + right (unweighted); confidence = min(1, peakNeighbor / totalWeight * (40 / 6)) evaluated as (peakNeighbor/totalWeight) * 6.666...
- Resolution is quantized to 0.5 deg bins; result angle is always a bin center.
- Math.atan2 (V8 fdlibm) vs Rust f64::atan2 (libm) may differ by 1 ulp -> a sample exactly at a bin edge or at the +-45 / +-10 cut can flip; expect exact match in practice but test with tolerance: angleRad exact-or-one-bin (0.5 deg = 0.0087266 rad), edgePixels +-few, confidence epsilon ~1e-5 (f32 bins).

**Tests**

- frontend/tests/autoStraighten.test.ts: 6 cases
- uniform gray 200 -> null
- drawTiltedEdge(+3 deg) -> correction in (-4, -2) deg
- drawTiltedEdge(-5 deg) -> correction in (4, 6) deg
- drawTiltedEdge(0) -> |correction| < 1 deg
- drawTiltedEdge(30 deg) -> null or confidence < 0.3
- MAX_TILT_DEG === 10
- drawTiltedEdge helper: background 200 gray, yEdge = N/2 + tan(tilt)*(x - N/2), 2-px ramp alpha=(d+1)/2, v = round(200*(1-alpha)), A=255

**Rust-API (Vorschlag)**

- pub const ANALYSIS_SIZE: usize = 256; pub const MAX_TILT_DEG: f64 = 10.0; pub const BIN_DEG: f64 = 0.5; pub const BIN_COUNT: usize = 40; const SOBEL_MIN_MAGNITUDE: f64 = 0.04; const MIN_EDGE_PIXELS: u32 = 200; const MIN_TOTAL_WEIGHT: f64 = 5.0;
- pub const MIN_APPLY_CONFIDENCE: f64 = 0.15; // moved from Editor.tsx so the egui app shares it
- #[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)] #[serde(rename_all = "camelCase")] pub struct StraightenResult { pub angle_rad: f64, pub confidence: f64, pub edge_pixels: u32 }
- pub fn analyze_straighten_angle(rgba: &[u8]) -> Option<StraightenResult>  // lum: Vec<f32>, bins: [f32; BIN_COUNT], total_weight: f64
- const _: () = assert!(BIN_COUNT == 40); // compile-time check of Math.round(2*MAX/BIN)

**Referenzvektor-Eingaben**

- drawTiltedEdge buffers at tilt in {-9.5, -7, -5, -3, -1, -0.3, 0, 0.3, 1, 3, 5, 7, 9.5, 12, 30, 45, 89}; store as single-channel gray8 (65536 B, base64 ~87 KB) or .bin, expand to RGBA in Rust - do NOT regenerate via tan()/round() in Rust (ulp diffs at .5 flip pixels)
- uniform gray -> null; checkerboard / noise (seeded, stored) -> low confidence; two crossing edges (horizontal + 4 deg) -> tie-break behaviour
- Buffer shorter than 256*256*4 -> null; longer buffer -> same as truncated
- Vertical edge tilted 2 deg (tests the +-90 fold path)

**Nicht nach lumen-core**

- analyzeCanvasStraightenAngle: OffscreenCanvas drawImage to 256x256 + getImageData
- Editor.tsx glue: confidence threshold application and straightenAngle accumulation (threshold constant itself can live in core)

### `frontend/src/editor/suggestPreset.ts` (74 LOC)

**Exporte**

- type Genre = "Portrait" | "Landschaft" | "Stadt" | "Natur" | "Tiere" | "Sport"
- interface SuggestionInput { readonly focalLen: number | null; readonly meanR: number; readonly meanG: number; readonly meanB: number; readonly p500: number; readonly faceCount?: number }
- function suggestGenre(input: SuggestionInput): Genre | null - first-match heuristic genre tip from focal length + stats

**Konstanten**

- Tele threshold focalLen >= 200; Tiere if meanG > meanR && meanG > meanB && meanG - meanB > 0.05
- Wide threshold focalLen <= 30; Stadt if meanB > meanR && meanB - meanR > 0.05 && sat < 0.15
- Portrait window 50 <= focalLen <= 135 with 0.35 < p500 < 0.7 && meanR > meanG && meanR - meanB > 0.03
- Natur: meanG > meanR && meanG > meanB && meanG - max(meanR, meanB) > 0.08
- faceCount >= 1 -> Portrait (E4, dropped in desktop per spec)

**Semantik (muss erhalten bleiben)**

- Evaluation order IN CODE (header comment is stale: says <35mm and >200mm and a different order - port the code, not the comment): 1) faceCount >= 1 -> Portrait; 2) focal >= 200 -> Tiere or else Sport (always returns); 3) focal <= 30 -> Stadt or else Landschaft (always returns); 4) 50 <= focal <= 135 -> Portrait only if its condition holds, otherwise FALL THROUGH; 5) Natur condition; 6) null.
- focal 31..49 and 136..199 skip all focal rules and only reach Natur/null. focalLen null skips rules 2-4. NaN focal: all comparisons false -> behaves like null.
- sat = max(R,G,B) - min(R,G,B) (computed always, used only in Stadt rule).
- All comparisons strict except focal bounds (>=200, <=30, >=50, <=135 inclusive).
- Floating boundaries: e.g. 0.55 - 0.45 = 0.10000000000000003; Rust f64 gives identical results as long as subtraction order is the same (meanB - meanR, meanG - meanB, meanR - meanB).
- Genre strings are German and used as wire/label keys (EditorBanners genreLabel, onApplySuggestion(genre) -> preset lookup); serde must emit exactly these names.
- faceCount defaults to 0 when omitted; spec says desktop suggest_preset is 'ohne Gesichter' -> drop the field (or keep face_count: u32 = 0 for future).

**Abhängigkeiten**

- frontend/src/editor/autoAdjust.ts (caller feeds HistogramStats.meanR/G/B UNTRIMMED + p500 from analyze())

**Tests**

- frontend/tests/suggestPreset.test.ts: 10 cases (7 heuristic, 3 faceCount)
- 300mm green -> Tiere; 300mm neutral -> Sport
- 24mm blue-gray (R.45 G.5 B.55) -> Stadt; 18mm warm (R.5 G.6 B.45) -> Landschaft
- 85mm R.6 G.55 B.5 p500 .55 -> Portrait
- 50mm green (R.4 G.55 B.4) p500 .45 -> Natur (Portrait condition fails, falls through)
- focal null neutral -> null
- faceCount 1 at 300mm -> Portrait; faceCount 0 == omitted; faceCount 2 without focal -> Portrait (these 3 are dropped/adapted in Rust if faces removed)

**Rust-API (Vorschlag)**

- #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)] pub enum Genre { Portrait, Landschaft, Stadt, Natur, Tiere, Sport }  // variant names == wire strings, no rename_all
- #[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)] #[serde(rename_all = "camelCase")] pub struct SuggestionInput { pub focal_len: Option<f64>, pub mean_r: f64, pub mean_g: f64, pub mean_b: f64, pub p500: f64 }
- impl SuggestionInput { pub fn from_stats(focal_len: Option<f64>, s: &HistogramStats) -> Self  // uses mean_* (untrimmed), like Editor.tsx }
- pub fn suggest_genre(input: &SuggestionInput) -> Option<Genre>

**Referenzvektor-Eingaben**

- Grid: focalLen in {null, 18, 30, 30.0001, 31, 49, 50, 85, 135, 135.5, 136, 199, 200, 300}, means from a set covering each rule boundary (diffs 0.03/0.05/0.08 +- 1e-9, sat 0.15 +- 1e-9), p500 in {0.35, 0.3500001, 0.55, 0.6999999, 0.7}; exact enum/null equality
- Export with faceCount omitted only (Rust has no faces); optionally a few faceCount>=1 rows marked skip

**Nicht nach lumen-core**

- Face detection path (faceCount, detectFacesSafe, TF.js) - spec: ohne Gesichter
- Editor.tsx runSuggestion: async face wait, load-generation guard, banner state; EditorBanners genreLabel UI text

**Risiken**

- Analysis inputs differ by construction: the web path gets its pixels from browser drawImage downscales (200x200 for auto adjust, 256x256 for straighten, 128x128 for the histogram widget) of the rendered WebGL canvas. Resampling is browser-specific and cannot be reproduced, so the reference vectors must start from fixed RGBA buffers. End-to-end parity between web and desktop for a real photo is not achievable; only the pure functions are comparable.
- All three downscales squash the image to a square without keeping the aspect ratio. For auto straighten this scales line slopes by W/H (factor 1.5 for 3:2), so the detected tilt is biased. It still converges because Editor adds the residual on every click. A 1:1 port keeps the bias. If desktop fixes it with an aspect-preserving downscale, that is a deliberate behaviour change and must be decided and documented.
- Float precision in autoStraighten is mixed: luminance and bins are Float32Array, which rounds to f32 on every store, while gx/gy/mag/totalWeight are f64. A naive all-f64 or all-f32 Rust port drifts and can flip the peak bin. The port must reproduce the f32 rounding points exactly.
- Transcendental functions: V8 Math.atan2 and Math.log2 (fdlibm ports) can differ from Rust libm by 1 ulp. log2 only needs an epsilon. atan2 can move a sample across a 0.5-deg bin edge or the +-45/+-10 cut, which changes edgePixels and possibly the peak. Compare angleRad exactly or within one bin, and edgePixels with a small tolerance.
- Summation order: analyzePixels sums integers in f64, which is exact, so order does not matter. Its divisions must keep the TS order (sum / n / 255). In autoStraighten the bin f32 accumulation follows pixel iteration order (y outer, x inner). Parallelising it (rayon) or reordering breaks bit-exactness. Keep it sequential, or accept an epsilon of about 1e-4 relative on confidence.
- Peak tie-break: strict > means the lowest bin index wins on ties. Rust iterator max_by returns the LAST maximum. Use an explicit loop.
- NaN semantics: JS Math.max/Math.min propagate NaN, Rust f64::max/min ignore it, and f64::clamp propagates it. The floors max(0.02, p500) and max(0.001, x) diverge on NaN input. This is harmless for valid inputs, but it needs a helper or a documented divergence.
- analyzePixels accepts buffers whose length is not a multiple of 4 and computes garbage (fractional n, undefined reads giving NaN). Rust should reject or ignore these via chunks_exact. That diverges, so vectors must not include such lengths.
- computeAutoTone/Wb return Partial<Adjustments> holding absolute clamped values, not deltas, despite the 'delta' naming. contrast is present only when range < 0.5. A Rust struct with Option<f64> contrast must not serialize null; use skip_serializing_if so the vectors match.
- The clamp ranges (exposure +-5, others +-1) are hardcoded literals in autoAdjust.ts, not read from the ADJUSTMENTS metadata or the schema. The WB gains 0.4/0.3 also exist in shaders.ts, tonemap.ts and the eyedropper. Move them into shared Rust constants plus a WGSL sync test; otherwise the drift will repeat (CLAUDE.md already notes there is no WGSL<->tonemap sync test).
- suggestPreset.ts has a stale header comment (35mm/200mm and a different rule order) that contradicts the code (<=30, >=200, Portrait mid-tele falls through). Port from the code. Genre values are German wire strings that the preset lookup and banner use.
- Fixture size: realistic 200x200/256x256 RGBA buffers are 160-262 KB each, 350 KB in base64. Store gray8 or binary .bin sidecars, or a small number of vectors, to keep desktop/crates/lumen-core/tests/fixtures/ small. Do not regenerate synthetic images in Rust (tan()/round() ulp differences change pixels).
- Existing tests are mostly range and inequality assertions (e.g. correction in (-4,-2)), and analyzePixels has no direct test. These tests are weak oracles, so the exported reference vectors carry most of the parity guarantee and must cover the boundaries listed per module.

## Gruppe `state-profiles`

### `frontend/src/editor/history.ts` (102 LOC)

**Exporte**

- export const MAX_HISTORY = 50 — cap on past length (enforced by the store's pushPast, NOT in this module)
- const DEBOUNCE_MS = 250 (module-private) — idle window after which a burst's before-snapshot is committed
- export interface HistorySnapshot { readonly adjustments: Adjustments; readonly masks: ReadonlyArray<MaskInstance>; readonly cropRect: CropRect; readonly straightenAngle: number; readonly lensCorrection: LensCorrection; readonly lensProfileId: string | null; readonly manualLensOverride: boolean } — what undo restores (no bypass, no selectedMaskId)
- export interface HistorySource { same 7 fields, mutable } — anything a snapshot can be taken from (the EditorState)
- export function takeSnapshot(state: HistorySource): HistorySnapshot — shallow copy of the 7 fields
- export interface DebounceContext { pendingBefore: HistorySnapshot | null; timer: ReturnType<typeof setTimeout> | null }
- export function makeDebounce(): DebounceContext — {pendingBefore:null, timer:null}
- export interface HistoryHooks { pushPast: (snapshot: HistorySnapshot) => void } — store callback: append to past, clear future
- export function captureBeforeChange(ctx: DebounceContext, before: HistorySource, hooks: HistoryHooks): void — call BEFORE a mutation; keeps the FIRST before-snapshot of a burst, (re)arms a 250 ms timer
- export function flushPending(ctx: DebounceContext, hooks: HistoryHooks): void — commit the pending snapshot now (used by undo/redo)

**Konstanten**

- MAX_HISTORY = 50
- DEBOUNCE_MS = 250

**Semantik (muss erhalten bleiben)**

- captureBeforeChange: if pendingBefore === null take a snapshot of `before`, otherwise keep the existing one (first state of the burst wins). It always clears and re-arms the timer, so the deadline is last_call + 250 ms (trailing debounce, sliding window). There is no max-wait: a drag that never pauses for 250 ms stays one entry no matter how long it runs.
- Timer fire: if pendingBefore !== null then pushPast(pendingBefore). After that pendingBefore=null and timer=null.
- flushPending: clears the timer if it is set. If pendingBefore !== null it calls pushPast and sets pendingBefore=null. Otherwise it is a no-op.
- The snapshot is the state BEFORE the first mutation. It is never the current state. The store's undo then calls takeSnapshot(current) and puts it at the front of future.
- Store-side pushPast (store.ts _snapshotBefore/undo/redo): past = [...past.slice(-(MAX_HISTORY-1)), snap], future = []. Past therefore holds at most 50 entries after a push, and every push clears future.
- Store-side cancel (_cancelPendingHistory, used by applyEditState and resetForNewImage): it clears the timer and drops pendingBefore WITHOUT pushing.
- undo(): it first runs flushPending (so a mid-drag Cmd+Z commits the burst and clears future). If past is empty after that, it returns (no-op). Otherwise target=past.last; future=[takeSnapshot(current), ...future]; past=past.slice(0,-1); restore the 7 fields from target. future has NO cap.
- redo(): it first runs flushPending. If that pushed something, future is now [], so redo becomes a no-op and the fresh edit is kept. If future is empty it returns. Otherwise target=future[0]; past=[...past, takeSnapshot(current)] with NO MAX_HISTORY cap (past can grow past 50 through redo; port this quirk or fix it on purpose and document the change); future=future.slice(1).
- No-history actions: setBypass and selectMask (UI modes). addToneCurvePoint, removeToneCurvePoint, addLinearMask, addRadialMask, removeSelectedMask and setProcessVersion take the snapshot only after their early-return guards pass, so a rejected action (cap reached, same version, endpoint index) creates no history entry. Every other setter snapshots unconditionally, even when the value does not change (for example setToneCurvePoint with an out-of-range index still snapshots and then returns the unchanged state).

**Abhängigkeiten**

- adjustments (Adjustments)
- lens (LensCorrection)
- mask (MaskInstance)
- transform (CropRect)

**Tests**

- frontend/tests/history.test.ts: 8 cases, all through useEditorStore with vi.useFakeTimers + advanceTimersByTime(300): (1) undo with empty past is a no-op; (2) one change -> 300 ms -> past=1 -> undo restores 0 and future=1; (3) burst of 5 setAdjustment calls -> ONE entry, undo goes back to 0 (not 0.4); (4) redo after undo restores 0.6 and future=0; (5) undo plus a new change+300 ms clears future; (6) addLinearMask is undoable and redo restores the same mask id; (7) 60 changes each followed by 300 ms -> past.length <= 50; (8) setBypass/selectMask(null) write no history
- frontend/tests/core-store-reset.test.ts: 2 cases. resetForNewImage cancels the pending debounce (advance 1000 ms -> past=[]); applyEditState cancels the pending debounce and sets contrast 0.3

**Rust-API (Vorschlag)**

- pub const MAX_HISTORY: usize = 50;
- pub const DEBOUNCE: Duration = Duration::from_millis(250);
- #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] #[serde(rename_all = "camelCase")] pub struct HistorySnapshot { pub adjustments: Adjustments, pub masks: Vec<MaskInstance>, pub crop_rect: CropRect, pub straighten_angle: f64, pub lens_correction: LensCorrection, pub lens_profile_id: Option<String>, pub manual_lens_override: bool }
- pub trait Clock { fn now(&self) -> Instant; }  // or pass `now: Instant` explicitly (preferred: no trait, deterministic)
- pub struct History { past: VecDeque<HistorySnapshot>, future: VecDeque<HistorySnapshot>, pending: Option<Pending> }  struct Pending { before: HistorySnapshot, deadline: Instant }
- impl History { pub fn new() -> Self; pub fn capture_before(&mut self, before: &HistorySnapshot, now: Instant); /* first-wins, deadline = now + DEBOUNCE */ pub fn tick(&mut self, now: Instant) -> bool; /* commits if now >= deadline; the app calls it each frame; returns true when committed */ pub fn next_deadline(&self) -> Option<Instant>; /* lets egui request_repaint_after */ pub fn flush(&mut self); pub fn cancel_pending(&mut self); pub fn clear(&mut self); /* cancel + empty past/future */ pub fn undo(&mut self, current: HistorySnapshot) -> Option<HistorySnapshot>; /* flush first, returns the target to restore */ pub fn redo(&mut self, current: HistorySnapshot) -> Option<HistorySnapshot>; pub fn can_undo(&self) -> bool; pub fn can_redo(&self) -> bool; pub fn past_len(&self) -> usize; pub fn future_len(&self) -> usize }
- fn push_past(&mut self, s: HistorySnapshot) { while self.past.len() >= MAX_HISTORY { self.past.pop_front(); } self.past.push_back(s); self.future.clear(); }
- Optional generic form: History<S: Clone> so lumen-core tests do not need full EditorState; EditorState implements `fn snapshot(&self) -> HistorySnapshot` and `fn restore(&mut self, s: HistorySnapshot)`.
- Use std::time::Instant (or a u64 ms newtype `Millis` to keep it no_std-friendly and trivially testable); tests drive `now` manually, which replaces vi.useFakeTimers.

**Referenzvektor-Eingaben**

- Event scripts as JSON: [{op:'set',key:'exposure',value:0.1,tMs:0},{op:'set',...,tMs:100},{op:'tick',tMs:400},{op:'undo'}] -> expected past/future lengths + exposure after each step (covers burst coalescing, sliding window: calls at 0,200,400 commit only at 650)
- 60 commits separated by 300 ms -> past.len()==50 and oldest retained value == 10*0.01
- undo mid-burst (no tick) -> flush then undo -> value before burst, future=1
- redo with pending burst -> no-op, future empty
- redo-overflow quirk: 50 commits, undo x50, redo x50 -> past length (documents the cap behaviour)
- Do NOT export via real setTimeout; the exporter should drive the store with vi fake timers (vitest environment) or replicate the script in plain TS

**Nicht nach lumen-core**

- setTimeout/clearTimeout handles (replaced by deadline + tick(now))
- zustand setState/get wiring, module-level singleton _historyDebounce (Rust: field on the EditorState/History owner)

### `frontend/src/editor/store.ts (pure parts)` (646 LOC)

**Exporte**

- export const MAX_STRAIGHTEN_RADIANS = (10 * Math.PI) / 180 // 0.17453292519943295, ±10°
- export type LensSource = "manual" | "auto"
- export type AdjustmentsInput = Partial<Omit<Adjustments, "processVersion">> & { readonly processVersion?: ProcessVersion | null } — preset/marketplace input, version may be missing or null
- export interface EditorState { adjustments; bypass; cropRect; straightenAngle; lensCorrection; lensProfileId: string|null; manualLensOverride; masks; selectedMaskId: string|null; past; future; + actions }
- export const useEditorStore (zustand) — actions: setAdjustment(key, value), resetAll(), applyAdjustments(adj: AdjustmentsInput), setProcessVersion(v: ProcessVersion), setHslChannel(axis, channel, value), resetHsl(), setToneCurvePoint(index, x, y), addToneCurvePoint(x, y): number|null, removeToneCurvePoint(index), resetToneCurve(), setBypass(b), setCropRect(rect), setStraightenAngle(angle), setLensCorrection(next: Partial<LensCorrection>, source: LensSource = 'manual'), setLensProfile(id|null), resetGeometry(), addLinearMask(): string|null, addRadialMask(): string|null, removeMask(id), selectMask(id|null), setLinearMaskPoint(id, 'p1'|'p2', uv), setRadialMaskCenter(id, uv), setRadialMaskRadii(id, rx, ry), setMaskFeather(id, f), setMaskLocalAdjustment(id, key, value), removeSelectedMask(), clearMasks(), applyMasks(masks), applyEditState({adjustments: AdjustmentsInput, masks, cropRect, straightenAngle, lensCorrection, lensProfileId, manualLensOverride}), applyProfileGroups(profile: ImageEditState, enabled: ReadonlySet<string>), resetForNewImage(), undo(), redo(), canUndo(), canRedo()
- export function selectedMask(state: EditorState): MaskInstance | null

**Konstanten**

- MAX_STRAIGHTEN_RADIANS = 10*PI/180 = 0.17453292519943295
- Tone-curve inner-point min gap = 1/255
- Initial state = resetForNewImage state: adjustments=defaultAdjustments() (all 14 scalars at their defaults (all 0), processVersion=2 (CURRENT_PROCESS_VERSION), hsl=null, toneCurve=null), bypass=false, cropRect={x0:0,y0:0,x1:1,y1:1}, straightenAngle=0, lensCorrection={distortion:0,vignette:0,tcaR:0,tcaB:0}, lensProfileId=null, manualLensOverride=false, masks=[], selectedMaskId=null, past=[], future=[]
- From adjustments.ts: TONE_CURVE_MIN_POINTS=2, TONE_CURVE_MAX_POINTS=8, CURRENT_PROCESS_VERSION=2, LEGACY_PROCESS_VERSION=1; identity eps 1e-4 (isToneCurveIdentity, isHslNeutral)
- From mask.ts: MAX_LINEAR_MASKS=4, MAX_RADIAL_MASKS=4
- clampCropRect minSize default 0.05

**Semantik (muss erhalten bleiben)**

- normalizeProcessVersion(v: unknown): 2 if v === 2 (strict, so the number 2 only), else 1. Missing, null, "2" and 3 all become 1. Meaning: an edit state without a version is PV1.
- explicitProcessVersion(v: unknown): ProcessVersion|undefined. It returns v if v===1 || v===2, else undefined. Meaning: a preset without a version leaves the image version alone.
- clampAdjustment(key, v): NaN -> def.default (0 for every key), else clamp to [min,max]. Ranges: exposure [-5,5]; contrast, highlights, shadows, whites, blacks, temperature, tint, vibrance, saturation and localContrast [-1,1]; sharpness, noiseReduction and highlightRecovery [0,1]. +/-Infinity is clamped to the bounds (it is not NaN).
- setAdjustment(key,v): adjustments[key]=clampAdjustment(key,v).
- resetAll: adjustments=defaultAdjustments(). That also resets processVersion to 2 and hsl/toneCurve to null (masks and geometry are not touched).
- applyAdjustments(incoming): it starts from defaultAdjustments() (full overwrite, not a merge with current). Every own key except hsl/toneCurve/processVersion is clamped with clampAdjustment. Unknown keys go through getAdjustment, which throws 'Unbekanntes Adjustment: <key>'. processVersion = explicitProcessVersion(incoming.processVersion) ?? state.adjustments.processVersion. hsl and toneCurve are taken only if the key is present ('in'): incoming.hsl ?? null. If absent they stay at the defaults (null). Whole-object replacement, no deep merge.
- setProcessVersion(v): if equal to current, return without snapshot; else set (sliders untouched).
- setHslChannel(axis,ch,v): v = clamp(NaN?0:v, -1, 1). base = hsl ?? defaultHslAdjustments() (24 zeros). The result is null if isHslNeutral (every |value| <= 1e-4), else the new object.
- setToneCurvePoint(i,x,y): curve = toneCurve ?? default [(0,0),(1,1)]. If i<0 or i>last the state is unchanged (the snapshot is still taken). x and y are clamped to [0,1] with NaN->0. Index 0 forces x=0, index last forces x=1. Inner points: x = max(prev.x+1/255, min(next.x-1/255, x)). The max is applied outermost, so when the neighbours are closer than 2/255 the result is prev.x+1/255. The result is null if isToneCurveIdentity (exactly 2 points within 1e-4 of (0,0),(1,1)).
- addToneCurvePoint(x,y): curve = toneCurve ?? default. If length >= 8 it returns null with no snapshot. x and y are clamped to [0,1] (NO NaN handling here: NaN survives, `cx < p.x` is false, so it lands before the last point). The point is inserted before the first p with cx < p.x (strict), so cx equal to an existing x goes after it. If nothing matched it is inserted at max(0, len-1), just before the endpoint. Ties and duplicate x values are allowed. It returns the insert index. The result is NOT identity-normalised (always an object).
- removeToneCurvePoint(i): no-op (no snapshot) if toneCurve === null, length <= 2, i===0 or i===last. It does not check i out of range (filter then removes nothing, but the snapshot is taken). The result is null if identity.
- setCropRect(r): clampCropRect(r): non-finite -> fallbacks (x0,y0->0; x1,y1->1); x0=max(0,min(x0,1-0.05)), y0 likewise; x1=max(x0+0.05,min(x1,1)), y1 likewise.
- setStraightenAngle(a): clamp to [-MAX,MAX] with Math.max/Math.min. NaN propagates as NaN (Math.min(MAX,NaN)=NaN)! Rust f64::clamp also returns NaN, so the behaviour matches. applyEditState and applyProfileGroups use the same unguarded clamp.
- setLensCorrection(partial, source='manual'): clampLens({...current,...partial}). Each field: non-finite -> 0, else clamp [-1,1]. manualLensOverride = true if source==='manual', else unchanged.
- setLensProfile(id): sets lensProfileId and manualLensOverride=false.
- resetGeometry: crop, straighten, lens, lensProfileId=null, manualLensOverride=false (masks and adjustments untouched).
- addLinearMask/addRadialMask: if countByType >= 4 it returns null (no snapshot); else it appends {id:newMaskId(), type, mask:default*Mask(), localAdj:defaultLocalAdjustments()}, selects the new mask and returns its id. Rust needs an injected id generator for deterministic tests.
- removeMask(id): filter; selectedMaskId=null only if it was id. The snapshot is taken even when id is unknown.
- selectMask(null) clears the selection. An unknown id leaves the state unchanged. No history.
- setLinearMaskPoint / setRadialMaskCenter / setRadialMaskRadii only affect a mask of the matching type and id (a type mismatch is silently ignored). They apply clampUv / clampRadius (rx and ry separately). setMaskFeather works for both types with clampFeather. setMaskLocalAdjustment uses clampLocalAdjustment(key,v).
- removeSelectedMask: no-op (no snapshot) if selectedMaskId===null.
- clearMasks: masks=[], selection=null.
- applyMasks(incoming): keeps input order and takes the first 4 linear and the first 4 radial masks; the rest are dropped silently. selection=null. One snapshot. Masks are NOT clamped.
- applyEditState(s): cancels pending history (no push). adjustments = {...defaultAdjustments(), ...s.adjustments, processVersion: normalizeProcessVersion(s.adjustments.processVersion)}. Spread with NO per-key clamping and NO hsl/toneCurve normalisation. A present key with value undefined overwrites the default with undefined. masks are used as given (not capped). cropRect = clampCropRect, straighten = clamp, lensCorrection = clampLens. lensProfileId and manualLensOverride are copied. past=[], future=[], selection=null. bypass is untouched.
- resetForNewImage: cancels pending history, then sets the full initial state listed in constants (bypass=false too).
- applyProfileGroups(profile, enabled): one snapshot. base = {adjustments: state.adjustments, masks: masksToWire(state.masks), crop: state.cropRect, straightenAngle, lensCorrection, lensProfileId, manualLensOverride}; merged = mergeGroups(base, profile, enabled). Then adjustments={...merged.adjustments, processVersion: normalizeProcessVersion(...)}, masks=wireToMasks(merged.masks) (not capped), selection=null, cropRect=clampCropRect(merged.crop ?? defaultCropRect()), straighten=clamp, lensCorrection=clampLens(merged.lensCorrection ?? default), lensProfileId and manualLensOverride copied. Adjustment scalars taken from the profile are NOT clamped (only the backend Pydantic validates ranges).
- selectedMask(state): null if no selection or the id is not found.

**Abhängigkeiten**

- adjustments.ts (clampAdjustment, defaultAdjustments, defaultHslAdjustments, defaultToneCurve, isHslNeutral, isToneCurveIdentity, explicitProcessVersion, normalizeProcessVersion)
- history.ts
- lens.ts (clampLens, defaultLensCorrection)
- mask.ts (clampUv, clampRadius, clampFeather, clampLocalAdjustment, default*Mask, defaultLocalAdjustments, newMaskId)
- transform.ts (clampCropRect, defaultCropRect)
- maskSerializer.ts (masksToWire, wireToMasks)
- profileGroups.ts (mergeGroups)

**Tests**

- frontend/tests/store.test.ts: 41 it-cases (useEditorStore 27 + Multi-Mask 14), among them clamp of setAdjustment, applyAdjustments full overwrite + clamp + hsl whole replace + hsl=null, setHslChannel create/clamp/neutral->null, tone curve set/add/remove/reset, crop clamp, straighten ±MAX, lens partial/clamp/source auto vs manual, setLensProfile resets override, resetGeometry, mask caps 4/4, removeMask selection, selectMask unknown id, UV/radius/feather/localAdj clamps, removeSelectedMask, clearMasks, unique mask ids, applyMasks caps, applyEditState sets full state + clears history (C1)
- frontend/tests/core-store-reset.test.ts: 2 cases (see history)
- frontend/tests/profile-groups.test.ts 'store.applyProfileGroups' block: 4 cases (one undo step, null crop -> identity, null lens -> identity, out-of-range geometry is clamped)

**Rust-API (Vorschlag)**

- pub const MAX_STRAIGHTEN_RADIANS: f64 = 10.0 * std::f64::consts::PI / 180.0;
- pub enum LensSource { Manual, Auto }
- #[derive(Default, Deserialize)] #[serde(rename_all = "camelCase")] pub struct AdjustmentsInput { pub exposure: Option<f64>, /* ...all 14 scalars Option<f64> */ #[serde(default, deserialize_with = "double_option")] pub hsl: Option<Option<HslAdjustments>>, #[serde(default, deserialize_with = "double_option")] pub tone_curve: Option<Option<ToneCurve>>, pub process_version: Option<u8> /* raw, validated by explicit_process_version */ }  // Option<Option<_>> keeps the difference between an absent key and null
- pub fn normalize_process_version(v: Option<ProcessVersion>) -> ProcessVersion  // Some(V2) -> V2 else V1
- pub fn explicit_process_version(v: Option<u8>) -> Option<ProcessVersion>  // 1|2 -> Some
- #[derive(Clone, Copy, PartialEq, Eq, Serialize_repr, Deserialize_repr)] #[repr(u8)] pub enum ProcessVersion { V1 = 1, V2 = 2 }
- pub struct EditorState { pub adjustments: Adjustments, pub bypass: bool, pub crop_rect: CropRect, pub straighten_angle: f64, pub lens_correction: LensCorrection, pub lens_profile_id: Option<String>, pub manual_lens_override: bool, pub masks: Vec<MaskInstance>, pub selected_mask_id: Option<MaskId>, pub history: History }
- impl EditorState { pub fn new() -> Self /* == reset_for_new_image */; pub fn snapshot(&self) -> HistorySnapshot; fn restore(&mut self, s: HistorySnapshot); pub fn set_adjustment(&mut self, key: AdjustmentKey, v: f64, now: Instant); pub fn reset_all(&mut self, now: Instant); pub fn apply_adjustments(&mut self, inc: &AdjustmentsInput, now: Instant); pub fn set_process_version(&mut self, v: ProcessVersion, now: Instant); pub fn set_hsl_channel(&mut self, axis: HslAxis, ch: HslChannel, v: f64, now: Instant); pub fn reset_hsl(&mut self, now: Instant); pub fn set_tone_curve_point(&mut self, i: usize, x: f64, y: f64, now: Instant); pub fn add_tone_curve_point(&mut self, x: f64, y: f64, now: Instant) -> Option<usize>; pub fn remove_tone_curve_point(&mut self, i: usize, now: Instant); pub fn reset_tone_curve(&mut self, now: Instant); pub fn set_bypass(&mut self, b: bool); pub fn set_crop_rect(&mut self, r: CropRect, now: Instant); pub fn set_straighten_angle(&mut self, a: f64, now: Instant); pub fn set_lens_correction(&mut self, p: LensCorrectionPatch, src: LensSource, now: Instant); pub fn set_lens_profile(&mut self, id: Option<String>, now: Instant); pub fn reset_geometry(&mut self, now: Instant); pub fn add_linear_mask(&mut self, ids: &mut impl MaskIdGen, now: Instant) -> Option<MaskId>; pub fn add_radial_mask(&mut self, ids: &mut impl MaskIdGen, now: Instant) -> Option<MaskId>; pub fn remove_mask(&mut self, id: &MaskId, now: Instant); pub fn select_mask(&mut self, id: Option<&MaskId>); pub fn set_linear_mask_point(&mut self, id: &MaskId, which: LinearEnd, uv: PointUv, now: Instant); pub fn set_radial_mask_center(..); pub fn set_radial_mask_radii(..); pub fn set_mask_feather(..); pub fn set_mask_local_adjustment(&mut self, id: &MaskId, key: LocalAdjKey, v: f64, now: Instant); pub fn remove_selected_mask(&mut self, now: Instant); pub fn clear_masks(&mut self, now: Instant); pub fn apply_masks(&mut self, m: Vec<MaskInstance>, now: Instant); pub fn apply_edit_state(&mut self, s: EditStateInput); pub fn apply_profile_groups(&mut self, profile: &ImageEditState, enabled: &GroupSet, now: Instant); pub fn reset_for_new_image(&mut self); pub fn undo(&mut self) -> bool; pub fn redo(&mut self) -> bool; pub fn tick(&mut self, now: Instant); pub fn selected_mask(&self) -> Option<&MaskInstance> }
- Alternative: a Command enum + `fn apply(&mut self, cmd: EditCommand, now: Instant) -> Outcome`. It suits reference vectors (a script of commands) and the egui reducer pattern.

**Referenzvektor-Eingaben**

- applyAdjustments: {exposure: 9, contrast: NaN-equivalent (JSON can't carry NaN: export as string sentinel or skip), processVersion: null|1|2|absent|3} x current PV {1,2}
- setToneCurvePoint sequences, incl. neighbours closer than 2/255, endpoint indices, out-of-range index
- addToneCurvePoint: x tie with existing point, x>all inner, 8-point cap
- setHslChannel to +/-2 and back to 0 -> null
- clampCropRect: {x0:-1,y0:-1,x1:2,y1:2}, inverted rect {x0:0.9,x1:0.1}, tiny rect
- clampLens with 9/-9; straighten 3.0 / -3.0
- applyMasks with 6 linear + 6 radial interleaved -> kept order
- applyEditState with adjustments {} / {processVersion:2} / {processVersion:null}
- applyProfileGroups fixtures shared with profileGroups vectors

**Nicht nach lumen-core**

- zustand create/get/set, React hook useEditorStore
- module-level _historyDebounce singleton and setTimeout
- newMaskId() randomness (inject generator)
- canUndo/canRedo as closures (plain methods)

### `frontend/src/editor/profileGroups.ts` (75 LOC)

**Exporte**

- export interface EditGroup { readonly key: string; readonly label: string; readonly fields: ReadonlyArray<string>; readonly defaultEnabled: boolean }
- export const GROUPS = groupsData as ReadonlyArray<EditGroup> — imported from ../../../backend/schemas/edit-groups.json (Vite build-time)
- export function defaultEnabledGroups(): Set<string> — keys with defaultEnabled=true
- export function mergeGroups(base: ImageEditState, profile: ImageEditState, enabled: ReadonlySet<string>): ImageEditState — non-destructive merge of the enabled groups' fields from profile into base

**Konstanten**

- TOPLEVEL_GEOMETRY = {crop, straightenAngle, lensCorrection, lensProfileId, manualLensOverride} (module-private Set)

**Semantik (muss erhalten bleiben)**

- The result starts from base: adjustments are shallow-copied ({...base.adjustments}); masks, crop, lensCorrection and the other top-level fields are copied by reference.
- It iterates GROUPS in JSON order and skips groups not in enabled. Unknown keys in enabled are silently ignored (no error, unlike the backend BatchApplyIn validator).
- field 'masks' -> next.masks = profile.masks (replace, no cap, no merge).
- Top-level geometry field -> next[field] = profile[field], copied verbatim, including null (a null crop/lens in the profile stays null here; the store then maps null to the identity default and clamps).
- 'processVersion' -> v = explicitProcessVersion(profile.adjustments.processVersion); it is set only if v is 1 or 2. Otherwise the base version stays.
- Any other field (14 scalars, hsl, toneCurve) -> adjustments[field] = profile.adjustments[field], copied verbatim with NO clamping. If the profile lacks the key, the value becomes undefined (JSON.stringify drops it). Python sets None in this case. Divergence, see risks.
- Group order does not matter for the result because the field sets are disjoint (the test asserts each field appears exactly once).
- defaultEnabledGroups = {tone,color,hsl,curve,detail,masks}; crop and lens are off.

**Abhängigkeiten**

- backend/schemas/edit-groups.json
- adjustments.ts explicitProcessVersion
- api/client.ts ImageEditState (adjustments, masks: PresetMask[], crop: CropRectWire|null, straightenAngle, lensCorrection: LensCorrectionWire|null, lensProfileId, manualLensOverride)

**Tests**

- frontend/tests/profile-groups.test.ts: 8 cases in total. profileGroups block 4: (1) each field belongs to exactly one group; the union equals Object.keys(defaultAdjustments()) (14 scalars + processVersion + hsl + toneCurve = 17) + the 6 top-level fields = 23 fields; (2) defaultEnabledGroups has tone but not crop or lens; (3) tone enabled: contrast taken from the profile, temperature kept from base; (4) crop group pulls crop + straightenAngle. Store block 4 (see store.ts)
- backend/tests/test_profile_groups.py: 9 tests (cover-all-fields-once, known keys, enabled overwrites only its fields, disabled keeps base, geometry group from preset_geometry, masks group on/off, lens group, BatchApplyIn rejects unknown group, preset geometry defaults)
- backend/tests/test_process_version.py: 5 merge_edit_state processVersion cases (explicit preset version taken with tone; without tone the image version stays; null keeps it; missing key keeps it; old image without key + preset without version -> key absent, validates to 1)

**Rust-API (Vorschlag)**

- static EDIT_GROUPS_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../schemas/edit-groups.json"));
- #[derive(Deserialize, Debug, Clone)] #[serde(rename_all = "camelCase", deny_unknown_fields)] pub struct EditGroup { pub key: GroupKey, pub label: String, pub fields: Vec<EditField>, pub default_enabled: bool }
- #[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Hash, Debug)] #[serde(rename_all = "camelCase")] pub enum GroupKey { Tone, Color, Hsl, Curve, Detail, Masks, Crop, Lens }  // an unknown key in the JSON fails the build-time test
- #[derive(Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)] #[serde(rename_all = "camelCase")] pub enum EditField { Exposure, Contrast, Highlights, Shadows, Whites, Blacks, HighlightRecovery, ProcessVersion, Temperature, Tint, Vibrance, Saturation, Hsl, ToneCurve, Sharpness, NoiseReduction, LocalContrast, Masks, Crop, StraightenAngle, LensCorrection, LensProfileId, ManualLensOverride }
- pub fn groups() -> &'static [EditGroup]  // std::sync::LazyLock parse, panic with a clear message (the build test guarantees validity)
- pub type GroupSet = std::collections::BTreeSet<GroupKey>;  // or a bitflags u8
- pub fn default_enabled_groups() -> GroupSet
- pub fn merge_groups(base: &ImageEditState, profile: &ImageEditState, enabled: &GroupSet) -> ImageEditState
- Typed Adjustments make the 'missing key -> undefined' case impossible on the Rust side. If presets can lack scalars, ImageEditState::adjustments must be a typed struct whose missing fields deserialize to the default 0. Decide this explicitly.

**Referenzvektor-Eingaben**

- edit-groups.json itself (assert parsed == TS GROUPS)
- mergeGroups matrix: base (temperature 0.7, crop {0.2..0.8}, lens {0.3,...}, masks [1 linear], PV1) x profile (contrast 0.5, temperature -0.5, crop {0.1..0.9}, straighten 0.05, lens {9,-9,9,-9}, lensProfileId 'x', manual true, masks [2 radial], PV in {absent,null,1,2}) x enabled in {each single group, all, default, empty, {'bogus'}}
- profile with crop:null / lensCorrection:null and crop|lens enabled (null passes through)

**Nicht nach lumen-core**

- Vite JSON import mechanics
- StepCheckboxes/BatchApplyModal/PresetDialog UI consumers

### `frontend/src/editor/profileYaml.ts` (72 LOC)

**Exporte**

- const PROFILE_VERSION = 1 (module-private)
- export interface ProfileFile { name: string; adjustments: Adjustments; masks: PresetMask[]; geometry?: PresetGeometryWire | null }
- export function serializeProfileYaml(p: ProfileFile): string — yaml.stringify({lumenProfile:1, name, adjustments, masks, geometry: p.geometry ?? null}) with keys in this order
- export function parseProfileYaml(text: string): ProfileFile — shape check plus friendly German errors; full validation is left to the backend POST /presets (Pydantic)

**Konstanten**

- PROFILE_VERSION = 1
- Error strings (user-visible, real umlauts, keep byte-exact): 'Ungültige YAML-Datei.' | 'Profil-Datei ist leer oder kein Objekt.' | `Nicht unterstützte Profil-Version (erwartet 1).` | 'Profil-Datei hat keinen gültigen Namen.' | 'Profil-Datei hat keine Anpassungen.' | 'Profil-Datei hat eine ungültige Prozessversion (1 oder 2 erwartet).' | 'Profil-Datei hat ungültige Masken (Liste erwartet).'
- yaml npm ^2.9.1 parse() defaults: maxAliasCount 100 (alias bomb -> throws -> mapped to 'Ungültige YAML-Datei.'), YAML 1.2 core schema

**Semantik (muss erhalten bleiben)**

- Check order (the first failing check wins): (1) any parse exception -> 'Ungültige YAML-Datei.'; (2) root is not an object or is null (scalar, empty doc -> null) -> 'leer oder kein Objekt'. NOTE: an array root passes typeof==='object', then fails at (3) because arr.lumenProfile is undefined; (3) obj.lumenProfile !== 1 (strict: 1.0 parses to the number 1 and is accepted, the string '1' is rejected) -> version error; (4) name is not a string or name.trim()==='' -> name error (the returned name is NOT trimmed); (5) adjustments is not a non-null, non-array object -> 'keine Anpassungen'; (6) adjustments.processVersion other than undefined/null/1/2 -> PV error; (7) masks other than undefined/null/array -> masks error.
- Return value: name as is; adjustments cast without validating keys or ranges (an empty {} is accepted; unknown keys pass through to the backend); masks = the array if it is one, else [] (null or missing -> []), elements NOT validated; geometry = obj.geometry ?? null, not validated (any shape passes).
- Unknown top-level keys (for example the 'a','b','c' alias keys) are ignored silently.
- __proto__ as a key must become a plain own key, with no prototype pollution. This is irrelevant in Rust, but a serde_json::Map/typed struct must not choke on it: with a typed Adjustments + deny_unknown_fields it would now be an error, so behaviour diverges (see risks).
- serialize: always writes geometry (null when absent) and lumenProfile first. adjustments carries processVersion, hsl:null and toneCurve:null as given. The output byte layout is the yaml lib's (2-space indent, block style). Rust output will differ in formatting; only round-trip semantic equality is a contract.

**Abhängigkeiten**

- yaml (npm)
- api/client.ts Adjustments, PresetMask, PresetGeometryWire {crop: CropRectWire|null, straightenAngle, lensCorrection: LensCorrectionWire|null, lensProfileId: string|null, manualLensOverride: boolean}

**Tests**

- frontend/tests/profile-yaml.test.ts: 10 cases: (1) round trip keeps name, contrast 0.3 and geometry.crop; (2) lumenProfile 99 rejected; (3) missing name rejected; (4) 'a: [1, 2' -> throws 'Ungültige YAML-Datei.'; (5) root '42' and '- lumenProfile: 1' rejected; (6) adjustments: [] rejected; (7) masks: x -> throws matching 'Masken'; (8) missing masks -> []; (9) alias bomb 9^5 -> throws 'Ungültige YAML-Datei.' (does not hang); (10) __proto__ under adjustments does not pollute and the prototype is Object.prototype

**Rust-API (Vorschlag)**

- pub const PROFILE_VERSION: u32 = 1;
- #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] #[serde(rename_all = "camelCase")] pub struct ProfileFile { pub name: String, pub adjustments: AdjustmentsInput /* or serde_json::Value to mirror the TS cast */, #[serde(default)] pub masks: Vec<PresetMask>, #[serde(default)] pub geometry: Option<PresetGeometry> }
- #[derive(Debug, thiserror::Error, PartialEq, Eq)] pub enum ProfileYamlError { #[error("Ungültige YAML-Datei.")] InvalidYaml, #[error("Profil-Datei ist leer oder kein Objekt.")] NotAnObject, #[error("Nicht unterstützte Profil-Version (erwartet 1).")] UnsupportedVersion, #[error("Profil-Datei hat keinen gültigen Namen.")] InvalidName, #[error("Profil-Datei hat keine Anpassungen.")] MissingAdjustments, #[error("Profil-Datei hat eine ungültige Prozessversion (1 oder 2 erwartet).")] InvalidProcessVersion, #[error("Profil-Datei hat ungültige Masken (Liste erwartet).")] InvalidMasks }
- pub fn serialize_profile_yaml(p: &ProfileFile) -> String  // struct with lumen_profile first to keep key order
- pub fn parse_profile_yaml(text: &str) -> Result<ProfileFile, ProfileYamlError>  // two-step: parse to a generic Value (yaml crate), do the ordered checks on the Value, then serde-convert; this keeps the TS check order and messages
- Implementation note: parse into serde_json::Value through the YAML lib, so YAML-specific numeric and tag quirks do not leak; reject non-finite floats (.nan/.inf) early because serde_json cannot hold them

**Referenzvektor-Eingaben**

- All 10 test inputs as {input, expect: ok-json | error-variant}
- Edge inputs: empty string, '~', 'lumenProfile: 1.0', "lumenProfile: '1'", 'name: "  "', 'processVersion: 3' / 'processVersion: "2"', 'masks: ~', 'geometry: 5', a YAML 1.1 bool 'yes' as manualLensOverride (yaml npm with YAML 1.2 keeps the string 'yes')
- Round-trip corpus: serialize in TS -> parse in Rust and serialize in Rust -> parse in TS (export the TS-serialized text as fixtures)

**Nicht nach lumen-core**

- File picker / download (Blob, anchor) in PresetDialog
- POST /presets call after import

### `backend/schemas/edit-groups.json` (26 LOC)

**Exporte**

- JSON array of 8 EditGroup objects {key,label,fields,defaultEnabled} (key order in objects: key,label,fields,defaultEnabled)

**Konstanten**

- tone 'Belichtung & Ton' [exposure,contrast,highlights,shadows,whites,blacks,highlightRecovery,processVersion] default true
- color 'Farbe & Weißabgleich' [temperature,tint,vibrance,saturation] true
- hsl 'HSL-Mischer' [hsl] true
- curve 'Tonkurve' [toneCurve] true
- detail 'Detail (Schärfe/Rauschen/Klarheit)' [sharpness,noiseReduction,localContrast] true
- masks 'Masken' [masks] true
- crop 'Crop & Geometrie' [crop,straightenAngle] false
- lens 'Objektivkorrektur' [lensCorrection,lensProfileId,manualLensOverride] false

**Semantik (muss erhalten bleiben)**

- Group order is the UI order of StepCheckboxes and the iteration order of both merge implementations.
- Labels are UI strings with real umlauts (UTF-8, read with encoding='utf-8' in Python).
- 23 distinct fields, disjoint across groups.
- IMPORTERS (all must change if it moves to repo-root schemas/): (1) backend/app/profile_groups.py:11 `_GROUPS_PATH = Path(__file__).resolve().parents[1] / 'schemas' / 'edit-groups.json'` (runtime read; raises RuntimeError on missing or invalid JSON at import); docstring line 1; (2) frontend/src/editor/profileGroups.ts:10 `import groupsData from '../../../backend/schemas/edit-groups.json'` (comment lines 3-5); (3) frontend/Dockerfile:18-21 `COPY backend/schemas/edit-groups.json /app/backend/schemas/edit-groups.json` (context '..' = repo root, deployment/docker-compose.prod.yml:260-261); (4) /.dockerignore:15-20 `backend/schemas/*` + `!backend/schemas/edit-groups.json` (+ comment), and `desktop` is excluded there too; (5) backend image build context is `../backend` (docker-compose.prod.yml:202) with `COPY . .` (backend/Dockerfile:19), so a file at repo-root schemas/ is NOT in the backend image; (6) transitive Python importers: backend/app/schemas.py:22 (KNOWN_GROUP_KEYS for BatchApplyIn validation, line 378) and backend/app/routers/presets.py:17 (merge_edit_state); (7) docs: CLAUDE.md lines 96, 98, 208-217; docs/06-roadmap.md:127; spec 2026-11-27 line 161-163; old plan 2026-06-05 (historical, leave as is). No references in ci.sh, Makefiles, vite.config or tsconfig.

**Tests**

- Coverage is through profile-groups.test.ts case 1 and backend test_profile_groups.py::test_groups_cover_all_fields_exactly_once / test_known_group_keys

**Rust-API (Vorschlag)**

- include_str! from <repo>/schemas/edit-groups.json (crate path desktop/crates/lumen-core -> ../../../schemas/)
- #[test] fn edit_groups_cover_every_field_once() — the union equals the EditField variants (strum::EnumIter) and has no duplicates
- #[test] fn edit_groups_match_adjustments_struct() — the field names equal the serde camelCase names of Adjustments + ImageEditState top-level fields (serialize default -> keys)

**Referenzvektor-Eingaben**

- The JSON file itself; no export needed

**Nicht nach lumen-core**

- Python runtime loading

### `backend/app/profile_groups.py` (78 LOC)

**Exporte**

- GROUPS: list[dict[str, Any]] — parsed JSON at import (RuntimeError('edit-groups.json nicht gefunden oder ungueltig: <path>') on FileNotFoundError/JSONDecodeError)
- KNOWN_GROUP_KEYS: set[str] — {g['key']}
- def merge_edit_state(*, base_state: dict, preset_adjustments: dict, preset_masks: list, preset_geometry: dict | None, enabled: list[str]) -> dict — camelCase raw dict; the caller validates it with ImageEditState.model_validate

**Konstanten**

- _TOPLEVEL_GEOMETRY_FIELDS = ('crop','straightenAngle','lensCorrection','lensProfileId','manualLensOverride')
- _DEFAULT_GEOMETRY = {crop: None, straightenAngle: 0.0, lensCorrection: None, lensProfileId: None, manualLensOverride: False}

**Semantik (muss erhalten bleiben)**

- Base defaults: adjustments=dict(base.get('adjustments', {})) (shallow copy); masks=base.get('masks', []); crop/lensCorrection/lensProfileId=.get -> None; straightenAngle default 0.0; manualLensOverride default False.
- geo = preset_geometry or _DEFAULT_GEOMETRY. An EMPTY dict {} is also falsy and gives the defaults (same result).
- Geometry fields read geo.get(field, default). With the crop group enabled and preset_geometry None, crop is reset to None and straighten to 0.0 (identity), which matches the TS store mapping null -> identity.
- processVersion: copied if preset_adjustments.get('processVersion') is not None. Any non-None value is copied (no 1|2 check, unlike TS explicitProcessVersion; Pydantic later rejects others). Otherwise the base value stays, or the key stays absent, which validates to 1.
- Other adjustment fields: state['adjustments'][field] = preset_adjustments.get(field). A missing key writes None (TS writes undefined, which is dropped). For hsl/toneCurve, None means inactive/identity; for scalars, None then fails Pydantic validation.
- Unknown keys in enabled are ignored here, but BatchApplyIn (schemas.py:378) rejects them beforehand.
- Not part of lumen-core (it is the server side). It is listed because the Rust merge must match BOTH implementations on valid inputs: same group iteration, same processVersion rule.

**Abhängigkeiten**

- backend/schemas/edit-groups.json

**Tests**

- backend/tests/test_profile_groups.py: 9 tests (see profileGroups)
- backend/tests/test_process_version.py: 5 merge cases (see profileGroups)

**Rust-API (Vorschlag)**

- No Rust port of the Python module itself. lumen-core::profile_groups::merge_groups is the single Rust merge. Optionally add `pub fn merge_preset(base: &ImageEditState, adj: &AdjustmentsInput, masks: &[PresetMask], geometry: Option<&PresetGeometry>, enabled: &GroupSet) -> ImageEditState`, which mirrors merge_edit_state (geometry None -> _DEFAULT_GEOMETRY) for desktop batch-apply without the server.

**Referenzvektor-Eingaben**

- Cross-implementation vectors: run the same (base, preset, enabled) inputs through the TS mergeGroups and pytest merge_edit_state, and commit only the inputs where both agree (valid presets with all keys present)

**Nicht nach lumen-core**

- File loading via pathlib, RuntimeError on import
- Pydantic validation after the merge (ranges, mask caps): the desktop needs its own validate step, or keeps the TS behaviour (no clamp of profile scalars)

**Risiken**

- The spec claims 'the backend no longer needs edit-groups.json'. That is false: backend/app/profile_groups.py reads it at runtime (merge_edit_state for POST /presets/{id}/apply, KNOWN_GROUP_KEYS for BatchApplyIn). The backend Docker build context is ../backend (COPY . .), so a file moved to repo-root schemas/ is missing from the API image and the import raises RuntimeError at startup. Options: (a) change the backend build context to the repo root and adjust the Dockerfile and .dockerignore; (b) keep backend/schemas/edit-groups.json as the canonical file and include_str! it from lumen-core; (c) a copy plus a byte-equality sync test. This needs a decision before the move. The same applies to adjustments.schema.json (test_schema_sync).
- Moving the file touches 4 build paths at once: profileGroups.ts import, frontend/Dockerfile COPY, root .dockerignore re-include, and the backend path. Only the prod Docker build breaks, because local pnpm build and pytest find the file on disk. Add a CI check (docker build or a path-existence test) when you move it.
- TS mergeGroups and Python merge_edit_state diverge on edge inputs. A missing scalar in the profile gives undefined (TS, key dropped) vs None (Py, explicit null). Python copies any non-None processVersion, while TS only copies 1|2. Python falls back to _DEFAULT_GEOMETRY when geometry is null/{}, while TS copies the profile's top-level fields verbatim (null stays null, the store maps that to identity). Pick the reference vectors only where both agree, and document which semantics Rust follows (recommendation: TS + store post-processing, because that is what the desktop editor replaces).
- Typed serde Adjustments with deny_unknown_fields changes behaviour against parseProfileYaml. TS accepts any keys and empty adjustments ({}) and leaves validation to the backend. The desktop has no backend in the loop, so lumen-core must decide whether to validate strictly (like Pydantic extra=forbid plus ranges) or pass through. Unknown keys in applyAdjustments currently throw 'Unbekanntes Adjustment' in TS.
- YAML crate choice: serde_yaml is unmaintained/archived and serde_yml had soundness issues. Pick a maintained fork (for example serde_norway or serde_yaml_ng) and pin it with =x.y.z. Check that alias-bomb protection exists (repetition limit) and that it follows YAML 1.2 core like yaml npm: 'yes'/'on' must stay strings, and YAML 1.1 libraries would turn them into bools. Output formatting differs from yaml npm, so round-trip semantics is the contract, not bytes.
- JSON reference vectors cannot carry NaN/Infinity, yet several clamps have NaN semantics: clampAdjustment NaN -> default, setHslChannel/setToneCurvePoint NaN -> 0, addToneCurvePoint does NOT guard NaN, straighten clamp propagates NaN, clampLens/clampCropRect treat non-finite as fallback. Encode them as string sentinels in the exporter or cover them with hand-written Rust unit tests.
- History quirks to port or fix deliberately: redo() appends to past without the MAX_HISTORY cap; future is unbounded; snapshots are taken before guards in some setters (an out-of-range index still creates an undo step that changes nothing); the debounce has no max-wait. A clock-injected design (deadline + tick(now)) changes when commits happen relative to the TS timer only if the app forgets to call tick, so undo/redo must keep flushing first.
- Store setters snapshot even on no-op changes, while setProcessVersion/addToneCurvePoint etc. skip. Reference vectors should record past.len after every command to pin this down.
- Mask ids come from newMaskId() (random). Rust needs an injected id generator, and vectors must compare masks while ignoring ids or remapping them.
- applyEditState/applyProfileGroups do NOT clamp adjustment scalars or cap masks; only geometry and lens are clamped. A Rust port that 'helpfully' clamps everything would break the 1:1 claim; if strictness is wanted, do it in a separate validate step.
- export-reference-vectors.ts must drive the zustand store under vitest fake timers (the store module needs vi.useFakeTimers for the debounce); a plain tsx/node script would need its own timer shim. Running it under vitest (a test file that writes the fixtures) is simplest.

## Gruppe `library`

### `frontend/src/library/libraryKeys.ts` (91 LOC)

**Exporte**

- type LibraryKeyAction = {kind:"meta";patch:ImageMetaPatch} | {kind:"loupe"} | {kind:"editor"} | {kind:"compare"} | {kind:"zoom"} | {kind:"help"} — result of a single key
- interface KeyLike { readonly key: string; readonly altKey?: boolean; readonly ctrlKey?: boolean; readonly metaKey?: boolean } — minimal key event
- function libraryKeyAction(event: KeyLike): LibraryKeyAction | null — Lightroom key mapping
- const POPUP_OPEN_ATTR = "data-popup-open" — marker attribute of an open popup
- function isTypingTarget(target: EventTarget | null): boolean — DOM: contentEditable/textarea/select/text-like input
- function isShortcutBlocked(target: EventTarget | null, scope: ParentNode | null): boolean — DOM: typing target OR target inside [data-popup-open] OR scope contains [data-popup-open]

**Konstanten**

- LABEL_KEYS = {"6":"red","7":"yellow","8":"green","9":"blue"} (purple has no key)
- POPUP_OPEN_ATTR = "data-popup-open"
- non-typing input types = ["checkbox","radio","button","submit","reset","range"]
- shortcutPrefs STORAGE_KEY = "lumen.shortcuts.singleKey" ("0" = off, default on)

**Semantik (muss erhalten bleiben)**

- Order in libraryKeyAction: (1) any of alt/ctrl/meta -> null (shiftKey is NOT inspected, so '?' and 'X' work with shift); (2) key.length===1 && '0'<=key<='5' -> meta {rating: Number(key)}; (3) LABEL_KEYS[key] exact (no case folding needed) -> meta {colorLabel}; (4) switch on key.toLowerCase(): p->flag pick, x->flag reject, u->flag none, 'enter'->loupe, e->editor, c->compare, z->zoom, '?'->help; else null.
- Patches are single-field: rating only, colorLabel only, or flag only. Keys never produce colorLabel:null (no 'remove label' key) and never purple.
- 'Enter' matched case-insensitively ('enter','ENTER' also map). 'Tab','q' -> null. Uppercase 'X','Z','P' map like lowercase. Rust: eq_ignore_ascii_case is equivalent (no non-ASCII key lowercases to these ASCII letters).
- isTypingTarget: contentEditable true -> true; textarea/select -> true; input -> true unless type in non-typing list; buttons/others -> false. DOM-only, the Rust UI computes an equivalent bool (egui text edit has focus / popup open).
- isShortcutBlocked also blocks when the open popup is anywhere inside `scope` (Library passes `document`, Loupe passes its root), not only an ancestor of the target.
- DISPATCH (to be the pure reducer) -- Grid tile (LibraryGrid + Library.onImageKey), in this order: a) event.target !== currentTarget (key originated on a child button/checkbox) -> ignore, native behaviour; b) alt/ctrl/meta -> ignore; c) isGridKey(key) -> preventDefault + focus(nextGridIndex(index,key,count,columns)) -- runs even with single-key shortcuts OFF and even when a popup is open (no isShortcutBlocked here); d) key ' ' -> preventDefault + toggleSelect(image); e) onImageKey: !singleKeyEnabled -> unhandled; isShortcutBlocked(target, document) -> unhandled; action meta -> changeMeta([focusedImage.id], patch) (ONLY the focused image, not the selection; announce announcePatch(patch, 1)); loupe -> openLoupe(id, fromKey=true); editor -> openInEditor(id); compare -> if exactly 2 selected images (in display order) open compare else announce 'Zum Vergleichen genau zwei Bilder auswählen' (handled either way); help -> open cheatsheet; zoom -> unhandled (Z on tile does nothing, no preventDefault).
- List row (LibraryList): same as grid but step c) only for ArrowUp/ArrowDown/Home/End with columns=1; ArrowLeft/ArrowRight fall through to onImageKey where libraryKeyAction returns null -> unhandled.
- Loupe (Loupe.onKeyDown): a) alt/ctrl/meta -> ignore; b) isShortcutBlocked(target, loupeRoot) -> ignore (this DOES block arrows when a popup is open); c) ArrowLeft/ArrowRight -> preventDefault + goTo(index-1 / index+1) regardless of single-key setting; d) !singleKeyEnabled -> ignore; e) meta -> onMetaChange(id, patch) then if autoAdvance && next exists -> goTo(index+1, prefix=announcePatch(patch)); editor -> open editor; zoom -> toggleZoom; loupe/compare/help -> ignored (no preventDefault).
- goTo(target, prefix?): no-op if images[target] missing or target===index; else setCurrent, zoom reset to null, announce `${file}, Bild ${target+1} von ${count}` or `${prefix} – weiter: ${where}` (U+2013 en dash, spaces around). Note: when auto-advance does not happen (last image), the meta announcement comes only from the parent's changeMeta.
- toggleZoom: zoomed -> unzoom, announce 'Eingepasst'; not zoomed and canZoom (previewSrc !== null) -> zoom to CENTER_ANCHOR, announce 'Zoom 1:1'; not zoomed and !canZoom -> nothing. setZoomed is a no-op if zoomed-state does not change (no announcement).
- Escape in loupe (Modal onEscape, capture phase): zoomed -> unzoom (announce 'Eingepasst'), dialog stays open; else close loupe (focus back to tile/row/loupe button). Escape is not a single-key shortcut (works with setting off).
- Auto-advance default false (viewPrefs). Single-key shortcuts default true.

**Abhängigkeiten**

- frontend/src/api/client.ts (ColorLabel, ImageMetaPatch)
- call sites: pages/Library.tsx:onImageKey (L250-275), library/LibraryGrid.tsx:onKeyDown (L81-97), library/LibraryList.tsx:onKeyDown (L74-90), library/Loupe.tsx:onKeyDown (L134-157) + onEscape (L204-208), editor/shortcutPrefs.ts

**Tests**

- frontend/tests/h2c-loupe-compare.test.tsx: 25 cases; pure: 'bildet die Lightroom-Tasten ab' (13 key mappings incl. 'X' uppercase and 'Enter'), 'ignoriert Modifier und unbekannte Tasten' (ctrl+4, meta+p, alt+c, 'q', 'Tab' -> null), 'Eingabefelder und offene Menues sperren Kuerzel' (DOM), component: loupe paging, auto-advance, Esc focus return, popup-open blocks digits, single-key off, compare button only with 2 selected, 'C auf der Kachel vergleicht oder sagt an, was fehlt', '?' opens cheatsheet
- frontend/tests/h2d-loupe-zoom.test.tsx: 15 cases; pure: 'Z ist eine Bibliothek-Taste' (z, Z -> zoom; ctrl+z -> null); component: Esc leaves zoom first, arrows reset zoom, no preview -> no zoom, single-key off -> Z inert, 'Z auf der Kachel tut nichts'
- frontend/tests/h2d-list-keys.test.tsx: 7 component cases (roving tabindex, Up/Down/Home/End, digits/labels/P/X/U/E on focused row, Space toggles + C compares, Enter opens loupe, keys inside row buttons ignored, single-key off keeps arrows)
- frontend/tests/h2b-library-grid.test.tsx (grid key parts: roving tabindex, 'Pfeiltasten in Buttons der Kachel bewegen den Fokus nicht', Space toggles)

**Rust-API (Vorschlag)**

- #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct KeyInput<'a> { pub key: &'a str /* DOM KeyboardEvent.key spelling: "Enter", "ArrowLeft", " ", "6" */, pub alt: bool, pub ctrl: bool, pub meta: bool }
- #[derive(Clone, Debug, PartialEq, Eq)] pub enum LibraryKeyAction { Meta(ImageMetaPatch), Loupe, Editor, Compare, Zoom, Help }
- pub fn library_key_action(ev: &KeyInput) -> Option<LibraryKeyAction>
- pub const LABEL_KEYS: [(char, ColorLabel); 4] = [('6', Red), ('7', Yellow), ('8', Green), ('9', Blue)];
- pub enum Surface { Grid { index: usize, count: usize, columns: usize }, List { index: usize, count: usize }, Loupe { index: usize, count: usize, zoomed: bool, can_zoom: bool, auto_advance: bool } }
- pub struct KeyContext { pub surface: Surface, pub from_child_widget: bool /* target != currentTarget */, pub blocked: bool /* typing target or popup open in scope; computed by UI */, pub single_key_enabled: bool, pub selected_count: usize }
- #[derive(Clone, Debug, PartialEq)] pub enum LibraryEffect { Focus(usize), ToggleSelect(usize), PatchMeta { index: usize, patch: ImageMetaPatch }, OpenLoupe { index: usize, from_key: bool }, OpenEditor(usize), OpenCompare, OpenHelp, GoTo { index: usize, announce_prefix: Option<String> }, ToggleZoom /* or SetZoom(Option<ZoomAnchor>) */, Announce(String), CloseLoupe }
- pub struct KeyOutcome { pub handled: bool /* = preventDefault */, pub effects: Vec<LibraryEffect> }
- pub fn reduce_library_key(ev: &KeyInput, ctx: &KeyContext) -> KeyOutcome — pure dispatcher reproducing the Grid/List/Loupe order above
- pub fn reduce_escape(surface: &Surface) -> KeyOutcome — loupe: zoomed -> SetZoom(None)+Announce("Eingepasst"), else CloseLoupe
- pub fn loupe_position_text(index: usize, count: usize) -> String — "Bild {i+1} von {n}" helper for GoTo announcements (file name joined by the app)

**Referenzvektor-Eingaben**

- all ASCII printable single chars + ["Enter","enter","ENTER","Tab","Escape","ArrowLeft"," ","Shift"] each with modifier combos {none, alt, ctrl, meta} -> libraryKeyAction result (JSON, null for none)
- Reducer cases hand-transcribed from h2b/h2c/h2d component tests (no pure TS oracle exists for the composed dispatch): grid 7 tiles/3 cols, list, loupe at first/middle/last index with autoAdvance on/off, single-key on/off, blocked on/off, selected_count 0/1/2/3

**Nicht nach lumen-core**

- isTypingTarget / isShortcutBlocked DOM traversal (instanceof HTMLElement, closest, querySelector) -> egui layer computes `blocked`
- POPUP_OPEN_ATTR attribute itself
- preventDefault/focus() calls, columnsOf(listRef) (layout-derived column count)
- shortcutPrefs localStorage persistence

### `frontend/src/library/meta.ts` (129 LOC)

**Exporte**

- const MAX_RATING = 5
- interface ColorLabelDef { key: ColorLabel; name: string; swatch: string }
- const COLOR_LABELS: readonly ColorLabelDef[] — palette order
- function colorLabelDef(key: ColorLabel): ColorLabelDef — throws Error(`Unbekanntes Farblabel: ${key}`) for unknown
- const FLAG_NAMES: Readonly<Record<ImageFlag, string>>
- interface ImageMeta { rating: number; colorLabel: ColorLabel | null; flag: ImageFlag }
- function metaOf(image: Image): ImageMeta — defaults rating 0, colorLabel null, flag "none"
- function ratingText(rating: number): string
- function imageAriaLabel(image: Image): string — "<file>, <ratingText>[, Label <Name>][, <FlagName>]"
- function announcePatch(patch: ImageMetaPatch, count = 1): string — aria-live text
- type GridKey; function isGridKey(key: string): key is GridKey
- function nextGridIndex(current: number, key: GridKey, count: number, columns: number): number — grid arrow navigation

**Konstanten**

- MAX_RATING = 5
- COLOR_LABELS (order = keys 6..9 + purple) = [red "Rot" bg-red-500, yellow "Gelb" bg-yellow-400, green "Grün" bg-emerald-500, blue "Blau" bg-sky-500, purple "Lila" bg-violet-500]
- FLAG_NAMES = { none: "Keine Markierung", pick: "Ausgewählt", reject: "Abgelehnt" }
- GridKey = "ArrowLeft"|"ArrowRight"|"ArrowUp"|"ArrowDown"|"Home"|"End"

**Semantik (muss erhalten bleiben)**

- metaOf: `??` -> undefined AND null both default (rating null -> 0, flag null -> "none", colorLabel undefined -> null).
- ratingText: rating <= 0 -> "Keine Sterne"; rating === 1 -> "1 Stern"; else `${rating} Sterne` (no upper clamp: 7 -> "7 Sterne").
- imageAriaLabel joins with ", ": filename, ratingText, then `Label ${name}` only if colorLabel non-null, then FLAG_NAMES[flag] only if flag !== "none".
- announcePatch part order fixed: rating, colorLabel, flag. rating present (even 0) -> ratingText; colorLabel === null -> "Label entfernt", present -> `Label ${name}`; flag pick -> "Als ausgewählt markiert", reject -> "Als abgelehnt markiert", none -> "Markierung entfernt". Parts joined ", ". count > 1 -> `${count} Bilder: ${text}`. Empty patch -> "" (or "N Bilder: " with count>1). Tri-state: absent vs null distinguished only for colorLabel.
- nextGridIndex: count <= 0 -> -1; cols = max(1, columns); Left/Right = clamp(current∓1, 0, count-1); Up: current-cols >= 0 ? current-cols : current (UNCLAMPED current returned); Down: current+cols < count ? current+cols : current (unclamped; no jump to last partial row); Home -> 0; End -> count-1. No wrap-around.
- Edge: an out-of-range current (>= count) is returned as-is by Up/Down when no move possible; Left/Right clamp it. Rust with usize keeps that by not clamping in Up/Down.
- Umlauts are real UTF-8 (Grün, Ausgewählt) — user-visible strings.

**Abhängigkeiten**

- frontend/src/api/client.ts (ColorLabel = "red"|"yellow"|"green"|"blue"|"purple", ImageFlag = "none"|"pick"|"reject", Image, ImageMetaPatch {rating?: number; colorLabel?: ColorLabel|null; flag?: ImageFlag})

**Tests**

- frontend/tests/h2b-library-grid.test.tsx: 21 cases; pure 'H2b meta (reine Funktionen)' 3 cases: nextGridIndex 10 asserts (7 tiles 3 cols: 0 R->1, 0 L->0, 6 R->6, 1 D->4, 4 D->4, 5 U->2, 2 U->2, 3 Home->0, 3 End->6, count 0 -> -1); 'Ansagen sind deutsch und mit Umlauten' (ratingText 0/1, announcePatch rating 3, red, green 'Label Grün', null 'Label entfernt', pick/reject/none, {rating:5},2 -> '2 Bilder: 5 Sterne'); view cache
- imageAriaLabel/metaOf covered indirectly via component tests (tile names)

**Rust-API (Vorschlag)**

- pub const MAX_RATING: u8 = 5;
- #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum ColorLabel { Red, Yellow, Green, Blue, Purple }  impl ColorLabel { pub const ALL: [ColorLabel; 5]; pub fn name(self) -> &'static str }
- #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum ImageFlag { #[default] None, Pick, Reject }  impl ImageFlag { pub fn name(self) -> &'static str }
- #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "camelCase")] pub struct ImageMetaPatch { #[serde(default, skip_serializing_if = "Option::is_none")] pub rating: Option<u8>, #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")] pub color_label: Option<Option<ColorLabel>> /* None=absent, Some(None)=null clears */, #[serde(default, skip_serializing_if = "Option::is_none")] pub flag: Option<ImageFlag> }
- #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "camelCase")] pub struct ImageMeta { pub rating: u8, pub color_label: Option<ColorLabel>, pub flag: ImageFlag }  impl ImageMeta { pub fn apply(&mut self, p: &ImageMetaPatch) }
- pub fn rating_text(rating: u8) -> String
- pub fn image_aria_label(filename: &str, meta: &ImageMeta) -> String
- pub fn announce_patch(patch: &ImageMetaPatch, count: usize) -> String
- #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum GridKey { ArrowLeft, ArrowRight, ArrowUp, ArrowDown, Home, End }  impl GridKey { pub fn parse(key: &str) -> Option<GridKey> /* = isGridKey */ }
- pub fn next_grid_index(current: usize, key: GridKey, count: usize, columns: usize) -> Option<usize> /* None == -1 for count 0 */

**Referenzvektor-Eingaben**

- nextGridIndex: current in -1..=count+1, all 6 keys, count in {0,1,2,7,12}, columns in {0,1,3,4,12} (JSON with -1 sentinel)
- ratingText for 0..=6 and -1
- announcePatch for all single-field patches x count {1,2,5}, plus combined {rating:4,colorLabel:null,flag:'pick'} and empty patch
- imageAriaLabel for every (rating 0..5) x (label null + 5) x (flag 3) with filename 'IMG_0001.NEF'

**Nicht nach lumen-core**

- ColorLabelDef.swatch Tailwind classes (desktop needs its own RGB swatch table; define in app theme, not ported)
- Image type itself (wire DTO belongs to lumen-net; core takes ImageMeta + filename)

### `frontend/src/library/zoom.ts` (70 LOC)

**Exporte**

- interface ZoomAnchor { readonly x: number; readonly y: number } — fraction 0..1 of image
- const CENTER_ANCHOR: ZoomAnchor
- function zoomSourceKind(image: Image): "original" | "preview" — jpeg/png -> original else preview
- function anchorFromPoint(rect: {left; top; width; height}, clientX: number, clientY: number): ZoomAnchor — click -> clamped fraction
- interface ScrollBox { scrollWidth; scrollHeight; clientWidth; clientHeight }
- function scrollForAnchor(anchor: ZoomAnchor, box: ScrollBox): { left: number; top: number } — scroll centring anchor
- function anchorForScroll(scroll: {left; top}, box: ScrollBox): ZoomAnchor — inverse

**Konstanten**

- CENTER_ANCHOR = { x: 0.5, y: 0.5 }
- BROWSER_ORIGINAL_TYPES = {"image/jpeg", "image/png"}

**Semantik (muss erhalten bleiben)**

- zoomSourceKind: exact, case-sensitive Set match on contentType ("image/JPEG" -> preview; tiff/raw -> preview).
- anchorFromPoint: width <= 0 OR height <= 0 -> CENTER_ANCHOR (both axes, even if only one is 0); else clamp01((cx-left)/width), clamp01((cy-top)/height). clamp01(v)=min(1,max(0,v)); NaN propagates (Math.max(0,NaN)=NaN). Rust: use f64::clamp(0.0,1.0) which also propagates NaN; do NOT use .max(0.0).min(1.0) (f64::max drops NaN).
- scrollForAnchor per axis: Math.round(min(max(0, total-view), max(0, frac*total - view/2))). Result always >= 0, so Math.round (half toward +inf) == f64::round. View larger than content -> 0. Anchor not clamped here (frac>1 clamps via upper bound).
- anchorForScroll per axis: total > 0 ? clamp01((pos + view/2)/total) : 0.5.
- Example vectors (test): rect {100,50,200,100}: (150,75)->{0.25,0.25}; (0,500)->{0,1}; box 4000x3000 view 1000x800: center->{1500,1100}, {0,0}->{0,0}, {1,1}->{3000,2200}.

**Abhängigkeiten**

- frontend/src/api/client.ts (Image.contentType)

**Tests**

- frontend/tests/h2d-loupe-zoom.test.tsx: 15 cases; pure 'H2d Zoom (reine Funktionen)' 4 cases (key Z, zoomSourceKind jpeg/png/raw/tiff, anchorFromPoint incl. zero rect, scrollForAnchor 3 asserts); component cases for loading original, RAW preview hint, error fallback, click/drag, Esc, arrows

**Rust-API (Vorschlag)**

- #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] pub struct ZoomAnchor { pub x: f64, pub y: f64 }  pub const CENTER_ANCHOR: ZoomAnchor = ZoomAnchor { x: 0.5, y: 0.5 };
- #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum ZoomSource { Original, Preview }  pub fn zoom_source_kind(content_type: &str) -> ZoomSource
- #[derive(Clone, Copy, Debug, PartialEq)] pub struct Rect { pub left: f64, pub top: f64, pub width: f64, pub height: f64 }
- pub fn anchor_from_point(rect: Rect, x: f64, y: f64) -> ZoomAnchor
- #[derive(Clone, Copy, Debug, PartialEq)] pub struct ScrollBox { pub scroll_width: f64, pub scroll_height: f64, pub client_width: f64, pub client_height: f64 }
- pub fn scroll_for_anchor(anchor: ZoomAnchor, b: ScrollBox) -> (f64, f64) /* integral values */
- pub fn anchor_for_scroll(left: f64, top: f64, b: ScrollBox) -> ZoomAnchor

**Referenzvektor-Eingaben**

- anchorFromPoint: rects {100,50,200,100}, {0,0,0,100}, {0,0,100,0}, {-10,-10,3,7} x points inside/outside/corners incl. NaN
- scrollForAnchor: anchors {0,0},{0.5,0.5},{1,1},{0.3333,0.6667},{1.5,-0.5} x boxes 4000x3000/1000x800, 500x500/1000x800 (view larger), 1001x999/1000x800 (.5 rounding)
- anchorForScroll: round-trip of the above plus total 0

**Nicht nach lumen-core**

- Loupe DOM: getBoundingClientRect, element scroll, signed URL fetching, <img> loading state, pointer drag handling

### `frontend/src/library/filterUrl.ts` (50 LOC)

**Exporte**

- function filterFromParams(params: URLSearchParams): LibraryFilter — parse, invalid -> default per field
- function filterToParams(filter: LibraryFilter, current: URLSearchParams): URLSearchParams — replace filter keys, keep foreign params, omit defaults
- (FilterBar) interface LibraryFilter { minRating: number; colorLabels: ColorLabelFilter[]; flag: ImageFlag | "all"; sort: ImageSort }
- (FilterBar) function isFilterActive(f: LibraryFilter): boolean — minRating > 0 || colorLabels.length > 0 || flag !== "all" (sort ignored)
- (FilterBar) function toListQuery(f): ImageListQuery — flag "all" -> undefined

**Konstanten**

- FILTER_PARAM_KEYS = ["minRating", "colorLabel", "flag", "sort"]
- DEFAULT_FILTER = { minRating: 0, colorLabels: [], flag: "all", sort: "created_desc" }
- COLOR_LABEL_FILTER_ORDER = ["red","yellow","green","blue","purple","none"]
- SORT_VALUES = ["created_desc","created_asc","rating_desc","name_asc"]
- FLAG_FILTER_VALUES = ["all","pick","none","reject"]
- sort labels: Neueste zuerst / Älteste zuerst / Beste Bewertung / Dateiname A–Z; flag labels: Alle / Ausgewählt / Ohne Markierung / Abgelehnt

**Semantik (muss erhalten bleiben)**

- minRating: params.get (FIRST occurrence) ?? ""; must match /^\d$/ (exactly one ASCII digit; JS \d without u flag is ASCII-only -> Rust is_ascii_digit, not is_numeric); then must be <= MAX_RATING(5) else 0. "-1","2.5","x","","9","05" -> 0.
- colorLabels: Set(getAll("colorLabel")), output = COLOR_LABEL_FILTER_ORDER filtered by membership -> unknown dropped, duplicates dropped, order normalised (palette order, "none" last).
- flag/sort: first occurrence must equal one of the allowed values exactly (case-sensitive) else default ("all" / "created_desc"). Note flag=all in URL is accepted (equals default).
- filterToParams: copy current; delete ALL occurrences of the 4 keys; then append in fixed order: minRating (if != 0), each colorLabel in filter order (as given, not re-normalised), flag (if != "all"), sort (if != "created_desc"). Foreign params keep their original position (before the filter keys).
- Serialisation is URLSearchParams.toString(): application/x-www-form-urlencoded (space -> '+', percent-encoding). Test: foo=1&minRating=5&flag=pick + filter -> "foo=1&minRating=2&colorLabel=green&colorLabel=none&flag=reject&sort=rating_desc".
- colorLabel=none is a filter-only value (PATCH rejects 'none').

**Abhängigkeiten**

- frontend/src/library/FilterBar.tsx (LibraryFilter, DEFAULT_FILTER, COLOR_LABEL_FILTER_ORDER, FLAG_FILTER_VALUES, SORT_VALUES, isFilterActive, toListQuery)
- frontend/src/library/meta.ts (MAX_RATING, COLOR_LABELS)
- frontend/src/api/client.ts (ColorLabelFilter = ColorLabel|"none", ImageSort, imageListParams)

**Tests**

- frontend/tests/h2d-library-filters.test.tsx: 11 cases; pure 6: empty -> DEFAULT_FILTER; valid parse with label normalisation [red, blue, none]; invalid values -> defaults (+4 bad minRating strings); defaults not written + foreign params kept (exact string); round trip 'minRating=1&colorLabel=yellow&flag=none&sort=created_asc'; imageListParams colorLabels ['none'] -> 'colorLabel=none'. Component: URL drives filter bar, reset clears URL, view not in URL, 'Ohne Label' button

**Rust-API (Vorschlag)**

- #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum ColorLabelFilter { Red, Yellow, Green, Blue, Purple, None }  pub const COLOR_LABEL_FILTER_ORDER: [ColorLabelFilter; 6];
- #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "snake_case")] pub enum ImageSort { #[default] CreatedDesc, CreatedAsc, RatingDesc, NameAsc }
- #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum FlagFilter { #[default] All, Pick, None, Reject }
- #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "camelCase")] pub struct LibraryFilter { pub min_rating: u8, pub color_labels: Vec<ColorLabelFilter>, pub flag: FlagFilter, pub sort: ImageSort }  impl LibraryFilter { pub fn is_active(&self) -> bool }
- pub fn filter_from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> LibraryFilter — decoded query pairs, first-wins for scalar keys
- pub fn filter_to_pairs(filter: &LibraryFilter, current: &[(String, String)]) -> Vec<(String, String)> — encoding (form_urlencoded) left to lumen-net/app
- pub fn list_query_pairs(filter: &LibraryFilter) -> Vec<(&'static str, String)> — for GET /images (toListQuery + imageListParams)

**Referenzvektor-Eingaben**

- query strings: "", test strings above, "minRating=05", "minRating=5&minRating=1" (first wins), "flag=PICK", "sort=name_asc&sort=bogus", "colorLabel=none&colorLabel=purple&colorLabel=red", "a=b+c&minRating=3" (foreign param with '+'), "colorLabel=red&foo=1&colorLabel=blue" -> parsed filter AND filterToParams(parsed, original).toString()

**Nicht nach lumen-core**

- URLSearchParams / react-router search-param plumbing; the desktop may persist the filter in session state instead of a URL (keep the pair-based codec for lumen-net GET /images and deep links)
- FilterBar React UI, labels used only as display strings

### `frontend/src/library/viewPrefs.ts` (59 LOC)

**Exporte**

- type LibraryView = "grid" | "list"
- function getLibraryView(): LibraryView
- function setLibraryView(view: LibraryView): void
- function getLoupeAutoAdvance(): boolean
- function setLoupeAutoAdvance(enabled: boolean): void

**Konstanten**

- STORAGE_KEY = "lumen.library.view" (only "list" stored; grid = key removed)
- AUTO_ADVANCE_KEY = "lumen.library.autoAdvance" ("1" = on; off = key removed)

**Semantik (muss erhalten bleiben)**

- Default view "grid": any stored value other than exactly "list" (incl. missing, garbage, storage throwing) -> grid.
- Auto-advance default false: only exactly "1" -> true.
- Module cache is primary truth; storage failures are swallowed. Writes remove the key for the default value.

**Abhängigkeiten**

- window.localStorage

**Tests**

- frontend/tests/h2b-library-grid.test.tsx 'Ansicht wird im Modul-Cache gemerkt'; h2c-loupe-compare 'Auto-Weiter wird im Modul-Cache gemerkt'; many component tests call setLibraryView in beforeEach

**Rust-API (Vorschlag)**

- #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum LibraryView { #[default] Grid, List }
- #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "camelCase", default)] pub struct LibraryPrefs { pub view: LibraryView, pub loupe_auto_advance: bool /* false */, pub single_key_shortcuts: bool /* true, from shortcutPrefs */ }  impl Default for LibraryPrefs
- impl LibraryView { pub fn from_stored(s: Option<&str>) -> Self /* "list" -> List, else Grid */ }

**Referenzvektor-Eingaben**

- none needed beyond from_stored(None|"list"|"grid"|"LIST"|"") and serde round trip

**Nicht nach lumen-core**

- localStorage access and the module-level cache; desktop persistence (settings file) belongs to the app / an I/O crate, lumen-core only owns the types + defaults

### `frontend/src/editor/float16.ts` (85 LOC)

**Exporte**

- function floatToHalfBits(value: number): number — f64 -> binary16 bits, round-to-nearest-even directly from double
- function halfBitsToFloat(bits: number): number — binary16 bits -> number
- function unorm16HalfLut(): Uint16Array — lazily built 64k LUT (cached)
- function unorm16ToHalf(src: Uint16Array, dst?: Uint16Array): Uint16Array — LUT map; dst may alias src; throws RangeError(`Zielpuffer zu klein (${dst.length} < ${src.length})`) if dst shorter

**Konstanten**

- NaN -> 0x7e00
- sign bit 0x8000; +Inf/overflow 0x7c00
- subnormal threshold 2^-14, subnormal unit 2^-24
- mantissa scale 1024 (10 bits), exponent bias 15, max exponent 15 (65504 = 0x7bff)
- LUT size 65536, entry i = floatToHalfBits(i / 65535)
- known LUT points: lut[0]=0x0000, lut[1]=0x0100, lut[32768]=0x3800, lut[65535]=0x3c00

**Semantik (muss erhalten bleiben)**

- floatToHalfBits order: NaN -> 0x7e00 (sign dropped); sign = value<0 || -0; x=|value|; x==0 -> sign (so -0 -> 0x8000); Inf -> sign|0x7c00; x < 2^-14 -> sign | roundHalfEven(x*2^24) (may yield 0x0400 = smallest normal); else e=floor(log2 x) corrected by +-1 via m=x/2^e in [1,2); frac=roundHalfEven((m-1)*1024); frac==1024 -> frac=0,e+=1; e>15 -> sign|0x7c00 (no rounding to 0x7bff, so 65520 -> Inf); result sign|((e+15)<<10)|frac.
- roundHalfEven(x) = Math.round then -1 if exact .5 tie and odd -> equals f64::round_ties_even for x >= 0 (only non-negative inputs occur).
- halfBitsToFloat: exp 0 -> sign*frac*2^-24 (0x8000 -> -0); exp 0x1f -> frac ? NaN : ±Inf; else sign*(1+frac/1024)*2^(exp-15). Input bits beyond 16 are not masked for sign (bits & 0x8000) — pass u16 in Rust.
- Roundtrip floatToHalfBits(halfBitsToFloat(h)) == h for all h in 0..0x7c00 (test).
- LUT matches Node Float16Array oracle for all 65536 inputs; monotone; within half an ulp; for i < floor(65535*2^-6)=1023 all entries distinct.
- EXISTING RUST: desktop/crates/lumen-gpu/src/half.rs already ports floatToHalfBits as `pub(crate) fn f64_to_half_bits(f64) -> u16` (identical algorithm, uses round_ties_even, is_sign_negative covers -0) and `pub(crate) fn unorm16_half_lut() -> &'static [u16; 65536]` (OnceLock) + HALF_ONE=0x3c00; used by lumen-gpu/src/device.rs:6,86,93. Missing: halfBitsToFloat and unorm16ToHalf.
- DECISION: move half.rs into lumen-core::float16 (pure math, no GPU), add half_bits_to_f64 and unorm16_to_half(_in_place); lumen-gpu depends on lumen-core and imports it (device.rs changes one use line). Keep own impl rather than the `half` crate so the bit-exact rounding stays the audited one.

**Tests**

- frontend/tests/h1b-float16.test.ts: 9 cases — boundary bit patterns (0, -0 0x8000, 1 0x3c00, 0.5 0x3800, -2 0xc000, 65504 0x7bff, 1e6 0x7c00, Inf, 2^-14 0x0400, 2^-24 0x0001, 2^-26 0x0000, NaN&0x7c00==0x7c00); ties-to-even (1+2^-11 -> 0x3c00, 1+3*2^-11 -> 0x3c02, 1+2^-11+2^-20 -> 0x3c01); Float16Array oracle over all unorm16 (skipIf no Float16Array); halfBitsToFloat specials; full finite roundtrip; LUT ends; half-ulp error + monotone; shadow distinctness below 2^-6; in-place vs new buffer; RangeError on short dst
- desktop/crates/lumen-gpu/src/half.rs: 3 Rust tests (eckwerte, ties-even, monotone)

**Rust-API (Vorschlag)**

- pub fn f64_to_half_bits(value: f64) -> u16
- pub fn half_bits_to_f64(bits: u16) -> f64
- pub const HALF_ONE: u16 = 0x3c00;
- pub fn unorm16_half_lut() -> &'static [u16; 65536]
- pub fn unorm16_to_half(src: &[u16], dst: &mut [u16]) -> Result<(), BufferTooSmall> /* dst.len() >= src.len(), only first src.len() written */
- pub fn unorm16_to_half_in_place(buf: &mut [u16]) — covers the dst===src aliasing case (Rust forbids &[u16] + &mut [u16] alias)

**Referenzvektor-Eingaben**

- full unorm16 LUT as SHA-256 of little-endian u16 bytes + every 257th entry in clear (keeps fixture small; full 64k JSON ~400 KB is also acceptable)
- floatToHalfBits for the 12 boundary inputs above plus 65519, 65520, 2^-25, 3*2^-25, 2^-14*(1-2^-11), 1e-8, -1e-8, -Inf (as JSON strings for non-finite)
- halfBitsToFloat for all 65536 bit patterns (NaN encoded as null) or hash + samples

**Nicht nach lumen-core**

- Uint16Array allocation default parameter (Rust caller allocates)
- WebGL HALF_FLOAT upload (webgl.ts uploadRgb16Texture) — lumen-gpu

### `frontend/src/editor/rawPixels.ts` (169 LOC)

**Exporte**

- interface Rgb16Image { readonly kind: "rgb16"; readonly data: Uint16Array; readonly width: number; readonly height: number } — w*h*3 interleaved RGB, no alpha
- function isRgb16Image(value: unknown): value is Rgb16Image — kind==="rgb16" && data instanceof Uint16Array
- const MIN_DEVICE_MEMORY_GB_FOR_16BIT = 4
- function chooseRawBitDepth(nav: object | undefined): 8 | 16 — navigator.deviceMemory < 4 -> 8 else 16
- function rgb16ToRgb8(src: Uint16Array, dst?: Uint8Array): Uint8Array — upper byte (v >> 8)
- function boxDownscaleRgb16(src: Rgb16Image, targetWidth: number, targetHeight: number): Rgb16Image — exact-area box filter

**Konstanten**

- MIN_DEVICE_MEMORY_GB_FOR_16BIT = 4
- kind tag "rgb16"

**Semantik (muss erhalten bleiben)**

- chooseRawBitDepth: missing nav, missing deviceMemory or non-number -> 16; number < 4 -> 8 (0.5, 2 -> 8; 4, 8 -> 16). NaN: typeof NaN==='number' and NaN<4 false -> 16.
- rgb16ToRgb8: dst[i] = src[i] >> 8 for i < src.length; dst length not checked (Uint8Array silently drops out-of-range writes). 255->0, 256->1, 0x7fff->127, 65535->255.
- boxDownscaleRgb16 validation: throws RangeError(`Ungueltige Zielgroesse ${tw}x${th} fuer ${w}x${h}`) if tw<1 || th<1 || tw>w || th>h || non-integer. No upscaling. Same size -> identical values (weights exactly 1).
- axisWeights(srcLen,dstLen): scale=srcLen/dstLen (f64); for i: a=i*scale, b=min((i+1)*scale, srcLen), i0=floor(a), i1=min(ceil(b), srcLen); weights for j in i0..i1: (min(j+1,b)-max(j,a))/scale stored as Float32 (Float32Array.from).
- Numeric types (must be kept for bit parity): per-row horizontal sums r/g/b in f64 (data[i]*f32weight as double) then stored to Float32 row buffers; vertical accumulation acc[i] = f32(f64(acc[i]) + f64(row[i])*f64(wt)); final Math.round(acc) then clamp to 0..65535. All values >= 0 so Math.round == f64::round.
- Row cache: the last horizontally-reduced source row is reused when it is the first row of the next target row (boundary rows) — pure optimisation, no effect on results.
- EXISTING RUST: desktop/crates/lumen-raw/src/downscale.rs already ports axisWeights + the f32/f64 mix bit-for-bit, BUT the public API is `pub fn box_downscale(img: &Rgb16Image, max_long_edge: u32) -> Rgb16Image` (target from golden-harness targetSize: long edge -> max_long_edge, round, max 1; smaller images cloned) — no explicit (tw, th) entry point and no RangeError equivalent. lumen-raw::Rgb16Image {width:u32,height:u32,data:Vec<u16>} derives Debug, Clone, PartialEq, Eq; used by tools/bench, lumen-raw/tests/source_parity.rs, spikes/ui-proto.
- DECISION: Rgb16Image, box downscale, rgb16_to_rgb8 and float16 are pure and belong in lumen-core (module `raster`), so their tests and reference vectors run without building LibRaw/bindgen. lumen-raw depends on lumen-core and re-exports `pub use lumen_core::raster::{Rgb16Image, box_downscale}` so bench/spike/source_parity stay unchanged. Add `box_downscale_to(img, tw, th) -> Result<Rgb16Image, DownscaleError>` mirroring JS validation; box_downscale(long edge) calls it via target_size. chooseRawBitDepth is a browser heuristic: port only as pure policy `choose_raw_bit_depth(device_memory_gb: Option<f64>)` or drop (desktop always 16 bit; app may feed total RAM). isRgb16Image has no Rust counterpart (type system).

**Abhängigkeiten**

- used by Canvas.tsx, raw.ts, webgl.ts, golden harness (frontend/golden/harness.ts:targetSize)

**Tests**

- frontend/tests/h1b-raw-pixels.test.ts: 13 cases — 2x2->1x1 mean [1500,60000,0]; same size identity (5x3); fractional weights 3->2 px [1000, 5000]; constant 37x23->11x7 stays 54321; mean preserved 64x32->16x8 (<1); white 9x9->4x4 stays 65535; rejects 5x4 upscale and 0 width; rgb16ToRgb8 [0,255,256,65535,0x7fff] -> [0,0,1,255,127]; chooseRawBitDepth {},undefined,4,8 -> 16, 2,0.5 -> 8; isRgb16Image
- related: h1b-banding.test.ts, h1b-texture-upload.test.ts, h1b-canvas-rgb16.test.tsx, h2a-raw-thumbnail.test.ts use the module (GPU/canvas-side, not ported)
- desktop/crates/lumen-raw/tests/source_parity.rs uses box_downscale(&full, 512) against goldens

**Rust-API (Vorschlag)**

- #[derive(Debug, Clone, PartialEq, Eq)] pub struct Rgb16Image { pub width: u32, pub height: u32, pub data: Vec<u16> }  (moved from lumen-raw, re-exported there)
- #[derive(Debug, thiserror::Error, PartialEq, Eq)] #[error("Ungueltige Zielgroesse {tw}x{th} fuer {w}x{h}")] pub struct DownscaleError { pub tw: u32, pub th: u32, pub w: u32, pub h: u32 }
- pub fn box_downscale_to(img: &Rgb16Image, tw: u32, th: u32) -> Result<Rgb16Image, DownscaleError>
- pub fn box_downscale(img: &Rgb16Image, max_long_edge: u32) -> Rgb16Image /* existing behaviour kept */
- pub fn target_size(width: u32, height: u32, max_long_edge: u32) -> (u32, u32) /* make pub: golden harness parity */
- pub fn rgb16_to_rgb8(src: &[u16], dst: &mut [u8]) /* writes min(len) */ + pub fn rgb16_to_rgb8_vec(src: &[u16]) -> Vec<u8>
- pub const MIN_DEVICE_MEMORY_GB_FOR_16BIT: f64 = 4.0;  #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum RawBitDepth { Eight, Sixteen }  pub fn choose_raw_bit_depth(device_memory_gb: Option<f64>) -> RawBitDepth /* None|NaN -> Sixteen */

**Referenzvektor-Eingaben**

- boxDownscaleRgb16 on deterministic pattern (x*997 + y*389 + c*50) % 65536 for sizes 64x32->16x8, 37x23->11x7, 3x1->2x1, 7x5->3x2, 101x67->40x27, 5x3->5x3, plus noise from a fixed LCG seed 0x1234 at 257x129->100x50; store output bytes exactly (expect 0 tolerance; allow max 1 LSB if f32 accumulation order ever differs)
- axisWeights(srcLen,dstLen) for (3,2),(37,11),(101,40),(7,3) as f32 bit patterns
- rgb16ToRgb8 over [0,1,255,256,32767,32768,65280,65535]
- chooseRawBitDepth over [undefined, {}, 0.25, 0.5, 2, 3.99, 4, 8, NaN, '4' (string -> 16)]

**Nicht nach lumen-core**

- isRgb16Image runtime type guard
- navigator.deviceMemory access
- GPU texture upload in strips (webgl.ts uploadRgb16Texture) -> lumen-gpu
- libraw-wasm decode options (raw.ts RAW_DECODE_SETTINGS) -> lumen-raw

**Risiken**

- Duplicate code: lumen-gpu/src/half.rs and lumen-raw/src/downscale.rs already port float16.ts and boxDownscaleRgb16. Writing a second copy in lumen-core would cause drift; move them (lumen-gpu and lumen-raw then depend on lumen-core and re-export) instead of re-porting. Callers to update: lumen-gpu/src/device.rs:6, tools/bench/src/main.rs:10, lumen-raw/tests/source_parity.rs:4, spikes/ui-proto (separate workspace, path dep).
- The existing Rust box_downscale API takes max_long_edge (golden targetSize rounding), while the TS API takes an explicit target with RangeError validation. Vectors exported from boxDownscaleRgb16(src, tw, th) need the new box_downscale_to entry point, or they test a different contract.
- The key reducer has no pure TS oracle. The behaviour is spread over pages/Library.tsx:onImageKey, LibraryGrid/LibraryList onKeyDown and Loupe onKeyDown/onEscape. Its reference cases must be transcribed by hand from the h2b/h2c/h2d component tests; the export script can only cover libraryKeyAction, nextGridIndex, announcePatch and the zoom math. Subtle orderings are easy to lose: grid arrows ignore single-key-off and the popup block, loupe arrows respect the popup block, Z on a tile is unhandled, meta keys patch only the focused image and not the selection, and compare announces when the pair is missing.
- f64 min/max differ from JS for NaN: Math.max(0, NaN) = NaN, but f64::max(0.0, NaN) = 0. Use f64::clamp in clamp01 ports (zoom), otherwise NaN vectors diverge.
- Rounding: JS Math.round rounds ties toward +inf, Rust f64::round rounds them away from zero. They match only for non-negative inputs, which holds in zoom and downscale; document it with debug_assert. floatToHalfBits uses ties-to-even and maps to round_ties_even (already done).
- Bit parity in downscale relies on the exact f32/f64 mix (f32 weights and row buffers, f64 products and sums, f32 store of acc). A 'cleanup' to all-f32 or all-f64 in Rust breaks byte equality with the goldens and the vectors.
- filterUrl depends on URLSearchParams semantics: first value wins for get(), form encoding writes '+' for space, foreign params keep their position, and /^\d$/ is ASCII-only. If lumen-core keeps only a pairs-based codec, the percent-encoding has to match form_urlencoded (url crate) in lumen-net, or deep links and GET /images queries drift. Add a crate dependency only where the encoding lives, not in lumen-core.
- ImageMetaPatch.colorLabel is tri-state (absent / null clears / value) and needs Option<Option<ColorLabel>> with a custom serde helper (serde_with double_option or hand-written). A plain Option collapses null and absent and breaks the batch PATCH contract (backend uses model_fields_set; rating/flag null are rejected).
- User-visible strings with umlauts and U+2013 ('Grün', 'Ausgewählt', 'Älteste zuerst', 'Dateiname A–Z', ' – weiter: ') must be copied byte-exact. Comments stay without umlauts per CLAUDE.md, but these are UI strings.
- nextGridIndex keeps an unclamped current for Up/Down (it returns current unchanged even when current >= count) and returns -1 for count 0. With usize plus Option you have to keep exactly that, not 'improve' it with clamping, or the vectors fail.
- COLOR_LABELS.swatch values are Tailwind class names with no desktop meaning; the egui theme needs its own RGB table, which is new design work and not a port.
- viewPrefs, shortcutPrefs and chooseRawBitDepth are browser persistence and heuristics. Only the types and defaults belong in lumen-core. Persistence goes to the app layer. deviceMemory has no desktop source (the Chromium value is rounded and capped at 8).
- The full 64k LUT and half-bits vectors bloat the fixtures (about 400 KB of JSON each). Prefer a SHA-256 over the little-endian bytes plus samples. The Float16Array oracle needs Node >= 24 when the export script runs.
- The move of schemas/ for the other N1 modules (edit-groups.json) hits the known Docker trap: the root .dockerignore exception and the COPY in frontend/Dockerfile, plus the backend runtime path in profile_groups.py. That is outside these 7 modules but blocks the include_str! plan if it is forgotten.

## Gruppe `tooling`

### `tooling` (0 LOC)

**Konstanten**

- Node = v26.13.1 (CachyTop); frontend Dockerfile uses node:22-alpine (irrelevant for the script)
- vite = 8.3.5, vitest = 5.0.5, typescript = 6.0.3, yaml (npm) = 2.9.1 (dep ^2.9.1, lock 2.9.1)
- tsx: NOT installed; vite-node: NOT installed (not in node_modules/.pnpm); vite 8 exports runnerImport / createServerModuleRunner
- rust toolchain = 1.100.0, edition 2024, resolver 3, workspace members crates/* + tools/*
- existing workspace pins: serde = { version = "=1.0.229", features = ["derive"] }, serde_json = "=1.0.154", thiserror = "=2.0.21", schemars = "=1.2.3", png = "=0.18.1"
- crates.io (2026-11-28): serde-saphyr 2.2.0 (2026-11-18), 2.1.1 (2026-11-05), 3.0.0-rc.1; yaml_serde 0.10.7 (2026-08-18, 'serde_yaml maintained by The YAML Organization', deps libyaml-rs/indexmap/ryu/itoa); serde_norway 0.9.42; serde_yaml_ng 0.10.0; serde_yaml 0.9.34+deprecated; serde_yml 0.0.13 = DEPRECATED shim; approx 0.5.1 (2022, last stable; 0.6.0-rc2 only), float-cmp 0.10.0; insta 1.49.0. All MIT OR Apache-2.0 / Apache-2.0 -> allowed by desktop/deny.toml

**Semantik (muss erhalten bleiben)**

- RUNNING THE EXPORT SCRIPT: plain `node scripts/export-reference-vectors.ts` (Node 26 native type stripping) does NOT work: frontend sources use extensionless relative imports (`./mask`, `../api/client`) which Node ESM cannot resolve, and JSON imports (`import profilesData from "../../../infra/lensfun/profiles.json"` in lensProfile.ts, `../../../backend/schemas/edit-groups.json` in profileGroups.ts) lack `with { type: "json" }`. tsx/vite-node are not installed.
- RECOMMENDED RUNNER (no new deps): run it through vitest with a dedicated config, e.g. `frontend/vitest.vectors.config.ts` = defineConfig({ test: { environment: "node", include: ["scripts/export-reference-vectors.ts"], globals: false } }) and package.json script `"vectors": "vitest run -c vitest.vectors.config.ts"`. The file contains one `test("Referenzvektoren exportieren", ...)` that writes via node:fs to `resolve(process.cwd(), "../desktop/crates/lumen-core/tests/fixtures")` (vitest cwd = frontend/, same pattern as adjustments-wire-sync.test.ts). Vite resolves extensionless imports and JSON imports. Alternative: a 10-line `scripts/run-ts.mjs` using `import { runnerImport } from "vite"` (Vite 8 API) — works but is a less-trodden API. Third option: add `tsx` devDep (new dependency, pin exact).
- Do NOT reuse vite.config.ts for the export: it uses environment jsdom + setupFiles ./src/test-setup.ts (jest-dom) and include pattern tests/**; a separate config with environment node avoids jsdom and keeps `pnpm test` from running the exporter. Also exclude scripts/ from the main vitest include (it already is: include = tests/** and src/**).
- Provide a `--check`/env mode (e.g. LUMEN_VECTORS_CHECK=1) that compares regenerated JSON to the committed files and fails on drift, so frontend CI (or a desktop gate) detects TS-side changes without silently regenerating; mirrors LUMEN_BLESS=1 pattern from lumen-plugin-manifest.
- import.meta: none of the pure modules (adjustments, tonemap, toneCurve, mask, maskSerializer, transform, lens, lensProfile, profileGroups, history, histogram, float16, autoStraighten, suggestPreset, genreLabel, overlayKeys, rawPixels, profileYaml, library/filterUrl, libraryKeys, meta, zoom) use import.meta or process. Only src/runtime-config.ts uses import.meta.env; it is not transitively imported by the pure modules (their ../api/client imports are `import type` only; api/client.ts itself only has `import type` from oidc-client-ts). maskSerializer imports from ../api/client are type-only.
- Browser globals in pure-ish modules: autoAdjust.ts line 44 `document.createElement("canvas")` inside readDownscaled (only call analyzePixels(data) from the exporter, never the canvas path); rawPixels.ts references navigator.deviceMemory only inside chooseRawBitDepth (pass it as parameter in export); mask.ts newMaskId uses crypto.randomUUID (exists in Node 26) with Math.random fallback -> non-deterministic: exporter must strip/replace ids (maskSerializer wire output has no id; for instances, normalize ids before writing). history.ts uses setTimeout with DEBOUNCE_MS = 250 -> export via vi.useFakeTimers() / vi.advanceTimersByTime, Rust side takes an explicit `now_ms: u64` clock (no real timers in lumen-core). store.ts imports zustand (fine in node, but store is not a lumen-core target).
- Not portable / out of scope for vectors: consent.ts, shortcutPrefs.ts, library/viewPrefs.ts, platform.ts (localStorage/window/navigator), export.ts, thumbnail.ts, webgl.ts, raw.ts (libraw-wasm), faceDetector.ts, useKeyboardShortcuts.ts, useThumbnailUploader.ts, shaders.ts (GLSL -> lumen-gpu). rawPixels.ts box downscale already has a Rust counterpart in lumen-raw (box_downscale) — vectors for it belong there or must reference the same algorithm; float16.ts unorm16->half LUT is a candidate for lumen-core or lumen-gpu.
- tsconfig/eslint: frontend/tsconfig.json include = ["src","tests","golden"]; tsconfig.node.json covers configs + golden-e2e. eslint uses typed rules with parserOptions.project [tsconfig.json, tsconfig.node.json] on **/*.ts, ignores do NOT include scripts/. A new frontend/scripts/export-reference-vectors.ts and vitest.vectors.config.ts MUST be added to a tsconfig include (scripts -> tsconfig.json; vitest.vectors.config.ts -> tsconfig.node.json), otherwise `pnpm lint` fails with 'file not included in project'. tsconfig has resolveJsonModule + moduleResolution bundler, so JSON imports typecheck. Existing scripts/prerender.mjs is plain JS (untyped lint block).
- JSON ENCODING PITFALLS for vectors: JSON.stringify turns NaN/Infinity into null and -0 into 0, and Float32Array into an object {"0":..}. Exporter needs a replacer: encode non-finite as strings ("NaN", "Infinity", "-Infinity") and -0 as e.g. {"$f":"-0"} or skip; convert typed arrays with Array.from. Rust test helper must decode the same tagging. For Float32Array outputs (transform.ts forward/invertUvTransform return Float32Array, autoStraighten uses Float32Array accumulators, rawPixels Float32Array weights) the TS values are f32-rounded: compare in Rust against f32 computations or use epsilon ~1e-6 relative; f64 elsewhere (JS numbers) -> epsilon 1e-9..1e-12 or exact for integer outputs (histogram bins, LUT indices, keys reducer).
- serde_json details: for exact f64 round-trip of fixture/wire numbers enable serde_json feature `float_roundtrip` (default parser can be off by 1 ULP); if any code path uses serde_json::Map/Value for adjustments (e.g. merge_edit_state-like generic merge in profile_groups) enable `preserve_order` to keep JS insertion order (matters for YAML key order and stable diffs). Struct-derived serialization already keeps declaration order.
- YAML OUTPUT FORMAT OF yaml@2.9.1 stringify (probed with node, defaults, as used by serializeProfileYaml): top-level key order lumenProfile, name, adjustments, masks, geometry (geometry always present, `null` when absent); 2-space indent; block mappings; sequences inside mappings ARE indented (`  toneCurve:\n    - x: 0\n      y: 0`); empty array -> `masks: []`; empty object -> `{}`; null -> `null` (not `~`); undefined keys omitted; integers as `1`, `0`; floats shortest round-trip JS repr (`0.30000000000000004`, `0.1`); `-0` stays `-0`; 1e-7 -> `1e-7`; 1e21 -> `1e+21`; NaN -> `.nan`; Infinity -> `.inf`; strings plain when safe (`ä ö` unquoted, `yes` unquoted since YAML 1.2 core), quoted when ambiguous: numeric-looking string `"123"` and empty string `""` double-quoted, string containing `: ` / `#` / `"` single-quoted (`'Mein Look: "x" #1'`); strings longer than lineWidth 80 are FOLDED onto continuation lines (double-quoted multi-line scalar). Output ends with a single trailing newline.
- yaml@2 parse uses YAML 1.2 core schema: `yes`/`no`/`on` are strings, `~` is null, `0x10` -> 16, `010` -> 10 (decimal, not octal), `1_000` -> string, `.5` -> 0.5, `1e3` -> 1000, `!!str 3` -> "3". Rust parser must match: a YAML 1.1 parser (libyaml-based serde_yaml forks treat yes/no as bool only in some modes; serde_yaml 0.9 already 1.2-ish) would change semantics for names like `yes`/`on`.
- ROUND-TRIP REQUIREMENT means semantic, not byte equality: Rust must (a) parse every file yaml@2 writes, including folded multi-line double-quoted scalars, single-quoted strings, `.nan`/`.inf`, `-0`, `[]`/`{}` flow collections; (b) emit YAML that yaml@2 parse() reads back to identical values (lumenProfile must be integer 1 — `obj.lumenProfile !== 1` is a strict check, so emitting `1.0` breaks TS import; processVersion must be integer 1|2, not 1.0/2.0). Rust f64 Display writes `1` for 1.0 via ryu? NO: serde YAML emitters typically write `1.0` for f64 — integer-valued fields (lumenProfile, processVersion, any count) must be integer types (u8/u32) in the serde structs, not f64.
- parseProfileYaml semantics to port exactly: parse error -> "Ungültige YAML-Datei."; non-object/null -> "Profil-Datei ist leer oder kein Objekt."; lumenProfile !== 1 (strict, number) -> "Nicht unterstützte Profil-Version (erwartet 1)."; name not string or trim()=='' -> "Profil-Datei hat keinen gültigen Namen."; adjustments not a non-array object -> "Profil-Datei hat keine Anpassungen."; adjustments.processVersion not in {undefined,null,1,2} -> "Profil-Datei hat eine ungültige Prozessversion (1 oder 2 erwartet)."; masks not undefined/null/array -> "Profil-Datei hat ungültige Masken (Liste erwartet)."; result masks = array or []; geometry = obj.geometry ?? null; adjustments passed through unvalidated (backend Pydantic validates). Name is NOT trimmed in the result. A Rust port with typed serde structs would validate more strictly than TS (extra keys, ranges) — decide: parse into serde_json::Value-like tree first, apply these checks in order, then convert.
- DATA FILES / include_str!: spec wants schemas/ at repo root (already exists, holds lumen-plugin.schema.json; lumen-plugin-manifest/tests/schema.rs reads it via CARGO_MANIFEST_DIR/../../../schemas). include_str! path from desktop/crates/lumen-core/src/x.rs is `../../../../schemas/edit-groups.json` (or concat!(env!("CARGO_MANIFEST_DIR"), "/../../../schemas/...")). publish = false so out-of-crate includes are acceptable; add `cargo:rerun-if-changed` is unnecessary (include_str tracks files).
- MOVING edit-groups.json BREAKS BACKEND unless coordinated: backend/app/profile_groups.py reads Path(__file__).parents[1]/"schemas"/"edit-groups.json" at runtime and raises if missing; batch-apply endpoint uses merge_edit_state; the backend Docker build context is ../backend (`COPY . .`), so a file under repo-root schemas/ is not in the image. The spec's claim 'Backend braucht edit-groups.json nicht mehr' is only true once the web backend is retired. Similarly backend/tests/test_schema_sync.py and frontend/tests/adjustments-wire-sync.test.ts read backend/schemas/adjustments.schema.json; frontend/Dockerfile COPYs backend/schemas/edit-groups.json and root .dockerignore whitelists `!backend/schemas/edit-groups.json`; frontend/Dockerfile COPYs infra/ for lensfun profiles.json. Every move needs: profileGroups.ts/lensProfile.ts import paths, .dockerignore exception, frontend/Dockerfile COPY lines, vite.golden.config.ts fs.allow (allows ../backend/schemas), backend Dockerfile/compose context or a duplicate + sync test, CLAUDE.md gotcha text.
- CI wiring: desktop/Makefile `ci` = cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && make deny (cargo deny check licenses bans; multiple-versions = warn, wildcards = deny). New crate is picked up automatically via members = ["crates/*"]. Root ci.sh runs desktop gate before frontend gate; vectors are committed fixtures so cargo test needs no node. Optional frontend gate: `pnpm vectors --check` inside frontend_ci.
- Crate deps recommendation for lumen-core (workspace pins, =x.y.z): serde (existing =1.0.229 derive), serde_json (existing =1.0.154; add features float_roundtrip and, if Value-merge is used, preserve_order -> pulls indexmap), thiserror (existing =2.0.21) for error enums. YAML: prefer `serde-saphyr = "=2.1.1"` (pure Rust on saphyr-parser, YAML 1.2, panic-free focus, active; 2.2.0 is only 10 days old — the global 'version at least ~2 weeks old' habit suggests 2.1.1; 3.0.0-rc.1 not). Fallback: `yaml_serde = "=0.10.7"` (official YAML-org continuation of serde_yaml API, libyaml-rs backend) — drop-in serde_yaml API, Value type included. Avoid serde_yaml (deprecated), serde_yml (deprecated/unsound history), serde_norway/serde_yaml_ng (single-maintainer forks). Verify chosen crate's emitter: integer vs float formatting, `-0`, `.nan`, quoting of `yes`/numeric strings, and that it can parse folded double-quoted scalars. Approx-eq: no dependency needed (tiny `assert_close(a,b,eps)` helper in tests/common) — approx's last stable is 0.5.1 (2022), 0.6 only RCs; if wanted, dev-dependency `approx = "=0.5.1"`. Snapshot of PV1/WGSL is lumen-gpu's concern (insta =1.49.0 dev-dep there). Dev-deps only for tests: none else required.

**Abhängigkeiten**

- frontend/package.json
- frontend/tsconfig.json
- frontend/vite.config.ts
- frontend/eslint.config.js
- desktop/Cargo.toml
- desktop/Makefile
- desktop/deny.toml
- ci.sh
- .dockerignore
- frontend/Dockerfile
- backend/Dockerfile
- deployment/docker-compose.prod.yml
- backend/app/profile_groups.py
- backend/tests/test_schema_sync.py
- frontend/tests/adjustments-wire-sync.test.ts

**Tests**

- frontend/scripts/export-reference-vectors.ts run as a single vitest test (environment node) writes one JSON per module into desktop/crates/lumen-core/tests/fixtures/<module>.json with shape { generator: "export-reference-vectors", tsSources: [...], cases: [{ name, input, output }] }; Rust integration tests in desktop/crates/lumen-core/tests/<module>.rs load via include_str!("fixtures/<module>.json") and compare with epsilon per type (f64 1e-9 abs/rel, f32-derived 1e-6, integer exact).
- Exporter case sources: reuse inputs from existing vitest suites (tonemap.test.ts, toneCurve.test.ts, core-toneCurve-signchange.test.ts, transform.test.ts, core-transform-aspect.test.ts, lens.test.ts, lensProfile.test.ts incl. real profiles.json corpus, histogram.test.ts, autoAdjust.test.ts (analyzePixels only), autoStraighten.test.ts (synthetic RGBA buffers), suggestPreset.test.ts, history.test.ts (fake timers), profile-groups.test.ts, profile-yaml.test.ts, maskSerializer.test.ts, mask.test.ts, h1b-float16.test.ts, h1b-raw-pixels.test.ts, h2b/h2c/h2d library key/meta/zoom/filterUrl tests) plus deterministic sweeps (e.g. tone LUT over 256 inputs x set of adjustments).
- YAML cross-compat vectors: export serializeProfileYaml output strings for several profiles (empty masks, linear+radial masks, geometry null and set, processVersion null/1/2, name with ': ', '#', quotes, umlauts, 'yes', '123', >80 chars to trigger folding, -0, tiny/huge floats) plus parseProfileYaml error cases with exact message; Rust test: parse TS-written YAML -> equal value; Rust-written YAML is re-checked by a frontend test (or exporter --check step) that parses Rust output with yaml@2 and compares.

**Rust-API (Vorschlag)**

- // desktop/crates/lumen-core/Cargo.toml
[package] name = "lumen-core" edition.workspace = true license.workspace = true publish.workspace = true
[dependencies] serde.workspace = true; serde_json.workspace = true; serde-saphyr.workspace = true; thiserror.workspace = true
- // desktop/Cargo.toml [workspace.dependencies] additions
lumen-core = { path = "crates/lumen-core" }
serde-saphyr = "=2.1.1"
# serde_json: add features = ["float_roundtrip"] (and "preserve_order" only if Value-based merge is used)
- // data sources
pub const EDIT_GROUPS_JSON: &str = include_str!("../../../../schemas/edit-groups.json");
pub const LENS_PROFILES_JSON: &str = include_str!("../../../../schemas/lensfun-profiles.json");
pub const ADJUSTMENTS_SCHEMA_JSON: &str = include_str!("../../../../schemas/adjustments.schema.json");
pub fn groups() -> &'static [EditGroup] // std::sync::LazyLock<Vec<EditGroup>> parsed once, expect() with clear message (data is compile-time constant; a unit test guarantees it parses)
- // tests/common/mod.rs
pub fn fixture<T: serde::de::DeserializeOwned>(json: &str) -> Vec<Case<T>>;
pub fn assert_close(actual: f64, expected: f64, eps: f64, ctx: &str);
pub fn decode_num(v: &serde_json::Value) -> f64 // handles "NaN"/"Infinity"/"-Infinity"/-0 tagging
- // profile_yaml
pub const PROFILE_VERSION: u32 = 1;
#[derive(Serialize, Deserialize)] #[serde(rename_all = "camelCase")] pub struct ProfileFile { pub name: String, pub adjustments: Adjustments, pub masks: Vec<PresetMask>, pub geometry: Option<PresetGeometryWire> }
pub fn serialize_profile_yaml(p: &ProfileFile) -> Result<String, ProfileYamlError>;
pub fn parse_profile_yaml(text: &str) -> Result<ProfileFile, ProfileYamlError>;
#[derive(thiserror::Error)] pub enum ProfileYamlError { #[error("Ungültige YAML-Datei.")] Syntax, #[error("Profil-Datei ist leer oder kein Objekt.")] NotObject, #[error("Nicht unterstützte Profil-Version (erwartet 1).")] Version, #[error("Profil-Datei hat keinen gültigen Namen.")] Name, #[error("Profil-Datei hat keine Anpassungen.")] Adjustments, #[error("Profil-Datei hat eine ungültige Prozessversion (1 oder 2 erwartet).")] ProcessVersion, #[error("Profil-Datei hat ungültige Masken (Liste erwartet).")] Masks }
- // history: explicit clock instead of setTimeout
pub struct History<T> { .. } impl<T: Clone + PartialEq> History<T> { pub const DEBOUNCE_MS: u64 = 250; pub fn record(&mut self, before: &T, now_ms: u64); pub fn tick(&mut self, now_ms: u64); pub fn undo(&mut self, current: &T) -> Option<T>; pub fn redo(&mut self, current: &T) -> Option<T> }
- // mask ids: inject generator for determinism
pub trait IdSource { fn next_id(&mut self) -> String; }

**Referenzvektor-Eingaben**

- tonemap toneStage: grid of input luminances 0..1 (e.g. 0, 1/255 steps or 64 samples incl. 0, 0.5, 1, slightly >1) x adjustment sets (neutral pv1/pv2, each slider at -1/+1, combo) — matches golden sets naming neutral-pv2/neutral-pv1/combo-pv2
- toneCurve: control-point sets (identity, S-curve, sign-change case from core-toneCurve-signchange.test.ts, duplicate x, unsorted input, 2-point min) -> full 256-entry LUT
- transform: crop/straighten/aspect combos -> forward 3x3 Float32 matrix, invert matrix, forward/inverse UV of fixed points (corners, center), degenerate determinant case returning identity
- lens: k1/vignette/TCA values incl. 0 and extremes at fixed radii; lensProfile lookups over real profiles.json with make/model/focal combos incl. case-insensitivity, missing focal, out of focal range
- histogram/analyzePixels: synthetic RGBA buffers (all black, all white, gradient, single-channel clipping, alpha ignored) -> bins + stats
- autoStraighten: synthetic RGBA with lines at known angles (0, +2.5, -4, >max) -> analyzeStraightenAngle result
- profile_groups: mergeGroups(base, profile, enabled) for each group subset incl. processVersion null vs 1/2 (explicitProcessVersion), crop/lens geometry toplevel keys
- library meta/keys/zoom/filterUrl: key event sequences -> reducer outputs; nextGridIndex for grid sizes/edges; filter <-> URL search strings incl. colorLabel=none, invalid params
- profile YAML strings produced by yaml@2.9.1 (see semantics) and error inputs ('', '[]', 'lumenProfile: 2', 'lumenProfile: "1"', name '  ', adjustments [], processVersion 3, masks {})

**Nicht nach lumen-core**

- Node/Vitest exporter itself (frontend/scripts/export-reference-vectors.ts, vitest.vectors.config.ts) lives in the frontend, not lumen-core
- document/canvas path of autoAdjust (readDownscaled), navigator.deviceMemory read in rawPixels.chooseRawBitDepth (take as parameter), crypto.randomUUID in mask.newMaskId (inject IdSource), setTimeout in history (explicit clock)
- consent.ts, shortcutPrefs.ts, viewPrefs.ts, platform.ts (localStorage/window), export.ts, thumbnail.ts, webgl.ts, shaders.ts (-> lumen-gpu WGSL), raw.ts (-> lumen-raw), faceDetector.ts, React hooks, zustand store.ts
- Moving data files for backend/web Docker builds (coordination task, not lumen-core code)

**Risiken**

- Moving backend/schemas/edit-groups.json (and adjustments.schema.json) to repo-root schemas/ breaks the running web backend: profile_groups.py loads it at runtime from backend/schemas, and the backend image's build context is ../backend. Either keep the backend copy plus a byte-equality sync test, or change backend compose context/Dockerfile. Frontend Dockerfile COPY lines, root .dockerignore exception, vite.golden.config.ts fs.allow, backend/tests/test_schema_sync.py and frontend/tests/adjustments-wire-sync.test.ts paths must all be updated in the same commit. Otherwise only the prod Docker build fails, because local pnpm build still finds the file.
- The export script cannot run under plain node (extensionless imports, JSON imports without import attributes), and tsx/vite-node are not installed. Use vitest with a separate node-environment config, or vite 8 runnerImport. Otherwise a new pinned devDependency is needed.
- frontend/scripts/*.ts is not in any tsconfig include, while eslint runs typed rules on **/*.ts. A new TS script or config breaks `pnpm lint` unless tsconfig.json (scripts) and tsconfig.node.json (vitest.vectors.config.ts) are extended.
- JSON.stringify silently turns NaN/Infinity into null, -0 into 0 and Float32Array into an index-keyed object. Without a replacer plus Rust decoder, the vectors lose exactly the edge cases (clamping, NaN handling) the port must keep.
- Float32Array-based TS code (transform matrices, autoStraighten accumulators, rawPixels weights) rounds to f32, so f64 Rust code will differ at about 1e-7. Choose f32 in Rust for those paths, or use a per-module epsilon. A single global epsilon either hides real bugs or produces false failures.
- YAML compatibility: Rust emitters often write integer-valued f64 as `1.0`. TS parseProfileYaml checks `lumenProfile !== 1` strictly (and processVersion 1|2), so lumenProfile and processVersion must be integer types in Rust. yaml@2 folds strings over 80 columns into multi-line double-quoted scalars and writes `-0`, `.nan` and `.inf`. The Rust parser must accept these. A YAML 1.1 parser would read names such as `yes` or `on` as booleans.
- serde-saphyr is fast-moving (1.x to 2.x to a 3.0 RC within months) and 2.2.0 is only 10 days old, so pin 2.1.1 and expect API churn on upgrades. If its emitter's quoting or number formatting proves incompatible, the fallback is yaml_serde =0.10.7 (YAML-org continuation of serde_yaml, libyaml-rs backend). Avoid serde_yaml (deprecated) and serde_yml (deprecated shim).
- approx has had no stable release since 0.5.1 (2022), only 0.6 RCs. A local assert_close helper avoids the dependency. If approx is used, pin =0.5.1 as a dev-dependency only.
- serde_json without the float_roundtrip feature may misparse fixture floats by 1 ULP. Enabling it, or preserve_order (indexmap), on the shared workspace dependency also affects lumen-plugin-manifest; cargo-deny multiple-versions is only warn, but check for duplicate indexmap.
- Non-determinism in sources: mask ids (crypto.randomUUID/Math.random) and history debounce (setTimeout 250 ms) make naive vector export unstable. The exporter must normalize ids and use fake timers, otherwise the fixtures churn on every regeneration.
- Fixture drift: committed vectors go stale silently when TS logic changes unless a check mode (regenerate and diff) runs in frontend CI. ci.sh currently has no such gate, and tb-ci only runs ci.sh.
- Scope creep: rawPixels box downscale already exists as lumen-raw::box_downscale. Porting it again into lumen-core would duplicate the algorithm, so decide on one owner and point its vectors there.

## Fehlend/falsch zugeordnet (Kritiker)

- frontend/src/library/meta.ts (129 LOC): the spec names `meta`, but no inventory group covers it. Its exports are MAX_RATING=5, COLOR_LABELS (ColorLabelDef table), colorLabelDef, FLAG_NAMES, metaOf(image), ratingText, imageAriaLabel, announcePatch(patch, count=1) (screen-reader texts with real umlauts), isGridKey and nextGridIndex(current, key, count, columns). Edge rules in nextGridIndex: count<=0 gives -1; cols=max(1,columns); Left/Right are clamped to [0,count-1]; Up/Down return `current` unchanged when the move would leave the grid (they are not clamped); Home gives 0 and End gives count-1.
- frontend/src/library/libraryKeys.ts (91 LOC): the spec names `library_keys` as a pure reducer, and it is missing. libraryKeyAction(KeyLike{key, altKey?, ctrlKey?, metaKey?}) -> LibraryKeyAction|null. Any modifier gives null. Keys '0'..'5' set the rating (only when key.length==1). '6'..'9' map to red/yellow/green/blue (purple has no key, and these keys are case-sensitive and checked BEFORE toLowerCase). p/x/u give pick/reject/none, and enter/e/c/z/? give loupe/editor/compare/zoom/help through key.toLowerCase(), so 'Enter' and 'P' both match. isTypingTarget and isShortcutBlocked (POPUP_OPEN_ATTR='data-popup-open') work on the DOM, so they belong to the app or egui. The spec's testing section wants h2b/h2c/h2d as reducer tests in lumen-core, so the library dispatch from pages/Library.tsx (onTileKey: optimistic patch, loupe navigation, auto-advance) should also get a pure reducer. That reducer does not exist as a TS module today and needs to be extracted.
- frontend/src/library/zoom.ts (70 LOC): the spec names `zoom`, and it is missing. It has ZoomAnchor, CENTER_ANCHOR={0.5,0.5}, zoomSourceKind(image) -> 'original'|'preview', anchorFromPoint, ScrollBox, scrollForAnchor and anchorForScroll (all pure math, 1:1 zoom of the loupe).
- frontend/src/library/filterUrl.ts (50 LOC): the spec does not name it. It holds the filter parsing rules (minRating clamped to MAX_RATING, colorLabel incl. 'none', flag, sort whitelist). On desktop the URL becomes a catalog-filter struct, but the validation and default semantics are pure and worth porting together with LibraryFilter/ImageSort.
- frontend/src/editor/profileGroups.ts (75 LOC) + backend/schemas/edit-groups.json: the spec names `profile_groups`, and store.ts depends on mergeGroups. The visible inventory has no entry for it (the state-profiles group is cut off after store.ts). Check that it covers GROUPS (8 groups), defaultEnabledGroups() (crop/lens off), mergeGroups(base, profile, enabled) using explicitProcessVersion (sets the PV only when it is defined), and the include_str! of edit-groups.json.
- frontend/src/editor/profileYaml.ts (72 LOC): the spec names `profile_yaml`, and it is not visible in the inventory. PROFILE_VERSION=1. serializeProfileYaml writes the key order lumenProfile, name, adjustments, masks, geometry (geometry ?? null). On a parse failure parseProfileYaml throws 'Ungültige YAML-Datei.' and then validates the structure. Decisions still open: a YAML crate (serde_yaml is deprecated, so serde_yml or yaml-rust2 needs pinning) and the YAML 1.2 (npm yaml) vs 1.1 differences (yes/no, octal, 'null' handling) for files from the web.
- Wire types from frontend/src/api/client.ts that the inventory never defines, although profileGroups/profileYaml/store/meta need them. ImageEditState {adjustments, masks, crop: CropRectWire|null, straightenAngle, lensCorrection: LensCorrectionWire|null, lensProfileId, manualLensOverride}: the wire key is `crop`, NOT `cropRect`. PresetGeometryWire {crop|null, straightenAngle, lensCorrection|null, lensProfileId, ...}. ProfileFile. ColorLabel = red|yellow|green|blue|purple. ColorLabelFilter = ColorLabel|'none'. ImageFlag = none|pick|reject. ImageMetaPatch {rating?, colorLabel?: ColorLabel|null, flag?}: three-state colorLabel (absent / null / value), which needs Option<Option<ColorLabel>> with skip_serializing_if on the outer option. ImageSort = created_desc|created_asc|rating_desc|name_asc. LibraryFilter. The wire-types group only mentions ImageEditState as 'later module, note only', but N1 needs it for profile_groups/profile_yaml.
- White-balance picker math (pages/Editor.tsx onCanvasClickForWb, lines ~970-1003; it is not in a module): r,g,b = byte/255; then the same dTempK/dTintK formula as computeAutoWb (sumRb floor 0.001, g floor 0.001, divided by 0.4 / 0.3); the result is ADDED to the current temperature/tint through setAdjustment (clampAdjustment). Spec N3 lists the WB picker. Extract it as a pure fn (e.g. auto_adjust::wb_from_pixel(rgb: [u8;3], current) -> AutoWb) that shares one helper with compute_auto_wb. The TS code duplicates the formula.
- frontend/src/editor/overlayKeys.ts (54 LOC): pure nudgeDelta(e) with NUDGE_STEP=0.01 and NUDGE_STEP_LARGE=0.05 (keyboard nudging of crop/mask handles, N4). The spec implies it under 'Geometrie'. The CSS-class constants (HANDLE_HIT_CLASS, INV_ZOOM_SCALE*) are out of scope.
- frontend/src/editor/genreLabel.ts (35 LOC): PresetGenre slugs (portrait, landscape, city, nature, animals, sports, blackandwhite, other), GENRE_LABEL with German labels ('Schwarzweiß', 'Sonstiges'), ALL_GENRES order, and genreLabel(g) (falls back to the slug, '' for null/empty). This is pure data that presets/marketplace/YAML need. It is a DIFFERENT type from suggestPreset.Genre (see contradictions).
- frontend/src/editor/thumbnail.ts pure parts: THUMBNAIL_MAX_EDGE=1600, THUMBNAIL_QUALITY=0.85, THUMBNAIL_MAX_BYTES=1_000_000, fitLongEdge, flipToRotation (LibRaw flip -> 0/90/180/270), thumbnailSize. These belong to lumen-catalog/lumen-raw rather than core, but flipToRotation is pure and shared with the orientation handling. Decide where it goes.
- Mapping note on out-of-scope pure modules (they correctly do NOT belong to lumen-core, but the inventory should say so explicitly): float16.ts and rawPixels.ts are lumen-gpu/lumen-raw, and lumen-raw already has box_downscale and Rgb16Image. raw.ts magic bytes go to lumen-raw (stated in the spec). export.ts suggestFilename goes to lumen-export. shortcutPrefs, viewPrefs, consent and platform depend on localStorage/navigator and belong to the app. faceDetector is dropped.
- The repo-root schemas/ ALREADY EXISTS (it contains schemas/lumen-plugin.schema.json, written by `LUMEN_BLESS=1 cargo test -p lumen-plugin-manifest`). The data-file move has to account for it: no new folder is needed, but name clashes and .dockerignore rules (root .dockerignore currently only excludes backend/schemas/*) need checking.
- Test fixture tests-fixtures/test-samples/gradient.png (tonemap acceptance tests) and the Auto-Ton tests: the exporter must export decoded pixels, and there is no plan entry for how lumen-core tests read them (dev-dependency png, or a .bin exported by the TS side).
- There is no inventory entry for the exporter frontend/scripts/export-reference-vectors.ts itself. Still open: the runner (vitest-based, since there is no tsx/vite-node and imports are extensionless), the NaN/Inf/-0 encoding convention ({"$f64":"NaN"} or strings, which currently differs between groups), binary sidecars for 200x200/256x256 buffers, and fixture file naming per module.

## Widersprüche (Kritiker)

- ProcessVersion is defined three different ways. wire-types: serde_repr #[repr(u8)], no Default. tone: #[default] V2 with #[serde(try_from="u8", into="u8")]. state-profiles: Serialize_repr/Deserialize_repr. Define it once in adjustments, preferably WITHOUT Default, because a V2 default contradicts the edit-state rule (missing = V1).
- normalize_process_version has three signatures: Option<ProcessVersion> plus a _json(&Value) variant (wire-types), Option<&serde_json::Value> (tone), Option<ProcessVersion> (state). explicit_process_version also has three: Option<ProcessVersion>/_json (wire), Option<&Value> (tone), Option<u8> (state, AdjustmentsInput.process_version: Option<u8>). Pick one typed form plus one raw-JSON form, and type AdjustmentsInput.process_version consistently (Option<serde_json::Value> or a lenient enum) so that '2', 3 and true map to None like the TS `unknown` input.
- ToneCurve, ToneCurvePoint, TONE_CURVE_MIN/MAX_POINTS and is_tone_curve_identity are proposed in BOTH the wire-types and tone groups, and the default curve has two names (ToneCurve::identity() vs default_tone_curve()). The types and constants belong in adjustments, and tone_curve should only hold PreparedToneCurve/evaluate/lut.
- Two different smoothstep functions. In mask.ts (private) e1 <= e0 gives a step function (x<e0 ? 0 : 1). In tonemap.ts (exported) there is no special case, so equal edges give NaN. Keep them as two separate functions (mask::smoothstep_guarded vs tonemap::smoothstep) and do not merge them into a shared helper.
- NaN policy is not decided consistently. wire-types/mask want a shared NaN-propagating jsmath::max/min everywhere. tone/tone_curve want 'non-finite out of contract' plus f64::clamp. geometry wants an intentional deviation for crop_output_size (non-finite -> 0.05). analysis wants 'helper or document'. N1 needs ONE crate-wide policy, and the jsmath helpers must then be used consistently or not at all.
- jsmath::round as floor(x+0.5) (wire-types) is not exactly Math.round: for 0.49999999999999994, floor(x+0.5) = 1 while JS gives 0. Use r = x.floor(); if x - r >= 0.5 { r + 1 } else { r }, keeping -0 behaviour as needed. format_adjustment_value depends on it.
- Name clash on HslAxis. wire-types uses HslAxis for the struct with 8 channels and HslAxisKind for the enum hue/sat/lum, while state-profiles uses set_hsl_channel(axis: HslAxis, ...) as the enum.
- HistorySnapshot (state-profiles) derives Serialize/Deserialize but contains Vec<MaskInstance>. In the wire-types proposal MaskInstance/MaskShape/MaskId have NO serde derives, and the wire form is PresetMask without an id. Either drop serde from HistorySnapshot or give MaskInstance an explicit (non-wire) serde form.
- Time source: history proposes std::time::Instant (or a Millis newtype) plus an optional Clock trait, while store uses `now: Instant`. Instant cannot be built from JSON event scripts with tMs. Pick a u64 Millis newtype for both history and editor_state so the vector replay stays deterministic.
- Genre (suggestPreset) is described as 'wire/label keys'. In fact Editor.onApplySuggestion matches it against the preset NAME (list.find(p => p.name === genre)), i.e. the German default-preset names. The wire genre is PresetGenre with English slugs (portrait, landscape, ...) plus 'blackandwhite'/'other'. These are two separate Rust enums, and suggest_genre must not use PresetGenre.
- The WB gains 0.4/0.3: analysis proposes shared TEMP_GAIN/TINT_GAIN constants, tonemap uses the literals (tempK = temperature*0.4, tintK = tint*0.3), and neither group lists the constant on the other side. Define them in tonemap, use them in auto_adjust and the WB picker, and add them to TONEMAP_SHADER_CONSTANTS or a separate WGSL sync list (they are not among the 17 today).
- Crop naming: HistorySnapshot/EditorState use crop_rect (serialised as cropRect), while the wire ImageEditState/PresetGeometry use `crop` (nullable). The profile_groups base in store.ts builds {crop: state.cropRect}. The rename must be modelled explicitly (#[serde(rename="crop")] on the wire type), and the wire and editor types must not be mixed up.
- Spec vs. inventory on edit-groups.json: the spec says 'the backend no longer needs edit-groups.json'. The inventory (correctly) says that backend/app/profile_groups.py reads it at runtime and that the frontend Dockerfile/.dockerignore copy or whitelist it. The move to schemas/ therefore needs either a backend build-context change or a copy/symlink plus a sync test. The spec text has to be corrected.
- lumen-gpu ToneParams (f32 + process_version) vs lumen-core ToneParams (f64, no PV, serde). The tone group proposes a thin re-export (`pub use lumen_core::tonemap::ToneParams`), but the gpu type carries process_version and the core type does not. Use Uniforms::new(&ToneParams, ProcessVersion, size) and REMOVE the gpu type rather than re-exporting it under the same name.
- Mask factor helpers: mask.ts uses Math.max(0.001, ...) inside the factor (where Rust f64::max drops NaN), and tonemap recommends f64::clamp. Both live in the same crate, so the outcome depends on the single NaN policy above.

## Portier-Reihenfolge (Kritiker)

- 0. Prerequisites (can run in parallel): create the lumen-core crate (publish=false, deps serde, serde_json with float_roundtrip for dev, serde_repr, thiserror). Move the data files into the EXISTING schemas/ (adjustments.schema.json; lensfun/profiles.json; edit-groups.json only once the backend path or Docker question is settled). Fix the frontend/backend test paths and the Dockerfile. Write the exporter skeleton frontend/scripts/export-reference-vectors.ts (vitest runner, NaN/Inf/-0 encoding, binary sidecars).
- 1. util/jsmath: the crate-wide NaN policy, js_round, toFixed(2) formatting, and ValidationError/Validate trait.
- 2. adjustments: AdjustmentKey, ADJUSTMENTS (UI order), ProcessVersion (single type) plus normalize/explicit, HslChannel/HslAxis/HslAdjustments, ToneCurve/ToneCurvePoint types, the Adjustments wire struct, clamp/format/is_at_default, and the schema_sync test against schemas/adjustments.schema.json.
- 3. mask: PointUv, Linear/RadialMask, LocalAdjustments, limits, clamps, factors, MaskShape/MaskInstance/MaskId/MaskIdSource.
- 4. mask_serializer: PresetMask (tag type), validate_masks caps, masks_to_wire/wire_to_masks.
- 5. transform: CropRect, clamp, crop_output_size, uv matrix f64->f32, invert, update_crop_on_drag, CropHandle/AspectRatio. Then overlay_keys::nudge_delta.
- 6. lens: LensCorrection, gains, clamp_lens, distortion/vignette (optional TCA reference). Then lens_profile: include_str! of profiles.json, find_lens_profile, profile_to_correction.
- 7. tone_curve: PreparedToneCurve, tangents (Fritsch-Carlson in sequential order), evaluate, LUT. This depends on the types from step 2.
- 8. tonemap: constants (including TEMP/TINT_GAIN), sRGB, shoulder, display_transform, tone_stage PV1/PV2. Defer the Auto-Ton acceptance tests to step 10.
- 9. histogram: compute_histogram.
- 10. auto_adjust: analyze_pixels, compute_auto_tone/wb, wb_from_pixel (WB picker, extracted from Editor.tsx). Then add the 8 Auto-Ton tests from tonemap.test.ts.
- 11. auto_straighten: f32 rounding points, tie-break on the lowest bin, MIN_APPLY_CONFIDENCE.
- 12. suggest_preset: Genre (German preset names, NOT PresetGenre) and suggest_genre without faces. In parallel genre_label: PresetGenre slugs and labels.
- 13. edit_state wire types: ImageEditState (crop key, PV None -> V1 after deserialisation), PresetGeometry, CropRectWire/LensCorrectionWire aliasing to the core types, snake_case aliases only where Pydantic really has snake_case attributes.
- 14. profile_groups: include_str! of edit-groups.json, GROUPS, default_enabled_groups, merge_groups (explicit_process_version).
- 15. profile_yaml: ProfileFile, serialize (key order, lumenProfile: 1) and parse (YAML crate decision, error text 'Ungültige YAML-Datei.').
- 16. history: Millis-based debounce, MAX_HISTORY cap, the redo-overflow quirk.
- 17. editor_state (pure store reducer): every action with its snapshot/guard rules, apply_edit_state, apply_profile_groups, apply_masks caps. Depends on 2-6 and 13-16.
- 18. library wire types (ColorLabel, ImageFlag, ImageMetaPatch with three-state colorLabel, ImageSort, LibraryFilter) and then meta (labels, announce texts, next_grid_index).
- 19. library_keys: library_key_action, plus a new pure lighttable reducer extracted from pages/Library.tsx (onTileKey dispatch) for the h2b/h2c/h2d reducer tests.
- 20. zoom (anchor/scroll math) and optionally filter (filter_from/to-params semantics as a struct).
- 21. Follow-up in lumen-gpu: replace ToneParams/from_adjustments_json with lumen-core types, and add the WGSL<->core constant sync test (TM_*, HSL_*, LOCAL_CONTRAST_GAIN, TEMP/TINT_GAIN, MAX_*_MASKS).
