# N1 · lumen-core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** New crate `desktop/crates/lumen-core` contains the pure editor and library logic of the web frontend as Rust (no I/O, no GPU). Reference vectors exported from the TS code prove that it gives the same results.

**Architecture:** One module per TS module (algorithms, not code). The TS code stays the oracle: `frontend/scripts/vectors/` calls the real TS functions on fixed inputs and writes JSON to `desktop/crates/lumen-core/tests/fixtures/`. One Rust integration test per module replays these cases with a tolerance per type. Wire types are serde structs with the same camelCase format as today, so presets, edits and YAML stay compatible.

**Tech Stack:** Rust 1.100.0 (edition 2024), serde =1.0.229, serde_json =1.0.154 (+ `float_roundtrip`), thiserror =2.0.21, serde-saphyr =2.1.1 (YAML), vitest 5.0.5 as the runner for the exporter.

**Spec:** `docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md` (sections „lumen-core“ and „Teststrategie“).
**Inventory (normative for details):** `docs/superpowers/plans/2026-11-28-n1-core-inventory.md`. For each module it lists exports, constants with values, the edge semantics that must be kept, the TS tests and the risks. Every task names its section there. Read it before the first test step. If the inventory and the TS code disagree, the TS code wins.

## Global Constraints

- Desktop crates: versions pinned exactly as `=x.y.z` in `desktop/Cargo.toml` `[workspace.dependencies]`; `edition.workspace`, `license.workspace`, `publish = false`.
- Licence of `lumen-core`: workspace licence (AGPL-3.0-or-later WITH AdditionRef-Lumen-Plugin-Exception). New dependencies must pass `make -C desktop deny`.
- `processVersion` semantics stay exact: an edit without a version = 1, a preset without a version (`null`) leaves the image's version unchanged, new images = 2.
- Wire format camelCase, field names exactly as today. No snake_case aliases for Adjustments/Mask (the inventory, wire-types risk 16, says Pydantic does not accept them either).
- Code comments in German without umlauts. User-visible strings (labels, tooltips, error texts, screen-reader texts) are copied byte for byte from TS, with real umlauts and `–`.
- Test names in German without umlauts (`belichtung_wird_geklemmt`).
- Test runs: a single `cargo test -p lumen-core --test <x>` locally (< 30 s) is fine; `make -C desktop ci` and `./ci.sh` only on testbox through `tb-run` (see CLAUDE.md).
- `make -C desktop ci` stays green after every task (fmt, clippy `-D warnings`, test, deny).

## Builder rulings (Manuel can overrule)

1. **Data files stay where they are in N1.** The spec moves them to `schemas/`, but `backend/app/profile_groups.py` reads `backend/schemas/edit-groups.json` at runtime, and `frontend/Dockerfile`/`.dockerignore` copy it and `infra/lensfun/profiles.json`. Moving them would break the web prod build, which keeps running until the web is switched off. `lumen-core` reads `backend/schemas/edit-groups.json`, `backend/schemas/adjustments.schema.json` and `infra/lensfun/profiles.json` with `include_str!` from where they are. The move happens together with the web shutdown (N9). Cost: four `include_str!` paths change later.
2. **JS number semantics in one place.** `src/js.rs` (`pub(crate)`) provides `max`/`min` (NaN propagates like `Math.max`), `round` (like `Math.round`, ties toward +∞, -0 kept), `to_fixed(x, digits)` (like `Number.prototype.toFixed`) and `fmt_number(x)` (like `String(x)`). Every port uses `js::max`/`js::min` where TS calls `Math.max`/`Math.min`. Do not use `f64::max`.
3. **f64 by default, f32 only where TS stores into a `Float32Array`** (UV matrices in `transform`, bins and luminance in `auto_straighten`).
4. **One `ProcessVersion`** in `adjustments`: `enum ProcessVersion { V1 = 1, V2 = 2 }`, serde as the number 1|2 (`#[serde(try_from = "u8", into = "u8")]`), **no `Default`**. `Adjustments.process_version: Option<ProcessVersion>`.
5. **No editor store in N1.** The full reducer (`EditorState`, all setters) comes with the editor UI in N3. N1 ports `history` (generic `History<S>`) plus the wire type `ImageEditState` with `normalized()`, which `profile_groups` needs.
6. **`float16.ts` and `rawPixels.ts` are not ported again.** `lumen-gpu/src/half.rs` and `lumen-raw/src/downscale.rs` already have them. A second copy would drift apart.
7. **No lighttable reducer in N1.** `reduce_library_key` with surfaces (grid/list/loupe) has no TS oracle; it is spread across components. It comes with N7. N1 ports `library_key_action`, `meta`, `next_grid_index`, `zoom` and `filter`.
8. **YAML through `serde-saphyr =2.1.1`.** Parse into `serde_json::Value` first, then run the TS checks in TS order, then convert to typed structs. If the cross-compat test in Task 12 fails with serde-saphyr's emitter, switch to `yaml_serde =0.10.7` and ledger it.
9. **Strict where the backend used to validate.** The desktop has no backend in the loop. `ProfileFile`/`ImageEditState` are typed and run `Validate` (Pydantic ranges). Pydantic coerced `"1.5"` and `true`; serde rejects them with a clear error and never panics (Review Focus 1).
10. **Keep known quirks of the original, do not fix them:** `EOS R` matches `EOS RP`/`Rebel`, `update_crop_on_drag` does not keep the aspect ratio exactly, the redo overflow in `history`, and the strict `<` segment search in `tone_curve`. Each fix would have to land in TS and Rust together.
11. **`suggest_preset::Genre` = the German preset names** (`Portrait`, `Landschaft`, …). The app matches against `preset.name`; this is not `PresetGenre`.
12. **Exporter under vitest** (no tsx/vite-node in the repo): `frontend/vitest.vectors.config.ts`, `pnpm vectors` writes, `LUMEN_VECTORS_CHECK=1 pnpm vectors` compares with the committed fixtures and fails on drift. `ci.sh` runs the check mode in the frontend gate.
13. **Fixture budget ≤ 2 MB in total.** Pixel buffers up to 64×64 go into the JSON as base64. Larger analysis inputs (200×200, 256×256) go as `.rgba` sidecars (raw RGBA8). Never regenerate synthetic images in Rust.
    - **13a (Task 8, recorded in the Task 8 review):** the 6 analysis sidecars are **80×80**, not 200×200 (`SIDE = 80` in `scripts/vectors/analysis.ts`, 25 600 bytes each). Why: at Task 8 the fixtures already held ~1.8 MB, and 6 × 160 000 bytes would have broken the budget. `analyzePixels` does not depend on the image size (`ANALYSIS_SIZE = 200` only sets the canvas downscale in the DOM wrapper), so 80×80 exercises the same code paths, including the 6.25 % blown rows of the trim case. The sidecar cases carry `width`/`height`; `tests/analysis.rs` `beilagen_groesse_wie_angegeben` pins 80×80 and the byte length. Cost if wrong: an effect that only shows at 200×200 (none known: quantiles walk a 256-bin histogram, means are plain sums) would go untested; switching back means `SIDE = 200` plus ~800 KB more fixtures.
    - **13b (budget for Task 9+):** the budget stays at 2 MiB and is now a test: `tests/fixture_budget.rs` `fixtures_im_budget` fails above 2 097 152 bytes. After Task 8 the fixtures hold ~1.85 MB, so about **250 KB are left for Tasks 9–14**. Task 9 cannot use raw sidecars: `analyzeStraightenAngle` needs exactly 256×256 (shorter buffers return `null`), and 8 × 262 144 bytes are 2 MiB on their own. Task 9 therefore writes its sidecars as **PNG (RGBA8, lossless)**: the TS exporter encodes them with `node:zlib` `deflateSync` + `crc32` (IHDR/IDAT/IEND, filter 0), the Rust test decodes them with `png =0.18.1`, which is already in `[workspace.dependencies]` (add it to `lumen-core` `[dev-dependencies]` only). Synthetic horizons compress to a few KB each. Tasks 10–14 are JSON-only and small. If the budget test still fails, shrink the largest JSON fixtures first (`transform.json` 382 KB, `tone_curve.json` 317 KB, `tonemap.json` 253 KB: fewer grid samples per case, same `fn` coverage) instead of raising the budget; raising it needs Manuel.

## Review Focus

1. **Web-exported YAML/JSON with values Pydantic accepted** (`exposure: "0.5"`, `processVersion: 1.0`, extra keys). Expected: `Err` with a German message, never a panic. Pinned in Task 12 `fremde_werte_geben_fehler_statt_panik`.
2. **Non-finite slider values** (NaN/±∞ from a drag or a broken file). Expected: same result as TS (`clamp_adjustment` NaN → default). Pinned in Task 2 through vectors with `"NaN"`/`"Infinity"`.
3. **Odd pixel buffers** (length 0, not a multiple of 4, 1×1). Expected: `None`/`Err`, no panic, no garbage. Pinned in Task 8 `leere_und_schiefe_puffer`.
4. **Too many masks in a loaded edit** (5 linear). Expected: like TS `applyMasks` (first 4 of each kind), plus `validate_masks` reports the overflow. Pinned in Task 3 `zu_viele_masken`.
5. **Tone curve with duplicate x, 8 points, zigzag.** Expected: bit-identical LUT to TS. Pinned in Task 6 through vectors `kurve_doppelte_x` and `kurve_zickzack`.

---

## Fixture format (shared by all tasks)

```json
{ "generator": "frontend/scripts/vectors", "module": "<module>",
  "cases": [ { "fn": "<tsFunctionName>", "name": "<what>", "input": { }, "output": null } ] }
```

Numbers are JSON numbers; `NaN`, `Infinity`, `-Infinity` and `-0` are strings `"NaN"`, `"Infinity"`, `"-Infinity"`, `"-0"` (TS replacer `encodeNum`, Rust `common::num`). `Float32Array` → plain array. Ids from `newMaskId` are replaced by `"m0"`, `"m1"`, … in order of appearance.

Tolerances (`common::assert_close`): integer and string outputs exact; f64 from `+ - * /` `1e-12` absolute; f64 through `pow`/`exp2`/`log2`/`sin`/`cos`/`atan2` `1e-9` relative; f32 outputs `1e-6`. A test compares **every** case of a `fn` and asserts that the count is > 0 (no hollow test).

---

### Task 1: Crate, JS semantics, vector harness on both sides

**Files:**
- Create: `desktop/crates/lumen-core/Cargo.toml`, `src/lib.rs`, `src/js.rs`, `tests/common/mod.rs`, `tests/js.rs`
- Create: `frontend/vitest.vectors.config.ts`, `frontend/scripts/vectors/run.vectors.ts`, `frontend/scripts/vectors/encode.ts`, `frontend/scripts/vectors/js.ts`
- Modify: `desktop/Cargo.toml` (workspace dep `lumen-core = { path = "crates/lumen-core" }`, `serde_json` with `features = ["float_roundtrip"]`), `frontend/package.json` (script `"vectors": "vitest run -c vitest.vectors.config.ts"`), `frontend/tsconfig.json` (`include` + `"scripts"`), `frontend/tsconfig.node.json` (`include` + `"vitest.vectors.config.ts"`), `ci.sh` (frontend gate: `LUMEN_VECTORS_CHECK=1 pnpm vectors`)
- Test: `desktop/crates/lumen-core/tests/js.rs`

**Interfaces:**
- Produces (TS): `encodeNum(x: number): number | string`, `writeFixture(module: string, cases: Case[]): void` (writes to `../desktop/crates/lumen-core/tests/fixtures/<module>.json`, or compares under `LUMEN_VECTORS_CHECK=1` and throws `Referenzvektoren veraltet: <module>`), `type Case = { fn: string; name: string; input: unknown; output: unknown }`. `run.vectors.ts` holds one `test("Referenzvektoren", …)` that calls every `scripts/vectors/<module>.ts` (`export function cases(): Case[]`).
- Produces (Rust, `tests/common/mod.rs`): `struct Fixture { module: String, cases: Vec<Case> }`, `struct Case { r#fn: String, name: String, input: Value, output: Value }`, `fn load(module: &str) -> Fixture` (via `include_str!` macro `fixture!("<module>")`), `fn cases<'a>(f: &'a Fixture, fn_name: &str) -> Vec<&'a Case>` (panics if empty), `fn num(v: &Value) -> f64`, `fn assert_close(actual: f64, expected: f64, eps: f64, ctx: &str)` (NaN == NaN, -0 ≠ +0 only when `expected` is `"-0"`).
- Produces (Rust, `src/js.rs`, `pub(crate)`, re-exported as `#[doc(hidden)] pub mod js` for the tests): `fn max(a: f64, b: f64) -> f64`, `fn min(a: f64, b: f64) -> f64`, `fn round(x: f64) -> f64`, `fn to_fixed(x: f64, digits: u32) -> String`, `fn fmt_number(x: f64) -> String`.

- [ ] **Step 1: Write `frontend/scripts/vectors/js.ts`** with cases for `Math.max`/`Math.min` (pairs with NaN, ±0, ±∞), `Math.round` (`-50.5`, `-0.4`, `0.49999999999999994`, `2.5`, `-2.5`, `1e21`), `toFixed(2)` (`0.125`, `-0.125`, `1.005`, `-0`, `-0.001`, `1e21`, NaN) and `String(x)` (`-0`, `0.1+0.2`, `1e21`, `1e-7`, `123456789012345680000`).
- [ ] **Step 2: Write config, runner, `encode.ts`, the package.json script and the tsconfig includes. Run `cd frontend && pnpm vectors`.**
  Expected: `desktop/crates/lumen-core/tests/fixtures/js.json` exists; `pnpm lint` and `pnpm exec tsc -b --noEmit` stay green.
- [ ] **Step 3: Write the failing test `tests/js.rs`**: `max_min_wie_js`, `round_wie_js`, `to_fixed_wie_js`, `zahl_als_text_wie_js`. Each iterates `cases(&f, "<fn>")` and compares exactly (strings) or with `assert_close(…, 0.0, …)`.
- [ ] **Step 4: Run `cd desktop && cargo test -p lumen-core --test js`.** Expected: FAIL (crate/`js` missing).
- [ ] **Step 5: Create the crate and implement `src/js.rs`.** `round`: `let r = x.floor(); if x - r >= 0.5 { r + 1.0 } else { r }`, keeping -0 for `-0.5 < x <= -0`. `to_fixed`: decimal expansion of the exact binary value (ties round up away from zero as in ECMA-262 `toFixed`, n ≥ 1e21 → `fmt_number`). `fmt_number`: ECMA-262 Number::toString (shortest round-trip, exponent from 1e21 and below 1e-6, `-0` → `"0"`).
- [ ] **Step 6: Run `cargo test -p lumen-core --test js`.** Expected: PASS, 4 tests.
- [ ] **Step 7: Check the drift gate:** change a value in `js.json` by hand, run `cd frontend && LUMEN_VECTORS_CHECK=1 pnpm vectors`. Expected: FAIL `Referenzvektoren veraltet: js`. Undo the change, run again: PASS.
- [ ] **Step 8: Commit** `feat(core): lumen-core-Crate, JS-Zahlensemantik, Referenzvektor-Harness`

### Task 2: `adjustments` — slider types, ProcessVersion, HSL, curve types, schema sync

**Inventory:** `frontend/src/editor/adjustments.ts`, `backend/schemas/adjustments.schema.json`, `backend/app/schemas.py`.

**Files:**
- Create: `src/adjustments.rs`, `src/validate.rs`, `frontend/scripts/vectors/adjustments.ts`, `tests/adjustments.rs`, `tests/schema_sync.rs`

**Interfaces:**
- Produces: `enum AdjustmentKey` (14 variants, serde camelCase; `ALL: [Self; 14]` in UI order; `wire_name()`, `from_wire()`, `definition()`), `enum AdjustmentGroup { Licht, Farbe, Detail }` with `label()`, `struct AdjustmentDefinition { key, label, group, min, max, step, default, tooltip }`, `static ADJUSTMENTS: [AdjustmentDefinition; 14]`, `fn adjustments_by_group() -> [(AdjustmentGroup, Vec<&'static AdjustmentDefinition>); 3]`, `fn clamp_adjustment(AdjustmentKey, f64) -> f64`, `fn is_at_default(AdjustmentKey, f64) -> bool`, `fn format_adjustment_value(AdjustmentKey, f64) -> String`.
- Produces: `enum ProcessVersion` (ruling 4), `CURRENT_PROCESS_VERSION`, `LEGACY_PROCESS_VERSION`, `fn normalize_process_version(Option<ProcessVersion>) -> ProcessVersion`, `fn normalize_process_version_json(&serde_json::Value) -> ProcessVersion` (number == 2 → V2), `fn explicit_process_version_json(&serde_json::Value) -> Option<ProcessVersion>` (number 1|2).
- Produces: `enum HslChannel` (8, lowercase, `ALL`, `index()`), `enum HslAxisKind { Hue, Saturation, Luminance }`, `struct HslAxis` (8 × f64, `get`/`set`), `struct HslAdjustments { hue, saturation, luminance }`, `fn is_hsl_neutral(Option<&HslAdjustments>) -> bool`, `struct ToneCurvePoint { x, y }`, `struct ToneCurve { points }` with `identity()`, `TONE_CURVE_MIN_POINTS = 2`, `TONE_CURVE_MAX_POINTS = 8`, `fn is_tone_curve_identity(Option<&ToneCurve>) -> bool`, constants `HSL_SIGMA`, `HSL_HUE_GAIN`, `HSL_LUM_GAIN`, `LOCAL_CONTRAST_GAIN`.
- Produces: `struct Adjustments` (14 × f64 with field-level `#[serde(default)]`, `process_version: Option<ProcessVersion>`, `hsl: Option<HslAdjustments>`, `tone_curve: Option<ToneCurve>`, `deny_unknown_fields`, field order = wire order) with `new_image()` (PV `Some(V2)`), `get`/`set(AdjustmentKey)`.
- Produces (`src/validate.rs`): `trait Validate { fn validate(&self) -> Result<(), ValidationError>; }`, `enum ValidationError { OutOfRange { field: String, value: f64, min: f64, max: f64 }, NotFinite { field: String }, ToneCurvePointCount(usize), ToneCurveUnsorted, TooManyMasks { kind: Option<MaskKind>, got: usize, max: usize } }` (German `#[error]` texts; `MaskKind` added in Task 3, until then the variant is `TooManyMasks { kind: Option<&'static str>, … }`, and Task 3 replaces the type).

- [ ] **Step 1: Write `scripts/vectors/adjustments.ts`**: `clampAdjustment` and `isAtDefault` for every key × {min−1, min, 0, max, max+1, NaN, ±Infinity, 1e-5}; `formatAdjustmentValue` for every key × {0, -0, 0.125, -0.125, 0.005, -0.505, 0.29, 1, -1, NaN}; `normalizeProcessVersion`/`explicitProcessVersion` for {undefined, null, 1, 2, 2.0, 3, "2", true}; `isHslNeutral` (null, neutral, one channel 1e-4, 1.0001e-4, NaN); `isToneCurveIdentity` (null, identity, 3 points, 1e-5 offset); `defaultAdjustments`; `adjustmentsByGroup` (keys per group).
- [ ] **Step 2: Run `pnpm vectors`.** Expected: `adjustments.json`.
- [ ] **Step 3: Write the failing tests.** `tests/adjustments.rs`: `klemmen_wie_ts`, `standardwert_wie_ts`, `anzeige_wie_ts`, `prozessversion_wie_ts`, `hsl_neutral_wie_ts`, `kurve_identitaet_wie_ts`, `standard_fuer_neues_bild` (`new_image()` serialises to the same JSON as `defaultAdjustments()`), `gruppen_reihenfolge`, `wire_rundreise` (`{"exposure":0.5}` → struct → JSON has all 17 keys, `processVersion: null`; `{"noise_reduction":0}` → Err). `tests/schema_sync.rs`: `schema_passt_zu_struct` (property names == serde names, `minimum`/`maximum`/`default` per scalar == `ADJUSTMENTS`, HSL keys == `HslChannel::ALL`, curve `minItems`/`maxItems` == 2/8), reading the schema with `include_str!("../../../../backend/schemas/adjustments.schema.json")`.
- [ ] **Step 4: Run `cargo test -p lumen-core --test adjustments --test schema_sync`.** Expected: FAIL (module missing).
- [ ] **Step 5: Implement `src/adjustments.rs` and `src/validate.rs`** following the inventory. Labels and tooltips verbatim. `Validate for Adjustments` uses the Pydantic ranges (inventory `schemas.py`), finite values only.
- [ ] **Step 6: Run the same command.** Expected: PASS.
- [ ] **Step 7: Commit** `feat(core): adjustments, Prozessversion, HSL, Kurven-Typen, Schema-Sync`

### Task 3: `mask` and `mask_serializer`

**Inventory:** `mask.ts`, `maskSerializer.ts`.

**Files:** Create `src/mask.rs`, `src/mask_serializer.rs`, `scripts/vectors/mask.ts`, `tests/mask.rs`.

**Interfaces:**
- Produces: `struct PointUv { u, v }`, `struct LinearMask { p1, p2, feather }`, `struct RadialMask { center, rx, ry, feather }` (both with `Default` = TS default masks), `struct LocalAdjustments { exposure, contrast, saturation, temperature }`, `enum LocalAdjKey` with `limits()`, `MAX_LINEAR_MASKS = 4`, `MAX_RADIAL_MASKS = 4`, `MAX_TOTAL_MASKS = 8`, `enum MaskKind { Linear, Radial }`, `enum MaskShape { Linear(LinearMask), Radial(RadialMask) }` with `kind()` and `factor(PointUv) -> f64`, `struct MaskId(pub String)`, `struct MaskInstance { id, shape, local_adj }`, `trait MaskIdSource { fn next_id(&mut self) -> MaskId; }`, `struct CountingIds` (`m0`, `m1`, … for tests and vectors), `fn clamp_radius`, `fn clamp_feather`, `fn clamp_uv`, `fn clamp_local_adjustment(LocalAdjKey, f64)`, `fn compute_linear_mask_factor(&LinearMask, PointUv) -> f64`, `fn compute_radial_mask_factor(&RadialMask, PointUv) -> f64`, private `smoothstep_guarded` (e1 <= e0 → step).
- Produces: `enum PresetMask` (serde `tag = "type"`, lowercase, `{ mask, localAdj }`, `deny_unknown_fields`) with `kind()` and `Validate`, `fn masks_to_wire(&[MaskInstance]) -> Vec<PresetMask>`, `fn wire_to_masks(&[PresetMask], &mut impl MaskIdSource) -> Vec<MaskInstance>` (caps like TS: first 4 of each kind), `fn validate_masks(&[PresetMask]) -> Result<(), ValidationError>`. In `validate.rs`, `TooManyMasks.kind` now becomes `Option<MaskKind>`.

- [ ] **Step 1: Vectors** `mask.ts`: factors on a 9×9 UV grid for 6 masks (feather 0, 0.5, 1; rx = 0.02; p1 == p2), clamps including NaN/±∞, `masksToWire`/`wireToMasks` round trips (ids normalised), a wire input with 5 linear + 1 radial masks.
- [ ] **Step 2: Failing tests** `faktoren_wie_ts`, `klemmen_wie_ts`, `wire_rundreise_wie_ts`, `zu_viele_masken` (wire with 5 linear: `wire_to_masks` gives 4 linear + 1 radial like TS; `validate_masks` → `Err(TooManyMasks { kind: Some(Linear), got: 5, max: 4 })`), `unbekannter_typ_abgelehnt` (`{"type":"brush",…}` → serde error).
- [ ] **Step 3: Run `cargo test -p lumen-core --test mask`.** Expected: FAIL.
- [ ] **Step 4: Implement.** `js::max(0.001, …)` exactly where TS has `Math.max(0.001, …)`.
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Masken und Masken-Wireformat`

### Task 4: `transform` and `overlay_keys`

**Inventory:** `transform.ts`, `frontend/src/editor/overlayKeys.ts` (critic: only `nudgeDelta`, `NUDGE_STEP = 0.01`, `NUDGE_STEP_LARGE = 0.05`).

**Files:** Create `src/transform.rs`, `src/overlay_keys.rs`, `scripts/vectors/transform.ts`, `tests/transform.rs`.

**Interfaces:**
- Produces: `struct CropRect { x0, y0, x1, y1 }` (Default 0,0,1,1, serde camelCase) with `is_identity()`, `DEFAULT_MIN_CROP_SIZE = 0.05`, `fn clamp_crop_rect(CropRect, min_size: f64) -> CropRect`, `struct PixelSize { width: u32, height: u32 }`, `fn crop_output_size(u32, u32, &CropRect) -> PixelSize`, `type UvMat3 = [f32; 9]` (column-major), `IDENTITY_MAT3`, `fn uv_transform_matrix(&CropRect, angle: f64, aspect: f64) -> UvMat3` (computes in f64, stores as `f32` at the end), `fn apply_uv(&UvMat3, f64, f64) -> (f64, f64)`, `fn invert_uv_transform(&UvMat3) -> UvMat3`, `enum CropHandle { Nw, N, Ne, E, Se, S, Sw, W }`, `enum AspectRatio { Free, Square, R3x2, R4x3, R16x9 }` (serde `"free"`, `"1:1"`, `"3:2"`, `"4:3"`, `"16:9"`) with `value()`, `struct CropDrag { current, handle, dx, dy, aspect, image_aspect }`, `fn update_crop_on_drag(&CropDrag) -> CropRect`.
- Produces: `struct NudgeKey { key: String, shift: bool }`, `fn nudge_delta(&NudgeKey) -> Option<(f64, f64)>`, `NUDGE_STEP`, `NUDGE_STEP_LARGE`.

- [ ] **Step 1: Vectors**: `clampCropRect` (inverted, zero size, NaN), `cropOutputSize` (3:2 and 2:3 images × 4 crops), matrices for 5 crops × angles {0, ±0.1, ±10°} × aspect {1, 1.5, 0.5625} with `forwardUv`/`invertUvTransform` on 9 points, `updateCropOnDrag` for all 8 handles × 5 ratios × 2 drags, `nudgeDelta` for arrow keys ± Shift and a non-arrow key.
- [ ] **Step 2: Failing tests** `zuschnitt_klemmen_wie_ts`, `ausgabegroesse_wie_ts`, `matrix_wie_ts` (f32 tolerance), `umkehr_wie_ts`, `ziehen_wie_ts`, `pfeiltasten_wie_ts`.
- [ ] **Step 3: Run `cargo test -p lumen-core --test transform`.** Expected: FAIL.
- [ ] **Step 4: Implement** (ruling 3 for f32; ruling 10, do not „fix“ the drag).
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Zuschnitt, UV-Transform, Pfeiltasten-Schritte`

### Task 5: `lens` and `lens_profile`

**Inventory:** `lens.ts`, `lensProfile.ts`, `infra/lensfun/profiles.json`.

**Files:** Create `src/lens.rs`, `src/lens_profile.rs`, `scripts/vectors/lens.ts`, `tests/lens.rs`.

**Interfaces:**
- Produces: `struct LensCorrection { distortion, vignette, tca_r, tca_b }` (serde camelCase `tcaR`/`tcaB`, Default 0), `DISTORTION_GAIN = 0.4`, `VIGNETTE_GAIN = 2.0`, `TCA_GAIN = 0.05`, `fn clamp_lens(LensCorrection) -> LensCorrection`, `fn apply_distortion(u, v, distortion) -> (f64, f64)`, `fn vignette_multiplier(u, v, vignette) -> f64`.
- Produces: `struct LensProfile` (fields as in the inventory), `fn profiles() -> &'static [LensProfile]` (`LazyLock`, `include_str!("../../../../infra/lensfun/profiles.json")`), `enum LookupReason { Matched, NoMake, NoModel, NoMatch }`, `struct LookupResult<'a> { profile: Option<&'a LensProfile>, reason }`, `fn find_lens_profile<'a>(make: Option<&str>, model: Option<&str>, focal_len: Option<f64>, profiles: &'a [LensProfile]) -> LookupResult<'a>`, `fn profile_to_correction(&LensProfile) -> LensCorrection`.

- [ ] **Step 1: Vectors**: clamps (NaN, out of range), distortion/vignette on a 9×9 grid × 5 strengths, `findLensProfile` for every profile in the corpus with focal_min/mid/max, plus `""`, `undefined`, an unknown make, `EOS RP`, `EOS Rebel T7` and focal NaN.
- [ ] **Step 2: Failing tests** `linse_klemmen_wie_ts`, `verzeichnung_wie_ts`, `vignette_wie_ts`, `profil_suche_wie_ts` (id and reason equal), `alle_profile_laden` (count == `profiles.json`).
- [ ] **Step 3: Run `cargo test -p lumen-core --test lens`.** Expected: FAIL.
- [ ] **Step 4: Implement** (ruling 10: `EOS R` substring stays).
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Linsenkorrektur und Objektivprofile`

### Task 6: `tone_curve`

**Inventory:** `toneCurve.ts` and the tone group risks 28–30.

**Files:** Create `src/tone_curve.rs`, `scripts/vectors/tone_curve.ts`, `tests/tone_curve.rs`.

**Interfaces:**
- Consumes: `ToneCurve`, `ToneCurvePoint` (Task 2).
- Produces: `TONE_CURVE_LUT_SIZE = 256`, `struct PreparedToneCurve<'a>` with `new(&'a ToneCurve)`, `evaluate(f64) -> f64`, `lut() -> [u8; 256]`, `fn evaluate_tone_curve(&ToneCurve, f64) -> f64`, `fn compute_tone_curve_lut(&ToneCurve) -> [u8; 256]` (empty point list → identity ramp, a documented deviation because TS throws), `pub(crate) fn tangents(&[ToneCurvePoint]) -> Vec<f64>`.

- [ ] **Step 1: Vectors**: LUT and `evaluate` on 1 001 x values for identity, S-curve, 8 points, `kurve_doppelte_x` (`[0,0],[0.5,0.2],[0.5,0.8],[1,1]`), `kurve_zickzack` (8 points alternating 0.1/0.9), a sign change (from `core-toneCurve-signchange.test.ts`), x outside [0,1].
- [ ] **Step 2: Failing tests** `lut_bitgleich_wie_ts` (exact; if a single byte flips, see the inventory: ±1 only on that entry, and log the number of such entries), `auswerten_wie_ts`, `tangenten_wie_ts`, `leere_kurve_ist_identitaet`.
- [ ] **Step 3: Run `cargo test -p lumen-core --test tone_curve`.** Expected: FAIL.
- [ ] **Step 4: Implement.** The Fritsch-Carlson pass runs sequentially in TS order, with the strict `<` segment search.
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Tonkurve (monotone Hermite, LUT 256)`

### Task 7: `tonemap` plus WGSL constant sync

**Inventory:** `tonemap.ts`, and the tone group entry on `develop.wgsl`.

**Files:** Create `src/tonemap.rs`, `scripts/vectors/tonemap.ts`, `tests/tonemap.rs`, `tests/wgsl_sync.rs`.

**Interfaces:**
- Consumes: `Adjustments`, `ProcessVersion` (Task 2).
- Produces: `type Rgb = [f64; 3]`, the 17 `TM_*` constants as `pub const f64` with exact literals, `TONEMAP_SHADER_CONSTANTS: [(&str, f64); 17]`, `TEMP_GAIN = 0.4`, `TINT_GAIN = 0.3`, `struct ToneParams { exposure, contrast, highlights, shadows, whites, blacks, temperature, tint }` with `NEUTRAL` and `from_adjustments(&Adjustments)`, `fn srgb_to_linear`, `fn linear_to_srgb`, `fn smoothstep` (without special case, like TS), `fn luminance(Rgb)`, `fn shoulder(f64)`, `fn tone_range_ev(f64, &ToneParams)`, `fn display_transform(Rgb) -> Rgb`, `fn tone_stage(Rgb, &ToneParams, ProcessVersion) -> Rgb`.

- [ ] **Step 1: Vectors**: `toneStage` for 64 colours (grey ramp, primaries, near-white, near-black) × 12 parameter sets × PV1/PV2. Also `srgbToLinear`/`linearToSrgb`/`shoulder`/`displayTransform` on 257 values.
- [ ] **Step 2: Failing tests.** `tests/tonemap.rs`: `tonstufe_wie_ts` (tolerance 1e-9 relative), `hilfsfunktionen_wie_ts`, `pv1_bleibt_pv1`. `tests/wgsl_sync.rs`: `konstanten_wie_wgsl` reads `include_str!("../../lumen-gpu/src/shaders/develop.wgsl")`. For every entry of `TONEMAP_SHADER_CONSTANTS`, plus `TEMP_GAIN`, `TINT_GAIN`, `HSL_*`, `LOCAL_CONTRAST_GAIN` and `MAX_*_MASKS`, the WGSL holds the value as a literal. The test has a table `(core_name, wgsl_name)`; when a constant is missing from the WGSL so far (N2 brings it), the table marks it as `pending` and the test asserts that it is really missing, so it fails as soon as N2 adds it and the table has to be updated.
- [ ] **Step 3: Run `cargo test -p lumen-core --test tonemap --test wgsl_sync`.** Expected: FAIL.
- [ ] **Step 4: Implement.**
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Ton-Stufe PV1/PV2 und WGSL-Konstantenabgleich`

### Task 8: `histogram` and `auto_adjust` (incl. WB pipette)

**Inventory:** `histogram.ts`, `autoAdjust.ts`; critic entry on the WB pipette (`pages/Editor.tsx` ~970–1003).

**Files:** Create `src/histogram.rs`, `src/auto_adjust.rs`, `scripts/vectors/analysis.ts`, `tests/analysis.rs`, sidecars `tests/fixtures/analysis-*.rgba`.

**Interfaces:**
- Consumes: `Adjustments`, `TEMP_GAIN`, `TINT_GAIN`.
- Produces: `HISTOGRAM_BIN_COUNT = 64`, `struct HistogramBins { r, g, b: Vec<u32>, max: u32 }`, `enum HistogramError { InvalidBinCount(usize), NotRgba { len: usize } }`, `fn compute_histogram(&[u8], bin_count: usize) -> Result<HistogramBins, HistogramError>`.
- Produces: `ANALYSIS_SIZE = 200`, `struct HistogramStats { p005, p500, p995, mean_r, mean_g, mean_b, trimmed_mean_r, trimmed_mean_g, trimmed_mean_b }`, `fn analyze_pixels(&[u8]) -> Option<HistogramStats>` (`None` for length 0 or not a multiple of 4), `struct AutoTone { exposure, whites, blacks, contrast: Option<f64> }` with `apply_to(&mut Adjustments)`, `fn compute_auto_tone(&HistogramStats, &Adjustments) -> AutoTone`, `struct AutoWb { temperature, tint }` with `apply_to`, `fn compute_auto_wb(&HistogramStats, &Adjustments) -> AutoWb`, `fn wb_from_pixel(rgb: [u8; 3], current: &Adjustments) -> AutoWb` (pipette: adds to the current value and clamps, like Editor.tsx).

- [ ] **Step 1: Vectors**: histograms of 4 synthetic 64×64 images (base64); `analyzePixels` + `computeAutoTone` + `computeAutoWb` on 6 images of 80×80 (ruling 13a; sidecars: dark, bright, low contrast, colour cast, gradient from `tests-fixtures/test-samples/gradient.png` decoded in TS, noise); the pipette formula as a TS copy of the Editor.tsx lines, documented in the vector file as an oracle copy (no module exists), × 8 pixels; the 8 Auto-Ton acceptance cases from `tonemap.test.ts` as stats → adjustments.
- [ ] **Step 2: Failing tests** `histogramm_wie_ts`, `statistik_wie_ts`, `auto_ton_wie_ts`, `auto_wb_wie_ts`, `pipette_wie_ts`, `leere_und_schiefe_puffer` (length 0, 5, 1×1: `analyze_pixels` → `None` or stats like TS for 1×1; `compute_histogram(&[1,2,3], 64)` → `Err(NotRgba{len:3})`; `bin_count` 0 and 257 → `Err(InvalidBinCount)`; no panic).
- [ ] **Step 3: Run `cargo test -p lumen-core --test analysis`.** Expected: FAIL.
- [ ] **Step 4: Implement** (division order like TS: `sum / n / 255`).
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Histogramm, Auto-Ton, Auto-WB, WB-Pipette`

### Task 9: `auto_straighten`

**Inventory:** `autoStraighten.ts` and analysis risks 50–54.

**Files:** Create `src/auto_straighten.rs`, `scripts/vectors/straighten.ts`, `tests/straighten.rs`, sidecars `tests/fixtures/straighten-*.png` (ruling 13b). Modify `crates/lumen-core/Cargo.toml` (`png.workspace = true` under `[dev-dependencies]`).

**Interfaces:**
- Produces: `ANALYSIS_SIZE = 256`, `MAX_TILT_DEG = 10.0`, `BIN_DEG = 0.5`, `BIN_COUNT = 40`, `MIN_APPLY_CONFIDENCE = 0.15`, `struct StraightenResult { angle_rad, confidence, edge_pixels: u32 }`, `fn analyze_straighten_angle(&[u8]) -> Option<StraightenResult>`.

- [ ] **Step 1: Vectors**: 8 synthetic 256×256 images as PNG sidecars `straighten-*.png` (ruling 13b; horizon at −8°, −2°, 0°, +0.25°, +3°, +9.9°, no edges, two competing horizons with equal weight).
- [ ] **Step 2: Failing tests** `winkel_wie_ts` (angle 1e-9, `edge_pixels` and peak bin exact; if `atan2` moves a sample across a bin edge, assert the same peak bin and `edge_pixels` within ±2, and log it), `gleichstand_niedrigster_bin`, `ohne_kanten_none`.
- [ ] **Step 3: Run `cargo test -p lumen-core --test straighten`.** Expected: FAIL.
- [ ] **Step 4: Implement** (luminance and bins `f32`, sums `f64`, loop y outer x inner, explicit loop for the peak: the lowest index wins).
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Auto-Begradigen`

### Task 10: `suggest_preset` and `genre_label`

**Inventory:** `suggestPreset.ts`; critic entry `genreLabel.ts`.

**Files:** Create `src/suggest_preset.rs`, `src/genre_label.rs`, `scripts/vectors/suggest.ts`, `tests/suggest.rs`.

**Interfaces:**
- Consumes: `HistogramStats` (Task 8).
- Produces: `enum Genre { Portrait, Landschaft, Stadt, Natur, Tiere, Sport }` (serde = variant names, ruling 11), `struct SuggestionInput { focal_len: Option<f64>, mean_r, mean_g, mean_b, p500 }` with `from_stats`, `fn suggest_genre(&SuggestionInput) -> Option<Genre>`; `enum PresetGenre` (slugs `portrait`, `landscape`, `city`, `nature`, `animals`, `sports`, `blackandwhite`, `other`; `ALL` in TS order), `fn genre_label(Option<&str>) -> String` (unknown → slug, `None`/`""` → `""`).

- [ ] **Step 1: Vectors**: `suggestGenre` over focal lengths {None, 14, 30, 31, 85, 199, 200, 400} × 6 colour/brightness profiles; `genreLabel` for every slug, an unknown slug, `""` and `null`.
- [ ] **Step 2: Failing tests** `vorschlag_wie_ts`, `genre_text_wie_ts`.
- [ ] **Step 3: Run `cargo test -p lumen-core --test suggest`.** Expected: FAIL.
- [ ] **Step 4: Implement** (rule order from the code, not from the stale header comment).
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Preset-Vorschlag und Genre-Namen`

### Task 11: `edit_state` and `profile_groups`

**Inventory:** `profileGroups.ts`, `backend/schemas/edit-groups.json`, `profile_groups.py`, the pure parts of `store.ts` (`applyEditState`, `explicitProcessVersion`), critic entry on `api/client.ts` `ImageEditState`.

**Files:** Create `src/edit_state.rs`, `src/profile_groups.rs`, `scripts/vectors/profile_groups.ts`, `tests/profile_groups.rs`.

**Interfaces:**
- Consumes: `Adjustments`, `PresetMask`, `CropRect`, `LensCorrection`, `Validate`.
- Produces: `struct ImageEditState { adjustments: Adjustments, masks: Vec<PresetMask>, crop: Option<CropRect>, straighten_angle: f64, lens_correction: Option<LensCorrection>, lens_profile_id: Option<String>, manual_lens_override: bool }` (serde camelCase, wire key `crop`, defaults as in Pydantic) with `normalized(self) -> Self` (PV `None` → `Some(V1)`, geometry and lens clamped like `applyEditState`, **scalars not clamped**, ruling 10) and `Validate`; `struct PresetGeometry` (as in the wire).
- Produces: `enum GroupKey { Tone, Color, Hsl, Curve, Detail, Masks, Crop, Lens }`, `enum EditField` (all fields from the JSON), `struct EditGroup { key, label, fields, default_enabled }`, `fn groups() -> &'static [EditGroup]` (`include_str!("../../../../backend/schemas/edit-groups.json")`), `type GroupSet = BTreeSet<GroupKey>`, `fn default_enabled_groups() -> GroupSet`, `fn merge_groups(base: &ImageEditState, profile: &ImageEditState, enabled: &GroupSet) -> ImageEditState` (PV only through `explicit_process_version`, like TS).

- [ ] **Step 1: Vectors**: `mergeGroups` for every single group, all, none and the default set, × 3 base/profile pairs (profile PV null/1/2, profile with masks, base with crop), plus `defaultEnabledGroups` and `GROUPS` (key, label, fields).
- [ ] **Step 2: Failing tests** `gruppen_wie_json`, `jedes_feld_genau_einmal` (union of the fields == all `EditField` variants, no duplicates), `felder_passen_zu_structs` (every `EditField` is a serde key of `Adjustments` or `ImageEditState`), `zusammenfuehren_wie_ts`, `bearbeitung_ohne_version_ist_pv1`.
- [ ] **Step 3: Run `cargo test -p lumen-core --test profile_groups`.** Expected: FAIL.
- [ ] **Step 4: Implement.**
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Edit-State-Wireformat und Profil-Gruppen`

### Task 12: `profile_yaml`

**Inventory:** `profileYaml.ts`; tooling semantics on yaml@2.9.1 (format, YAML 1.2, error order).

**Files:** Create `src/profile_yaml.rs`, `scripts/vectors/profile_yaml.ts`, `tests/profile_yaml.rs`; modify `desktop/Cargo.toml` (`serde-saphyr = "=2.1.1"`).

**Interfaces:**
- Consumes: `ImageEditState` parts, `PresetMask`, `PresetGeometry`, `Validate`.
- Produces: `PROFILE_VERSION: u32 = 1`, `struct ProfileFile { name: String, adjustments: Adjustments, masks: Vec<PresetMask>, geometry: Option<PresetGeometry> }`, `enum ProfileYamlError` (the 7 TS messages verbatim, plus `InvalidAdjustments(ValidationError)` → `Profil-Datei hat ungültige Anpassungen: {0}` and `InvalidMasks(ValidationError)` → `Profil-Datei hat ungültige Masken: {0}`), `fn serialize_profile_yaml(&ProfileFile) -> String` (key order `lumenProfile`, `name`, `adjustments`, `masks`, `geometry`; `lumenProfile`/`processVersion` as integers), `fn parse_profile_yaml(&str) -> Result<ProfileFile, ProfileYamlError>` (ruling 8: Value first, then the TS checks in TS order, then typed + `Validate`).

- [ ] **Step 1: Vectors**: `serializeProfileYaml` output for 10 profiles (empty masks, linear+radial, geometry null and set, PV null/1/2, names with `: `, `#`, `"`, umlauts, `yes`, `123`, over 80 characters, values `-0`, `1e-7`, `1e21`). Also `parseProfileYaml` errors with the exact message for each of the 7 cases.
- [ ] **Step 2: Failing tests** `ts_yaml_lesen` (Rust parses every TS output into the same `ProfileFile`), `fehler_wie_ts` (same text), `rundreise` (serialize → parse == input), `fremde_werte_geben_fehler_statt_panik` (`exposure: "0.5"`, `processVersion: 1.0`, extra key `foo: 1`, `adjustments: []`, `.nan`, 10 MB of nonsense → each an `Err`, none panics).
- [ ] **Step 3: Cross check, TS reads Rust:** `tests/profile_yaml.rs` writes the Rust output of the 10 profiles to `tests/fixtures/profile_yaml.rust-out.json` under `LUMEN_BLESS=1`. `scripts/vectors/profile_yaml.ts` reads that file and asserts that `parseProfileYaml` gives the same values (in check mode this is part of `pnpm vectors`).
- [ ] **Step 4: Run `cargo test -p lumen-core --test profile_yaml`.** Expected: FAIL.
- [ ] **Step 5: Implement.** If serde-saphyr cannot fulfil Step 2 or 3, switch to `yaml_serde =0.10.7` (ruling 8) and record it in the ledger.
- [ ] **Step 6: Run the same command, then `LUMEN_BLESS=1 cargo test -p lumen-core --test profile_yaml` and `cd frontend && pnpm vectors`.** Expected: PASS on both sides; `make -C desktop deny` green.
- [ ] **Step 7: Commit** `feat(core): Profil-YAML (lesen, schreiben, TS-kompatibel)`

### Task 13: `history`

**Inventory:** `history.ts`; state-profiles risks 68–69.

**Files:** Create `src/history.rs`, `scripts/vectors/history.ts`, `tests/history.rs`.

**Interfaces:**
- Produces: `MAX_HISTORY = 50`, `DEBOUNCE_MS: u64 = 250`, `struct Millis(pub u64)`, `struct History<S: Clone>` with `new()`, `capture_before(&mut self, before: &S, now: Millis)` (first one wins, deadline = now + 250), `tick(&mut self, now: Millis) -> bool` (commits when `now >= deadline`), `flush(&mut self)`, `undo(&mut self, current: S) -> Option<S>`, `redo(&mut self, current: S) -> Option<S>`, `can_undo()`, `can_redo()`, `past_len()`, `future_len()`, `clear()`.

- [ ] **Step 1: Vectors**: 12 scripts of commands with timestamps (`{op: "capture", t, s}`, `{op: "tick", t}`, `undo`, `redo`, `flush`) played under `vi.useFakeTimers()` against `history.ts`. After every command record `past.length`, `future.length` and the returned snapshot. They cover 60 changes (cap at 50), redo after the cap (overflow quirk), a capture during a running debounce, and undo during a pending debounce.
- [ ] **Step 2: Failing test** `verlauf_wie_ts` (every script, every step equal).
- [ ] **Step 3: Run `cargo test -p lumen-core --test history`.** Expected: FAIL.
- [ ] **Step 4: Implement** (ruling 10: keep the redo overflow; `Millis` instead of `Instant`).
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Undo/Redo-Verlauf mit Entprellung`

### Task 14: Library — `meta`, `library_keys`, `zoom`, `filter`

**Inventory:** `library/meta.ts` (critic), `libraryKeys.ts`, `zoom.ts`, `filterUrl.ts`, plus the library group risks 79–82.

**Files:** Create `src/library/mod.rs`, `src/library/meta.rs`, `src/library/keys.rs`, `src/library/zoom.rs`, `src/library/filter.rs`, `scripts/vectors/library.ts`, `tests/library.rs`.

**Interfaces:**
- Produces (`meta`): `MAX_RATING: u8 = 5`, `enum ColorLabel { Red, Yellow, Green, Blue, Purple }`, `enum ImageFlag { None, Pick, Reject }`, `struct ImageMetaPatch { rating: Option<u8>, color_label: Option<Option<ColorLabel>>, flag: Option<ImageFlag> }` (three-state `colorLabel`: absent / `null` / value, its own serde helper), `struct ImageMeta { rating, color_label, flag }` with `apply(&ImageMetaPatch)`, `fn color_label_name(ColorLabel) -> &'static str`, `fn rating_text(u8) -> String`, `fn image_aria_label(&str, &ImageMeta) -> String`, `fn announce_patch(&ImageMetaPatch, count: usize) -> String`, `enum GridKey { ArrowLeft, ArrowRight, ArrowUp, ArrowDown, Home, End }` with `parse(&str)`, `fn next_grid_index(current: usize, GridKey, count: usize, columns: usize) -> Option<usize>`.
- Produces (`keys`): `struct KeyInput<'a> { key: &'a str, alt: bool, ctrl: bool, meta: bool }` (DOM spelling of `key`), `enum LibraryKeyAction { Meta(ImageMetaPatch), Loupe, Editor, Compare, Zoom, Help }`, `fn library_key_action(&KeyInput) -> Option<LibraryKeyAction>`.
- Produces (`zoom`): `struct ZoomAnchor { x, y }`, `CENTER_ANCHOR`, `enum ZoomSource { Original, Preview }`, `fn zoom_source_kind(content_type: &str) -> ZoomSource`, `struct Rect { left, top, width, height }`, `struct ScrollBox { scroll_width, scroll_height, client_width, client_height }`, `fn anchor_from_point(Rect, f64, f64) -> ZoomAnchor`, `fn scroll_for_anchor(ZoomAnchor, ScrollBox) -> (f64, f64)`, `fn anchor_for_scroll(f64, f64, ScrollBox) -> ZoomAnchor`.
- Produces (`filter`): `enum ColorLabelFilter` (5 + `None`), `enum ImageSort { CreatedDesc, CreatedAsc, RatingDesc, NameAsc }` (snake_case), `enum FlagFilter { All, Pick, None, Reject }`, `struct LibraryFilter { min_rating: u8, color_labels: Vec<ColorLabelFilter>, flag, sort }` with `is_active()`, `fn filter_from_pairs<'a>(impl IntoIterator<Item = (&'a str, &'a str)>) -> LibraryFilter` (first value wins, `/^\d$/` ASCII only), `fn filter_to_pairs(&LibraryFilter, current: &[(String, String)]) -> Vec<(String, String)>` (foreign params keep their position).

- [ ] **Step 1: Vectors**: `libraryKeyAction` for `0`–`9`, `p`, `x`, `u`, `e`, `c`, `z`, `?`, `Enter`, `" "`, `F1`, each with and without a modifier, plus `"10"`; `nextGridIndex` for count 0/1/7/12 × columns 1/3/5 × all keys × current {0, middle, last, current ≥ count}; meta texts for every rating, label and flag, and `announcePatch` for count 1/3 with every patch type; zoom for 6 rects/boxes; `filterFromParams`/`filterToParams` for 12 query strings (duplicates, foreign params, `minRating=9`, `colorLabel=none`, invalid sort).
- [ ] **Step 2: Failing tests** `tasten_wie_ts`, `rasterindex_wie_ts`, `texte_wie_ts` (byte for byte, umlauts and `–`), `zoom_wie_ts`, `filter_wie_ts`, `farblabel_dreiwertig` (`{}` → `None`, `{"colorLabel":null}` → `Some(None)`, `{"colorLabel":"red"}` → `Some(Some(Red))`, and back again identically).
- [ ] **Step 3: Run `cargo test -p lumen-core --test library`.** Expected: FAIL.
- [ ] **Step 4: Implement** (do not clamp `next_grid_index`, ruling 10).
- [ ] **Step 5: Run the same command.** Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): Bibliothek – Meta-Texte, Tasten, Zoom, Filter`

### Task 15: Docs, full CI, roadmap

**Files:** Modify `CLAUDE.md` (desktop section: `lumen-core`, `pnpm vectors`, check mode, include paths and ruling 1), `docs/06-roadmap.md` (N1 ✓ with date), `docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md` (note under „lumen-core“: data files move only with N9, see ruling 1; no store and no lighttable reducer in N1).

- [ ] **Step 1: Update the docs** as listed under Files.
- [ ] **Step 2: Run the full CI on testbox:** rsync, then `ssh testbox "tb-run 'lumen-n1:ci (cachytop)' -- bash -lc 'cd ~/work/lumen-n1 && ./ci.sh'"` (rsync-Ziel `testbox:work/lumen-n1/`; `~/work/lumen` auf testbox ist ein anderer Branch). Expected: desktop, frontend (incl. `LUMEN_VECTORS_CHECK=1 pnpm vectors`) and backend green, `bans ok, licenses ok`.
- [ ] **Step 3: Check the fixture budget:** `du -sh desktop/crates/lumen-core/tests/fixtures` and `cargo test -p lumen-core --test fixture_budget`. Expected: ≤ 2 MiB (ruling 13b).
- [ ] **Step 4: Commit** `docs(core): N1 lumen-core abgeschlossen`
