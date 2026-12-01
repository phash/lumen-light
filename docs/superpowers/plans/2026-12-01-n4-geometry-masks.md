# N4 · Geometry and Masks Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Parity with the web editor for crop (aspect ratios, eight handles, keys), straighten + auto-straighten, lens correction (distortion, vignette, TCA, automatic Lensfun profile on RAW open) and 4 linear + 4 radial masks with overlays, mask list and local panel; plus the seams for later raster (AI) masks; with three new hard GPU gates (`edit_p95` < 8 ms, `heavy_p95` < 9.6 ms, `heavy_drag_p95` < 8 ms) measured before any UI work.

**Architecture:** The math already lives vector-checked in `lumen-core` (`transform`, `mask`, `lens`, `lens_profile`, `auto_straighten`); N4 adds pure helpers there (f64 UV matrix, crop display rect, profile automation, straighten rule, overlay hit/drag math, mask actions with TS vectors). `lumen-gpu` gets two new uniform buffers (`Geo` binding 5, `Masks` binding 6), a reserved raster binding 7, CPU-packed mask coefficients, the lens stages and `override` pipeline variants (four in the prototype; stage 5 / Δ-field may add flags), measured first against new bench frame sets. The app wires state → `DevelopParams` → output size, draws overlays in `ui()` from pure `lumen_core::editor::overlay` results, and extends the sidebar host with three `PanelDesc` panels plus a fixed mask-list block.

**Tech Stack:** Rust 1.100.0 (edition 2024), wgpu =30.0.2, eframe/egui/egui-wgpu =0.37.0, egui_kittest =0.37.0 (dev), existing naga (layout tests), bytemuck, serde/serde_json, insta; TS vectors and goldens via vitest/Playwright (`pnpm vectors`, `pnpm golden`). **No new crate** (spec „Rahmenbedingungen“).

**Spec:** `docs/superpowers/specs/2026-12-01-n4-geometry-masks-design.md` (all sections, incl. „Entscheidungen Manuel zu den offenen Punkten“ 1b/2b/3b, commit `f13f318`). Also: N3 spec/plan/ledger `docs/superpowers/specs/2026-11-30-n3-editor-ui-design.md`, `docs/superpowers/plans/2026-11-30-n3-editor-ui.md`, `...-n3-ledger.md` (Task 9 profiling method, rulings 1–23), desktop spec `2026-11-27-desktop-native-rust-design.md` (milestone table), plugin spec `2026-11-28-plugin-system-design.md`.

## Global Constraints

Copied from the spec (German as in the source):

- „N4 braucht **keine neue Crate-Abhängigkeit**; egui zeichnet gestrichelte Linien und Polygone selbst“. Should a crate become unavoidable after all: pin `=x.y.z` in `[workspace.dependencies]`, licence from today's list, ledger entry.
- „Rust 1.100.0, wgpu 30.0.2, egui/eframe 0.37.0 wie N3.“ Everything from the N3 spec stays (pinned versions, licences, TDD, data files via `include_str!` until N9).
- „`core_p95` < 8 ms auf dem vollen Proxy auf jeder unterstützten GPU … **Reißt N4 die Grenze, ist das ein in N4 zu behebender Fehler; die Grenze und das Frame-Set werden nicht gelockert**“.
- Manuel 1b: „`core_p95` bleibt das N3-Set; `FRAME_EDIT` … wird ein eigenes, gleich hartes Gate `edit_p95` < 8 ms (testbox und Referenz).“
- Manuel 2b: „`heavy_p95` (4+4 Masken, Linse, TCA, voller Proxy) ist ein **hartes** Gate mit +20 % Toleranz: `heavy_p95` < 9,6 ms … `heavy_drag_p95` bleibt hart < 8 ms. Reichen die Stufen der Leistungsleiter dafür nicht, kommt das Δ-Feld (Stufe 6) in N4. Grenzen nicht weiter lockern.“
- Manuel 3b: „Der KI-Masken-Meilenstein kommt nach N9 …; N4 trägt ihn so in Roadmap und Desktop-Spec-Tabelle ein.“
- „Arbeitsziel: schlechtester von 5 Läufen < 8 ms (Mittel ≤ 7,6 ms)“; for `heavy_p95` worst of 5 < 9,6 ms, mean ≤ 9,2 ms. „Die Grenzen selbst bleiben; das Arbeitsziel ist nur die Abbruchbedingung der Leiter.“
- „**Keine Arbeit an `ui()`**: Readbacks, Pipeline-Varianten, Texturneuanlage und Profilsuche laufen in `logic()` bzw. auf Hintergrund-Threads“.
- „**Begleitdatei bleibt der Bearbeitungsspeicher**, Format Version 1 unverändert“; „Die Begleitdatei wird beim bloßen Öffnen geschrieben, weil die Profil-Automatik den Zustand ändert“ = failure.
- „**Test-IDs** = Web-`data-testid`-Namen als AccessKit-`author_id`; UI-Texte deutsch mit echten Umlauten; Code-Kommentare und Testnamen deutsch ohne Umlaute.“ All UI texts in `strings.rs`.
- „Ein Golden mit Geometrie oder Masken weicht ab, oder ein bestehendes der 56 Vergleiche wird rot“ = failure; tolerance max 2/255, `LUMEN_DE_MODE` unchanged; existing golden PNGs stay **byte-identical**.
- „Die Seitenleiste bekommt Platzhalter für die KI-Masken“ = failure. `MaskShape`/`MaskKind` get **no** `#[non_exhaustive]`.
- „`RESERVED` behält `P` (N7) und Strg+E (N8).“

From the N1–N3 conventions (unchanged): `make -C desktop ci` (fmt, clippy `-D warnings`, test, deny) green after every task; `lumen-core` fixture budget 2 MiB (today 1 250 435 bytes), `editor_store.json` ≤ 64 KiB; vectors only written on testbox; JS number semantics only via `lumen_core::js`; corpus tests assert exact counts with `LUMEN_REQUIRE_FIXTURES=1`; runtime paths via `LUMEN_REPO_ROOT`/`repo_root()` (never `CARGO_MANIFEST_DIR` at runtime).

## How tests run

Code lookups: use the pindex MCP tools first (`ToolSearch` → `mcp__pindex__get_file_summary`, `search_symbols`, `find_usages`, `get_context`); Read/grep only as fallback. Line numbers in this plan and the spec refer to `fd5e4cc`.

Only single fast checks (< 30 s: one test target of `lumen-core` or `lumen-sidecar`, `cargo check`, fmt, one clippy) run locally on CachyTop. Anything that builds `lumen-raw` (LibRaw), `lumen-gpu`, `lumen-bench` or the app runs on testbox through `tb-run`, also for an expected compile FAIL. `TB '<cmd>'` means:

```bash
R=/home/manuel/claude/lumen-n4
rsync -a --delete --exclude target --exclude node_modules --exclude .venv --exclude dist --exclude __pycache__ \
  --exclude .pindex --exclude .mcp.json --exclude .claude/settings.local.json \
  --exclude tests-fixtures/raw-samples --exclude desktop/.win-test/share "$R/" testbox:work/lumen-n4/
ssh testbox "tb-run 'lumen-n4:n4 (cachytop)' -- bash -lc 'cd ~/work/lumen-n4/desktop && <cmd>'"
```

Inside `<cmd>` never use `$var`, `$?` or nested double quotes (the local zsh expands them inside `ssh "…"`); anything with variables, loops or regexes goes into a committed script under `desktop/scripts/` that `TB` calls.

**Once before Task 1:**
- `git -C $R submodule update --init`, first rsync, then `ssh testbox 'mountpoint -q /srv/tbdata && ln -sfn /srv/tbdata/archive/work/lumen-raw-samples ~/work/lumen-n4/tests-fixtures/raw-samples && ls ~/work/lumen-n4/tests-fixtures/raw-samples | wc -l'` (non-zero; without the mount stop and ask). `ssh testbox id` lists `render` and `video`.
- Local corpus for `R` runs and the reference gate: `ln -sfn /home/manuel/claude/lumen/tests-fixtures/raw-samples $R/tests-fixtures/raw-samples` and `echo tests-fixtures/raw-samples >> "$(git -C $R rev-parse --git-common-dir)/info/exclude"` (the `raw-samples/` rule in `tests-fixtures/.gitignore` does not match a symlink). Never `git add -A`.

`TBF '<cmd>'` = same rsync, then `... cd ~/work/lumen-n4/frontend && pnpm install --frozen-lockfile && <cmd>`, then copy written files back (`rsync testbox:work/lumen-n4/<path> $R/<path>`). `R '<test>'` (radv on CachyTop) and the lavapipe env (`WGPU_BACKEND=vulkan VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json LUMEN_EXPECT_ADAPTER=llvmpipe`) work exactly as in the N3 plan „How tests run“, with `lumen-n4` paths.

`PULL_SNAP` = after an `INSTA_UPDATE=always` run on testbox: `rsync -a testbox:work/lumen-n4/desktop/crates/lumen-gpu/tests/snapshots/ $R/desktop/crates/lumen-gpu/tests/snapshots/`, then `git -C $R diff desktop/crates/lumen-gpu/tests/snapshots` read by eye before the next `TB` (the next rsync `--delete` would otherwise overwrite the new snapshot).

**Measurements (`BENCH5`, `STATS`):**
- `BENCH5` = `TB 'scripts/bench5.sh'`. The script (created in Task 1) deletes `/tmp/n4-bench-*.json`, runs `LUMEN_REQUIRE_FIXTURES=1 cargo run --release -p lumen-bench -- --gate testbox --runs 5 --out /tmp/n4-bench-<i>.json ../tests-fixtures/raw-samples/Nikon_Z6III_lossless.NEF` for i = 1..5, prints the exit code of each run and at the end one line per gate with worst and mean of the 5 runs (`core_p95`, `edit_p95`, `heavy_p95`, `heavy_drag_p95`, plus `gpu_wall_ms_p50` per series). Result into the ledger.
- `STATS <variant>` = `TB 'scripts/shader-stats.sh <variant>'`. The script (created in Task 1) runs the ignored test `lumen-gpu --test shader_stats` once per process with `MESA_SHADER_CACHE_DISABLE=true INTEL_DEBUG=fs LUMEN_SHADER_VARIANT=<variant>`, building exactly one develop pipeline, and prints instruction count, SIMD widths, spills/fills of `fs_main`. Variants are run one after another, results recorded in that order.
- **Quiet testbox:** before every `BENCH5`, `ssh testbox tb-status` must show no slot except our own (otherwise wait and retry). Do not push `feat/desktop-n4` during Tasks 1–10 (`tb-ci` would build it in parallel). Record the slot state next to each measurement in the ledger.

**Disk on testbox (N3 filled it with 60 GB):** every task that runs on testbox ends with the explicit step `CLEAN` = `ssh testbox 'rm -rf ~/work/lumen-n4/desktop/target/debug/incremental; du -sh ~/work/lumen-n4/desktop/target/debug; df -h ~ | tail -1'`; if `target/debug` is above 10 GB, also `rm -rf ~/work/lumen-n4/desktop/target/debug`. Free space below 40 GB goes into the ledger. Tasks with `TBF` also run `ssh testbox 'rm -rf ~/work/lumen-n4/frontend/node_modules'` after copying results back. Task 19 additionally deletes the xwin target and `.win-test/share/*`. Never `cargo clean` the release dir between ladder measurements of one task (rebuild noise).

Ledger: `docs/superpowers/plans/2026-12-01-n4-ledger.md` (created in Task 1, same structure as the N3 ledger: per task interfaces as built, measurements, rulings „Ruling (Task n): … — why: … — cost if wrong: …“).

## Builder rulings (Manuel can overrule)

1. **The spec's Task 1 is split and its completion condition moves.** Spec: „Task 1 … baut Shader, Uniforms, Varianten und das Bench-Frame-Set … gilt erst als erledigt, wenn der schlechteste der 5 Läufe < 8 ms liegt“. Here Task 1 = frame sets, hard gates and N3 baseline; Task 2 = GPU prototype and first measurement; the green condition belongs to the ladder (Tasks 9/10). **Hard order: before Task 12 (first app task) starts, the ledger shows all four gates green as worst of 5 below the limit** (`core_p95` < 8, `edit_p95` < 8, `heavy_p95` < 9.6, `heavy_drag_p95` < 8). The work goals (means ≤ 7.6 / ≤ 9.2) are only the stop condition of the ladder (spec): a work goal still missed after the last ladder stage goes into the ledger and the report to Manuel but does not block Task 12. Between Task 1 and Task 9/10, `ci.sh` may be red on `edit_p95`/`heavy_*` (recorded, not hidden). Task 20 amends the spec section „Leistungsplan“ (Reihenfolge im Plan).
2. **Frame sets live in `lumen-gpu`** (`pub mod frame_sets`), because both `lumen-bench` and the app's `LUMEN_DIAG=frames` render `FRAME_EDIT`; `lumen-gpu` already depends on `lumen-core` (profiles, masks).
3. **Heavy set values are fixed here** (spec only says „4 Verläufe + 4 Radial (alle lokalen Werte ≠ 0) … TCA Rot 0,6 / Blau −0,6“) and no ladder task may change them: linear i = 0..3: `p1 (0.1 + 0.2·i, 0.05)`, `p2 (0.9 − 0.2·i, 0.95)`, feather `0.3 + 0.1·i`, local exposure `0.2·(i+1)·(−1)^i`, contrast 0.1, saturation −0.1, temperature `0.05·(i+1)`; radial i: center `(0.4 + 0.2·(i % 2), 0.4 + 0.2·(i / 2))`, rx 0.45, ry 0.4, feather 0.5, exposure 0.3, contrast −0.1, saturation 0.2, temperature −0.1. Lens: profile `nikon-d7100-dx-wide` (distortion −0.7, vignette 0.3) plus tcaR 0.6, tcaB −0.6. No crop, angle 0. Base adjustments = `frame_adjustments()` (N3 set). Why these radials: the radial factor is non-zero for `dist² < 1 + feather/2` (`compute_radial_mask_factor`), so the ramp-extended box is ±`rx·√1.25` × ±`ry·√1.25` = ±0.503 × ±0.447; clipped to the image each box covers ≥ 75 % of it, so the bounding-box skip of ladder stage 4 cannot make the set cheap by skipping (`heavy_werte` asserts ≥ 60 % per radial box). (Review round 1: the first values rx 0.3/ry 0.25 at centres 0.25/0.75 covered only ~31 %.)
4. **Gate output prints limits with one decimal** (`{grenze:.1}`; „9.6“ must not print as „10“). The new gates follow the `core_p95` SKIP/FEHLER rules exactly (software adapter or no timestamps: SKIP only with `--allow-software`; failed frame measurement = FEHLER with reason).
5. **Variants in Task 2 are built synchronously** (all four in `Developer::new`); Task 7 moves three of them to the `lumen-pipelines` thread. Two different checks, two different remedies:
   - *Cost of the `override` mechanism:* Task 2 compares `STATS plain` (override variant with `MASK_STAGE = TCA_STAGE = false`) against `STATS codegen-plain` (same source with the mask and TCA code removed via `const MASK_STAGE: bool = false;` / `const TCA_STAGE: bool = false;`). If `plain` has > +2 % instructions, loses SIMD16 or spills where `codegen-plain` does not, Task 2 switches to codegen constants (four modules) per spec decision 31, and records it.
   - *Cost of the always-present lens code and the `v_uv` varying* (against the N3 shader, `STATS n3` from Task 1): codegen cannot remove it; only ladder stage 5 (`LENS_STAGE`) can. If `plain` exceeds the Task 1 baseline by > 5 % instructions, loses SIMD16 or spills, stage 5 becomes **mandatory** in Task 9.
6. **`lumen_core::editor::keys::cmd` gains the N4 command IDs** (pure `editor_key_action` returns them, N3 ruling 6): `GEOMETRY_CROP_TOGGLE = "builtin.geometry.crop_toggle"`, `GEOMETRY_AUTO_STRAIGHTEN = "builtin.geometry.auto_straighten"`, `GEOMETRY_RESET = "builtin.geometry.reset"`, `MASK_ADD_LINEAR = "builtin.mask.add_linear"`, `MASK_ADD_RADIAL = "builtin.mask.add_radial"`, `MASK_REMOVE_SELECTED = "builtin.mask.remove_selected"`.
7. **`EditorState::selected_mask(&self) -> Option<&MaskInstance>`** is the only read path for the selection (orphaned id → `None`, `store.ts:643`); app, panels and overlays never look up `selected_mask_id` themselves.
8. **AI-mask milestone row** in both tables (`docs/06-roadmap.md` N-table and desktop-spec „Meilensteine“) as a row directly after N9: `KI` · „KI-Masken (Motiv/Himmel/Person) als Rastermasken auf der N4-Naht (Bindung 7, `MaskShape::Raster`, `lumenSidecar` 2 nur mit Rastermaske)“ · Schätzung „offen“ · Status „offen“; the roadmap stretch item „KI-Masken …“ gets „→ Meilenstein KI nach N9“.
9. **Δ-field (Task 10) is conditional** and only for the heavy sets: it is built only if Task 9 ends with `heavy_p95` or `heavy_drag_p95` above its limit or its work goal (ladder stage 6); otherwise Task 10 is closed in the ledger as „nicht nötig“ with the numbers. It gets binding **8** (binding 7 stays reserved for raster masks).
10. **Variants are an indexable set, not a fixed array of 4.** `Variant` has `COUNT`, `ALL`, `index()` and named constants (`UBER`, `PLAIN`); storage is `[Option<RenderPipeline>; Variant::COUNT]`; tests use constants/constructors, never struct literals, so stage 5 (`lens`) and the Δ flag (`delta`) only add fields. The spec's „genau 4 Pipelines“ (decision 31) holds as long as neither is taken; otherwise Task 20 amends it with the final count.
11. **UV matrix in f64 for pure math.** `UvMat3` is `[f32; 9]` (`transform.rs:104`), so anything through it is only exact to ~1e-7. Task 3 exposes the f64 matrix that `uv_transform_matrix` already computes before `to_f32` (`uv_transform_matrix_f64`, `invert_uv_transform_f64`, `apply_uv_f64`); `crop_display_rect` and all overlay math use the f64 path. Tolerances: f64 paths 1e-9, anything through `UvMat3` (incl. GPU-side comparisons) 1e-6.
12. **`ViewUi.aspect` is the single source of the crop aspect ratio** (session state, not edit state, spec decision 21); the Task 14 combo `builtin.geometry.aspect` reads and writes `ViewUi.aspect` through a host field, and `drag`/`nudge` get it as `ratio`.
13. **`OverlayEdit` carries the mask id as in the spec** (`OverlayEdit::LinearPoint { id, which, uv }` etc.); the app applies it to that id. Overlays are still drawn only for `selected_mask()`.

## Review Focus

1. **Crop at the image edge while rotated (10°, off-centre crop, aspect 1:1).** Expected: frame corners equal the corners of the later output; the frame may stick out of the image rect but never jumps on the first drag. Pinned in Task 5 `rahmen_ecken_gleich_ausgabe_am_rand_bei_10_grad` and `erster_zug_ohne_weg_aendert_nichts`.
2. **NaN/±∞ reaching a mask through an action (slider text input, keyboard nudge from a NaN position).** Expected: the mask is not packed (contribution 0), no NaN pixels, no panic in `max(r, 0.001)`. Pinned in Task 2 `nicht_endliche_maske_nicht_gepackt` and Task 7 `nan_maske_rendert_wie_ohne`.
3. **A sidecar from a later build with `{"type":"raster",…}` or any unknown tag.** Expected: „neuere Version“, file untouched, no `.bak`. Pinned in Task 11 (four cases) and Task 17 `raster_begleitdatei_unberuehrt` (app level).
4. **Opening a RAW repeatedly / switching images quickly while the profile automation and a fingerprint race.** Expected: never a sidecar write on open, never an undo step from the automation, the automation never overrides a matching file, never applies the old image's profile to the new one. Pinned in Task 17 kittest cases (a)–(g) and `bildwechsel_waehrend_profilautomatik`.
5. **Undo/redo of a crop while the compare split or crop mode is on, or while a drag is in progress.** Expected: output targets are reallocated in `logic()`, the before side re-renders (`before_dirty`), no texture id dangles, no stale size in pipette coordinates. Pinned in Task 12 `undo_crop_wechselt_zielgroesse_und_vorher`, `undo_waehrend_zug_im_crop_modus` and `pipette_nach_crop_trifft_texel`.

---

### Task 1: Bench frame sets, hard gates `edit_p95`/`heavy_p95`/`heavy_drag_p95`, measuring scripts, N3 baseline

**Files:**
- Create: `desktop/crates/lumen-gpu/src/frame_sets.rs`, `desktop/crates/lumen-gpu/tests/shader_stats.rs`, `desktop/scripts/{bench5.sh,shader-stats.sh}`, `docs/superpowers/plans/2026-12-01-n4-ledger.md`
- Modify: `desktop/crates/lumen-gpu/src/{params.rs,lib.rs}`, `desktop/tools/bench/src/{gate.rs,measure.rs,main.rs}`
- Test: unit tests in `params.rs`, `frame_sets.rs`, `gate.rs`, `measure.rs`

**Interfaces:**
- Produces (`lumen_gpu::params`): `#[derive(Debug, Clone, PartialEq)] pub struct Geometry { pub crop: CropRect, pub straighten_angle: f64, pub lens: LensCorrection }` (`Default` = identity crop, 0, zero lens); `DevelopParams { adjustments, bypass, geometry: Geometry, masks: Vec<MaskInstance> }`; `from_adjustments` unchanged in meaning (identity geometry, no masks); `pub fn with_geometry(self, g: Geometry) -> Self`, `pub fn with_masks(self, m: Vec<MaskInstance>) -> Self`; `pub fn output_size(src_w: u32, src_h: u32, p: &DevelopParams) -> [u32; 2]` (= `crop_output_size(src_w, src_h, &p.geometry.crop)`). Re-exported from `lib.rs` with `Geometry`, `output_size`, `frame_sets`.
- Produces (`lumen_gpu::frame_sets`): `pub const FRAME_EDIT_PROFILE: &str = "nikon-d7100-dx-wide"`; `pub fn frame_edit(base: DevelopParams) -> DevelopParams` (spec „Frame-Sets“: lens from the profile via `profile_to_correction`, 1 linear p1 0.5/0.1 → p2 0.5/0.6 feather 0.5 exposure −0.8 temperature −0.2, 1 radial centre 0.45/0.55 rx 0.3 ry 0.25 feather 0.6 exposure 0.5 contrast 0.2 saturation 0.15; ids from `CountingIds`); `pub fn heavy(base: DevelopParams) -> DevelopParams` (ruling 3).
- Produces (bench): `GateLimits { …, edit_p95_ms: f64 /* 8.0 both */, heavy_p95_ms: f64 /* 9.6 both */, heavy_drag_p95_ms: f64 /* 8.0 both */ }`; `BenchResult { …, edit_p95_ms: Option<f64>, heavy_p95_ms: Option<f64>, heavy_drag_p95_ms: Option<f64> }` (`drag_p95_ms` stays diagnostic); `FrameMeasure` gains the three fields; frame JSON gains blocks `edit`, `heavy`, `heavy_drag` (`p95_ms`, `wall_ms_p50`, `variant` — written as `null` until Task 2 defines `Variant`), gate JSON top level `edit_p95_ms`, `heavy_p95_ms`, `heavy_drag_p95_ms`. `time_frames(…, p: &DevelopParams)` sizes its target with `output_size(w, h, p)` (identical to today for all sets without crop).
- Produces (scripts): `desktop/scripts/bench5.sh`, `desktop/scripts/shader-stats.sh` (see „How tests run“); `tests/shader_stats.rs`: one `#[ignore]` test that builds exactly the develop pipeline named by `LUMEN_SHADER_VARIANT` (Task 1: only `n3` = today's shader) and renders one frame.

- [ ] **Step 1: Write the failing tests.** `params.rs`: `ausgabegroesse_folgt_crop` (`output_size(2560, 1706, crop 0.1/0.15→0.85/0.9)` == `crop_output_size` result; identity → `[2560, 1706]`), `from_adjustments_ohne_geometrie` (geometry == `Geometry::default()`, masks empty). `frame_sets.rs`: `frame_edit_werte` (lens distortion −0.7 ± 1e-12, vignette 0.3, tca 0; masks `[Linear, Radial]` with the spec values; adjustments unchanged), `heavy_werte` (4 linear then 4 radial with the ruling-3 values, every `local_adj` field ≠ 0, tcaR 0.6, tcaB −0.6, crop identity; each radial's box `[c ± r·√(1 + feather/2)]` clipped to [0, 1]² covers ≥ 60 % of the image). `gate.rs`: `profile_werte` extended (both profiles 8.0 / 9.6 / 8.0), `heavy_mit_toleranz` (`heavy_p95` 9.5 passes, 9.6 fails with a line containing `9.6`), `edit_gate_hart` (7.99 passes, 8.0 fails „edit_p95“), `heavy_drag_gate_hart`, `neue_gates_fehlen_ist_fehler` (`None` on hardware with timestamps → three FEHLER lines), `neue_gates_software_skip` (software adapter + `allow_software` → three SKIP lines, no FEHLER), `grenze_mit_nachkomma` (`stufe` output for 9.6 contains `9.6 ms`). `measure.rs`: `drag_messung_nicht_im_gate` kept, `heavy_drag_ist_im_gate` (`heavy_drag_p95_ms = 50` fails), `variante_null_vor_task_2` (frame JSON block `edit` has `"variant": null`).
- [ ] **Step 2: Run** `TB 'cargo test -p lumen-bench && cargo test -p lumen-gpu --lib'`. Expected: FAIL (fields, module missing).
- [ ] **Step 3: Implement.** `bench_frame` keeps the N3 series (`core_p95`, `drag_p95`) unchanged and, until Task 2 lands, reports `edit`/`heavy`/`heavy_drag` as `None` with `frame_error`-style reason „Geometrie/Masken noch nicht im Shader (Task 2)“ in the JSON (the gate then prints FEHLER … fehlt; ruling 1). `time_frames` takes `&DevelopParams` instead of `&Adjustments` (exposure jitter on `params.adjustments`, geometry/masks kept, target from `output_size`). Write `bench5.sh` (bash, `set -u`, `rm -f /tmp/n4-bench-*.json` first, worst/mean per gate via `python3` or `jq` over the five files) and `shader-stats.sh` (`MESA_SHADER_CACHE_DISABLE=true INTEL_DEBUG=fs LUMEN_SHADER_VARIANT=$1 cargo test --release -p lumen-gpu --test shader_stats -- --ignored --test-threads=1 2>&1 | grep -E 'SIMD(8|16|32) shader:'`); both pass `shellcheck` (part of `ci.sh`).
- [ ] **Step 4: Run** `TB 'cargo test -p lumen-bench && cargo test -p lumen-gpu --lib && cargo clippy -p lumen-bench -p lumen-gpu --all-targets -- -D warnings'`. Expected: PASS.
- [ ] **Step 5: Baseline.** `ssh testbox tb-status` (only our slot), `BENCH5` (expected: exit 1 in every run only because of the three missing gates; `core_p95` per run recorded), then `STATS n3` (N3 reference: 419 instructions SIMD16, no spills). Ledger: section „Task 1: Baseline“ with worst/mean `core_p95`, `gpu_wall_ms_p50`, `drag_p95`, `STATS n3`, golden line of the N3 run (`geprueft 56, Stufe fehlt 8, PNG fehlt 0`), slot state.
- [ ] **Step 6: Commit** `feat(bench): Frame-Sets FRAME_EDIT und heavy, harte Gates edit/heavy/heavy_drag, Baseline N3` (with the ledger and both scripts).
- [ ] **Step 7: `CLEAN`.**

### Task 2: GPU prototype: UV in the vertex shader, lens stages, packed masks, variants, first measurement

**Files:**
- Create: `desktop/crates/lumen-gpu/src/{masks.rs,variant.rs}`, `desktop/crates/lumen-gpu/tests/{masks_stage.rs,mask_coeffs.rs}`
- Modify: `desktop/crates/lumen-gpu/src/{params.rs,pipeline.rs,shader.rs,lib.rs,shaders/develop.wgsl}`, `tests/{wgsl_codegen.rs,shader_stats.rs}` + prelude snapshot under `tests/snapshots/`, `desktop/tools/bench/src/measure.rs`
- Test: `masks_stage.rs`, `mask_coeffs.rs`, unit tests in `masks.rs`, `params.rs`, `variant.rs`

**Interfaces:**
- Consumes: `Geometry`, `DevelopParams`, `frame_sets` (Task 1); `uv_transform_matrix`, `MaskShape::factor`, `clamp_lens`.
- Produces (`params.rs`): `#[repr(C)] Pod pub struct Geo { pub uv_c0: [f32; 4], pub uv_c1: [f32; 4], pub uv_c2: [f32; 4], pub lens: [f32; 4], pub flags: [u32; 4] }` (80 B); `impl Geo { pub fn new(p: &DevelopParams, src_w: u32, src_h: u32) -> Geo }` (aspect = src_w/src_h, matrix from `uv_transform_matrix(&crop, angle, aspect)`, flags x = distortion ≠ 0 or TCA active, y = vignette ≠ 0, z = |tcaR| > 0.001 or |tcaB| > 0.001).
- Produces (`masks.rs`): `#[repr(C)] Pod pub struct MaskSlot { pub geom: [f32; 4], pub ramp: [f32; 4], pub local: [f32; 4] }` (48 B); `#[repr(C)] Pod pub struct Masks { pub counts: [u32; 4], pub slots: [MaskSlot; MASK_SLOTS] }` (400 B); `pub const MASK_SLOTS: usize = MAX_LINEAR_MASKS + MAX_RADIAL_MASKS`; `pub fn pack_masks(masks: &[MaskInstance]) -> Masks` (spec „Koeffizienten“: f64 then f32, all-zero local and non-finite masks skipped, linear before radial in list order).
- Produces (`variant.rs`): `#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)] pub struct Variant { pub masks: bool, pub tca: bool }` with `pub const UBER: Variant` (`masks: true, tca: true`), `pub const PLAIN: Variant` (both false), `pub const COUNT: usize`, `pub const ALL: [Variant; Variant::COUNT]`, `pub const fn index(self) -> usize`, `pub fn for_params(geo: &Geo, masks: &Masks) -> Variant` (most specific: masks iff `counts.x + counts.y > 0`, tca iff `flags.z != 0`), `pub fn label(self) -> &'static str` (`develop-m{0|1}-t{0|1}`), `pub fn overrides(self) -> Vec<(&'static str, f64)>` (WGSL `override MASK_STAGE: bool = true;`, `override TCA_STAGE: bool = true;` in `develop.wgsl`).
- Produces (pipeline): bindings 5 (`Geo`, `VERTEX | FRAGMENT`) and 6 (`Masks`, `FRAGMENT`); `Developer` holds `[Option<RenderPipeline>; Variant::COUNT]` per output format, picks `Variant::for_params`; `#[doc(hidden)] pub fn Developer::__last_variant(&self) -> Variant`; `#[doc(hidden)] pub fn Developer::__with_variant(gpu: &Gpu, v: Variant) -> Developer` (builds and always uses exactly that variant; replaces the ad-hoc `__with_overrides` use for variant tests, `__with_overrides` stays for `HSL_STAGE`); `#[doc(hidden)] pub fn Developer::__from_wgsl(gpu: &Gpu, wgsl: &str) -> Developer` (for `shader_stats` only).
- Produces (`lib.rs` re-exports): `Geo`, `Masks`, `MaskSlot`, `MASK_SLOTS`, `pack_masks`, `Variant`.
- Produces (codegen): prelude `MASK_SLOTS: u32`, `LINEAR_BASE: u32 = 0`, `RADIAL_BASE: u32 = MAX_LINEAR_MASKS`.
- Produces (`shader_stats.rs`): variants `n3` (removed: the N3 shader no longer exists; the Task 1 number stays the reference), `uber`, `plain`, `masks`, `tca` (via `__with_variant`), `codegen-plain` (via `__from_wgsl` with `override MASK_STAGE…`/`override TCA_STAGE…` replaced by `const … = false;`).

- [ ] **Step 1: Write the failing tests.** `mask_coeffs.rs` (integration test, loads lumen-core's `tests/fixtures/mask.json` via `common::golden::repo_root()`, i.e. `LUMEN_REPO_ROOT`-aware): `koeffizienten_wie_factor` (spec: 10 000 random uv per mask, f32 shader formula on the CPU vs `MaskShape::factor`, |Δ| ≤ 2e-3). `masks.rs`: `degenerierter_verlauf_null` (p1 = p2 → `geom = (0, 0, −1, 0)`, factor 0), `null_masken_fallen_weg` (local all 0 → not packed, order of the others kept), `nicht_endliche_maske_nicht_gepackt` (NaN in p1, rx = ∞, feather NaN → counts 0), `linear_vor_radial` (list R, L, R, L → slots L, L at 0..2, R, R at `RADIAL_BASE`), `masken_layout_wie_wgsl` (naga offsets for `MaskSlot`, `Masks`, sizes 48/400). `params.rs`: `geo_layout_wie_wgsl` (naga offsets, size 80), `uniform_layout_wie_wgsl` unchanged (160 B), `tca_schwelle` (0.0005 → flags.z 0; 0.002 → 1). `variant.rs`: `index_bijektiv` (`ALL[v.index()] == v` for all), `uber_und_plain` (`UBER` all flags true, `PLAIN` all false), `for_params_waehlt_spezifisch` (no masks/TCA → `PLAIN`; masks only; TCA only; both → `UBER`). `masks_stage.rs` (D7100 golden source): `varianten_gleich_uber` (params without masks/TCA: `__with_variant(PLAIN)` bytes == `__with_variant(UBER)`; masks only: (an, aus) == UBER; TCA only: (aus, an) == UBER), `null_maske_bytegleich_ohne` (one mask with local 0 → same bytes as none), `tca_unter_schwelle_bytegleich`, `bypass_behaelt_geometrie` (bypass + distortion −0.7 + tcaR 0.6 / tcaB −0.6 + mask + vignette 0.3 → byte-equal to a bypass render with the same distortion and TCA but vignette 0 and no mask; second assertion: differs from a bypass render without TCA, so TCA is really kept), `n3_set_unveraendert` (`combo-pv2` within the golden tolerance vs. its PNG; `v_uv` interpolation may move ulps). `wgsl_codegen.rs`: prelude contains `MASK_SLOTS: u32 = 8u`, `LINEAR_BASE: u32 = 0u`, `RADIAL_BASE: u32 = 4u`; snapshot re-blessed (`INSTA_UPDATE=always`, `PULL_SNAP`, diff: only the three new lines).
- [ ] **Step 2: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen-gpu --lib --test masks_stage --test mask_coeffs --test wgsl_codegen'`. Expected: FAIL.
- [ ] **Step 3: Implement** the shader order of spec „Reihenfolge im Fragment-Shader“ 1–8 exactly (vertex `out.uv = (M · vec3(uv01, 1)).xy`; distortion only under `geo.flags.x`; TCA three fetches only in `TCA_STAGE` and `flags.z`; masks loop per kind with const bound + `if (i >= counts.*) { break; }` only in `MASK_STAGE`; `eff` as `vec4`; vignette with the undistorted `dc` before the final clamp). Update every „N2:“/„N4:“ marker. `params.rs` comment `pipeline.rs:86-88` („Produktionscode setzt nie …“) is rewritten. `Geo`/`Masks` written every render in this task (upload-on-change comes in Task 7). Bench: `bench_frame` measures four series with own `GpuTimer`s: N3 set (`core`), `frame_edit` (`edit`), `heavy` full proxy, `heavy` drag proxy; JSON `variant` per series = `Variant::label()`.
- [ ] **Step 4: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen-gpu -- --nocapture'`. Expected: PASS, goldens `geprueft 56, Stufe fehlt 8, PNG fehlt 0` (as Task 1), unchanged deviations (compare the golden table with the Task 1 run; max deviation stays ≤ 1/255 per row, record mean-ΔE changes).
- [ ] **Step 5: Measure.** `tb-status` quiet, `BENCH5`, then `STATS uber`, `STATS plain`, `STATS masks`, `STATS tca`, `STATS codegen-plain`. Ledger „Task 2“: per gate worst/mean of 5, `gpu_wall_ms_p50` per series, instruction counts per variant in run order. Apply ruling 5: `plain` vs `codegen-plain` decides codegen now (then re-measure); `plain` vs Task 1 `n3` decides whether stage 5 is mandatory in Task 9 (record the decision). **Stop criterion of this task is the record, not green** (ruling 1).
- [ ] **Step 6: Commit** `feat(gpu): Geometrie, Linse und Masken im Shader (Prototyp), erste Messung N4` (+ ledger, pulled snapshot).
- [ ] **Step 7: `CLEAN`.**

### Task 3: `lumen-core` helpers: f64 UV matrix, mask tables, `EditMask`, crop display rect, profile automation, straighten rule

**Files:**
- Modify: `desktop/crates/lumen-core/src/{mask.rs,edit_state.rs,mask_serializer.rs,transform.rs,lens_profile.rs,auto_straighten.rs}`, `desktop/crates/lumen-sidecar/src/*` (only where `PresetMask` is named on the edit-state path)
- Test: `desktop/crates/lumen-core/tests/{mask.rs,transform.rs,lens.rs,straighten.rs}`

**Interfaces:**
- Produces: `impl MaskKind { pub const ALL: [MaskKind; 2]; pub const fn max_count(self) -> usize }` (4/4, from `MAX_LINEAR_MASKS`/`MAX_RADIAL_MASKS`); `pub fn count_by_kind(masks: &[MaskInstance], kind: MaskKind) -> usize`.
- Produces: `pub type EditMask = PresetMask;` in `edit_state.rs`; `ImageEditState.masks: Vec<EditMask>`; edit-state path (`edit_state`, `mask_serializer::wire_to_masks`/`masks_to_wire`, sidecar validation) uses `EditMask`; presets/YAML keep `PresetMask`.
- Produces (`transform.rs`, ruling 11): `pub type UvMat3F64 = [f64; 9]`; `pub fn uv_transform_matrix_f64(crop: &CropRect, angle: f64, aspect: f64) -> UvMat3F64` (the existing f64 computation before `to_f32`; `uv_transform_matrix` becomes `to_f32(uv_transform_matrix_f64(…))`, vectors unchanged), `pub fn invert_uv_transform_f64(m: &UvMat3F64) -> Option<UvMat3F64>`, `pub fn apply_uv_f64(m: &UvMat3F64, u: f64, v: f64) -> (f64, f64)`.
- Produces: `pub fn crop_display_rect(crop: &CropRect, angle: f64, aspect: f64) -> CropRect`, `pub fn display_delta_to_source(du: f64, dv: f64, angle: f64, aspect: f64) -> (f64, f64)` (spec „transform.rs“, derivation `F(p) = 0.5 + L·(p − 0.5)`, `L = D⁻¹RD`, computed in f64).
- Produces: `pub fn auto_lens(make: Option<&str>, model: Option<&str>, focal_len: Option<f64>) -> Option<(LensCorrection, &'static str)>` (over `profiles()`, `find_lens_profile`, `profile_to_correction`; empty strings behave like `None` inside `find_lens_profile`).
- Produces: `pub fn next_straighten_angle(current: f64, r: Option<&StraightenResult>) -> Option<f64>` (`None` if no result or `confidence < MIN_APPLY_CONFIDENCE`; else `current + angle_rad`, unclamped).

- [ ] **Step 1: Write the failing tests.** `mask.rs`: `max_count_je_art`, `zaehlen_je_art`, `alle_arten_vollstaendig` (`MaskKind::ALL.len() == 2`, each `max_count` sums to `MAX_TOTAL_MASKS`). `transform.rs`: `f64_matrix_wie_f32` (random crops/angles/aspects: `uv_transform_matrix` == `to_f32(uv_transform_matrix_f64)` exactly, and element-wise within 1e-6), `anzeige_rect_identitaet_bei_null_grad` (θ = 0 → input rect; delta identity), `anzeige_mitte_gegen_matrix` (θ = 0.1745, aspect 1.5, crop x0 0.05 y0 0.1 w 0.4 h 0.4: `apply_uv_f64(F64, mitte(display)) == mitte(crop)` within 1e-12 with `F64 = uv_transform_matrix_f64(IDENTITY, θ, a)`, size unchanged), `anzeige_ecken_bilden_auf_crop_ab` (the four display corners map through `F64` onto `c + L·(±w/2, ±h/2)`, L written out in the test from the spec formula, 1e-12), `anzeige_rect_analytisch` (crop x0 0.0 y0 0.2 w 0.5 h 0.6, θ = +0.17453292519943295 in the sign convention of `uv_transform_matrix`, aspect 1.5: display rect == `0.5 + L⁻¹·(c − 0.5) ± size/2` within 1e-9; the builder pins the resulting `x0`/`y0` as literals in the test and records them in the ledger), `rahmen_ragt_bei_drehung_heraus` (same function, a crop the builder picks at the left edge such that the analytic display `x0 < 0`; asserts `x0 < 0` and equality with the analytic value within 1e-9), `delta_linear` (`display_delta_to_source(2du, 2dv) == 2·(…)`). `lens.rs`: `auto_lens_treffer` (Nikon/„NIKON D7100“/18 mm → id `nikon-d7100-dx-wide`, distortion −0.7), `auto_lens_ohne_make`, `auto_lens_leerer_make` (`Some("")` behaves like `None`), `auto_lens_brennweite_fehlt` (first D7100 profile), `auto_lens_grenzen_inklusiv` (focal 35 → `-dx-wide`), `auto_lens_kein_z_modell` (Nikon Z 6_3 → `None`). `straighten.rs`: `naechster_winkel_additiv` (0.02 + 0.03 → 0.05), `naechster_winkel_schwelle` (confidence 0.149 → `None`, 0.15 → `Some`), `naechster_winkel_ohne_ergebnis`.
- [ ] **Step 2: Run** `cargo test -p lumen-core --test mask --test transform --test lens --test straighten` (local). Expected: FAIL.
- [ ] **Step 3: Implement.** `MaskShape`/`MaskKind` stay without `#[non_exhaustive]`; every `match` over them stays exhaustive (no `_ =>`).
- [ ] **Step 4: Run** `TB 'cargo test -p lumen-core -p lumen-sidecar'`. Expected: PASS. Then locally `git -C $R diff --exit-code schemas/` (the testbox copy has no usable `.git`: the worktree's `.git` is a gitdir file pointing to a CachyTop path). Expected: exit 0, schema unchanged.
- [ ] **Step 5: Commit** `feat(core): f64-UV-Matrix, Maskentabellen, EditMask, Crop-Anzeigerechteck, Profil-Automatik, Begradigen-Regel`
- [ ] **Step 6: `CLEAN`.**

### Task 4: `lumen-core::editor` geometry and mask actions with TS vectors

**Files:**
- Modify: `desktop/crates/lumen-core/src/editor/{actions.rs,state.rs,mod.rs}`, `frontend/scripts/vectors/editor_store.ts`, `desktop/crates/lumen-core/tests/editor_store.rs`, fixture `tests/fixtures/editor_store.json` (regenerated; second file `editor_store_n4.json` only if the first exceeds 64 KiB)
- Test: `tests/editor_store.rs`, unit tests in `actions.rs`

**Interfaces:**
- Consumes: `count_by_kind`, `MaskKind::max_count` (Task 3).
- Produces (all `&mut self`, `now: Millis` last, spec table „Aktionen“ with `store.ts` lines): `set_crop_rect(r: CropRect, now)`, `set_straighten_angle(a: f64, now)`, `set_lens_correction(partial: LensPartial, source: LensSource, now)` with `#[derive(Debug, Default, Clone, Copy, PartialEq)] pub struct LensPartial { pub distortion: Option<f64>, pub vignette: Option<f64>, pub tca_r: Option<f64>, pub tca_b: Option<f64> }` and `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum LensSource { Manual, Auto }`, `set_lens_profile(id: Option<String>, now)`, `reset_geometry(now)`, `add_mask(kind: MaskKind, now) -> Option<MaskId>`, `remove_mask(id: &MaskId, now)`, `select_mask(id: Option<&MaskId>)`, `set_linear_mask_point(id: &MaskId, which: LinearPoint, uv: PointUv, now)` with `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub enum LinearPoint { P1, P2 }`, `set_radial_mask_center(id, uv, now)`, `set_radial_mask_radii(id, rx: f64, ry: f64, now)`, `set_mask_feather(id, f: f64, now)`, `set_mask_local_adjustment(id, key: LocalAdjKey, v: f64, now)`, `remove_selected_mask(now)`, `clear_masks(now)`; `pub fn selected_mask(&self) -> Option<&MaskInstance>` (ruling 7). Header comment `actions.rs:7` → „Presets/Profile kommen mit N7“.
- Produces (`editor/mod.rs`, today `mod actions;` is private and only `AdjustmentsInput` is re-exported): `pub use actions::{AdjustmentsInput, LensPartial, LensSource, LinearPoint};`.
- Produces (vectors): ops `crop`, `angle`, `lens` (`{partial, source}`), `lensProfile`, `resetGeometry`, `addLinear`, `addRadial`, `removeMask(index | "unbekannt")`, `selectMask(index | null | "unbekannt")`, `linPoint(index, which, uv)`, `radCenter`, `radRadii`, `feather`, `local(index, key, v)`, `removeSelected`, `clearMasks`; checkpoint = N3 wire form + `selectedIndex`.

- [ ] **Step 1: Write the TS scenarios** in `editor_store.ts` (spec „Vektoren gegen TS“ mandatory list: every action alone incl. wrong kind, unknown id, NaN, limits radius 0.01 → 0.02, feather 1.5 → 1, angle 0.3 → 0.1745…; fifth mask of a kind → no change and no history; undo after removing the selected mask (mask back, `selectedIndex: null`) and a non-selected one (selection stays); lens slider `manual` after `set_lens_profile`; `reset_all` with masks; handle drag in 10 steps < 250 ms = one step) and the Rust ops in `spiele`. Rust unit tests: `auswahl_verwaist_ist_keine` (select, remove via undo path → `selected_mask() == None`), `auto_quelle_laesst_override` (`Auto` keeps `manual_lens_override == false`), `typen_oeffentlich` (compile-level: `lumen_core::editor::{LensPartial, LensSource, LinearPoint}` used from `tests/editor_store.rs`).
- [ ] **Step 2: Generate** `TBF 'pnpm vectors'` and copy `editor_store.json` back; check size (`wc -c` ≤ 65 536, else split per spec); `cargo test -p lumen-core --test editor_store --test fixture_budget` (local). Expected: FAIL (ops unknown).
- [ ] **Step 3: Implement** with the snapshot/guard semantics of the spec table („Snapshot … auch wenn sich nichts ändert“; „bewacht“ only for `add_mask` and `remove_selected_mask`). NaN in `set_straighten_angle` via `lumen_core::js::{max, min}`.
- [ ] **Step 4: Run** `TB 'cargo test -p lumen-core'` and `TBF 'LUMEN_VECTORS_CHECK=1 pnpm vectors'`. Expected: PASS, no drift; fixture budget green (record bytes).
- [ ] **Step 5: Commit** `feat(core): Geometrie- und Masken-Aktionen im Editor-Store, Vektoren gegen TS`
- [ ] **Step 6: `CLEAN`** and `ssh testbox 'rm -rf ~/work/lumen-n4/frontend/node_modules'`.

### Task 5: `lumen-core::editor::overlay` (handle positions, hit test, drag and key math, value texts)

**Files:**
- Create: `desktop/crates/lumen-core/src/editor/overlay.rs`, `desktop/crates/lumen-core/tests/editor_overlay.rs`
- Modify: `desktop/crates/lumen-core/src/editor/mod.rs`

**Interfaces:**
- Consumes: `crop_display_rect`, `display_delta_to_source`, `uv_transform_matrix_f64`, `invert_uv_transform_f64`, `apply_uv_f64` (Task 3); `LinearPoint` (Task 4); `update_crop_on_drag`, `clamp_crop_rect`, `nudge_delta`; `lumen_core::editor::view::Rect` (screen image rect, `min`/`size`, as returned by `image_rect()`).
- Produces: `pub struct OverlayCtx { pub image: view::Rect, pub crop: CropRect, pub angle: f64, pub aspect: f64, pub crop_mode: bool }` with `forward(&self) -> UvMat3F64` (= `uv_transform_matrix_f64(crop_mode ? IDENTITY : crop, angle, aspect)`) and `inverse(&self) -> UvMat3F64`; `#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum HandleId { Crop(CropHandle), CropMove, LinearP1, LinearP2, RadialCenter, RadialRx, RadialRy }`; `pub const HANDLE_HIT_PX: f64 = 24.0`; `pub fn crop_frame(ctx: &OverlayCtx) -> [(f64, f64); 4]` (screen corners nw, ne, se, sw of `crop_display_rect`); `pub fn crop_handles(ctx) -> Vec<(HandleId, (f64, f64))>`; `pub fn mask_handles(ctx, m: &MaskInstance) -> Vec<(HandleId, (f64, f64))>` (radial rx/ry at `inverse(c + (rx, 0))`, `inverse(c + (0, ry))`, spec decision 4); `pub fn radial_outline(ctx, m: &RadialMask) -> Vec<(f64, f64)>` (64 points); `pub fn hit_test(ctx, pointer: (f64, f64), selected: Option<&MaskInstance>) -> Option<HandleId>` (priority mask handles → crop handles → crop move, crop only when `crop_mode`); `#[derive(Clone, Debug, PartialEq)] pub enum OverlayEdit { Crop(CropRect), LinearPoint { id: MaskId, which: LinearPoint, uv: PointUv }, RadialCenter { id: MaskId, uv: PointUv }, RadialRadii { id: MaskId, rx: f64, ry: f64 } }` (ruling 13); `#[derive(Clone, Debug, PartialEq)] pub struct DragStart { pub pointer: (f64, f64), pub crop: CropRect, pub mask: Option<MaskInstance> }` (state at drag start, so a drag is absolute from the start for crop **and** masks); `pub fn drag(ctx, h: HandleId, start: &DragStart, pointer: (f64, f64), ratio: AspectRatio) -> Option<OverlayEdit>` (crop per spec „Ziehen“ steps 1–2, only in source UV; masks per spec „Ziehen“ from `start.mask` incl. unclamped `src` for rx/ry and the grab offset of the centre); `pub fn nudge(ctx, h: HandleId, key: &NudgeKey, ratio: AspectRatio, m: Option<&MaskInstance>) -> Option<OverlayEdit>` (spec „Tasten“, rx/ry fallbacks and `max(0.01, …)`; uses the current mask); `pub enum PositionValue { Point { x_pct: f64, y_pct: f64 }, Radius { pct: f64 } }`, `pub fn position_value(ctx: &OverlayCtx, h: HandleId, m: Option<&MaskInstance>) -> PositionValue` (source UV in percent: crop handles/move = the handle's source point, mask points/centre = the point, rx/ry = the radius) and `pub fn position_text(v: &PositionValue) -> String` („x 50 %, y 25 %“, „Radius 25 %“; `round` via `lumen_core::js`, narrow no-break space as in the spec text).
- Produces (`editor/mod.rs`): `pub mod overlay;`.

- [ ] **Step 1: Write the failing tests** in `editor_overlay.rs`: `griffe_bei_null_grad_wie_web` (radial rx/ry positions equal the web's axis projection at θ = 0), `griffe_mit_drehung_auf_ellipse` (θ = 0.1: handle == `inverse(c + (rx, 0))` mapped to screen, 1e-9), `trefferprioritaet` (mask handle over a crop handle wins; crop handle over move area), `crop_nur_im_crop_modus`, `flaeche_verschieben_klemmt_in_quelle` (move to the far right → `x0 == 1 − w`), `griff_zieht_mit_verhaeltnis` (1:1, se corner → `w·aspect == h` before final clamp), `rahmen_ecken_gleich_ausgabe_am_rand_bei_10_grad` (after a handle and a move drag at the edge, `crop_frame` corners map through `forward` onto the corners of the stored crop's output region within 1e-9; the same corners through the f32 `uv_transform_matrix` within 1e-6), `erster_zug_ohne_weg_aendert_nichts`, `zentrum_zug_mit_greifversatz` (grab the centre 5 px off, move 10 px in 5 steps, each call with the same `DragStart` → centre moved exactly by 10 px in UV, not 5·10), `radius_zug_absolut` (rx drag in 3 steps from the same `DragStart` → result depends only on the last pointer), `zeiger_ausserhalb_geklemmt` (mask point drag outside the image → uv clamped 0..1), `radius_tasten_rueckfall` (rx: ArrowUp → +0.01; ry: ArrowRight → +0.01; rx at 0.012 with ArrowLeft+Shift → 0.01 floor), `radius_zug_ungeklemmt` (rx drag beyond the image → `|src.u − c.u|` > 0.5), `edit_traegt_masken_id` (drag on mask b returns `id == b`), `positionstexte` (`position_text(Point 50/25)` == „x 50 %, y 25 %“, `Radius 25` == „Radius 25 %“, 12.5 rounds like JS `Math.round`).
- [ ] **Step 2: Run** `cargo test -p lumen-core --test editor_overlay` (local). Expected: FAIL.
- [ ] **Step 3: Implement** (pure, no egui; f64 throughout via the Task 3 f64 helpers, never through `UvMat3`).
- [ ] **Step 4: Run** `cargo test -p lumen-core --test editor_overlay && cargo clippy -p lumen-core --all-targets -- -D warnings`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): Overlay-Mathematik fuer Crop, Verlauf und Radial`

### Task 6: `lumen-core::editor::keys`: `R`, Esc stage 4, N4 command IDs

**Files:**
- Modify: `desktop/crates/lumen-core/src/editor/keys.rs`, `desktop/app/lumen/src/keymap.rs` (test at `:211`), `desktop/app/lumen/src/input.rs` (`escape_step` call and exhaustive `match` at `:156-165`), `desktop/crates/lumen-core/tests/editor_keys.rs`

**Interfaces:**
- Produces: `cmd::{GEOMETRY_CROP_TOGGLE, GEOMETRY_AUTO_STRAIGHTEN, GEOMETRY_RESET, MASK_ADD_LINEAR, MASK_ADD_RADIAL, MASK_REMOVE_SELECTED}` (ruling 6); `BINDINGS` entry `R` plain → `GEOMETRY_CROP_TOGGLE` (single-key lock rule 4, `Need::Editable`); `RESERVED: [(Chord, &str); 2]` (P, Ctrl+E); `pub fn escape_step(popup_open: bool, modal_open: bool, picker_active: bool, crop_mode: bool) -> EscStep` with `EscStep::LeaveCrop` after `EndPicker`.
- Produces (app, interim): `input.rs` passes `crop_mode: false` and gets a `EscStep::LeaveCrop` arm that pushes `cmd::ESCAPE` and returns `false` like `EndPicker` (unreachable until Task 13 passes the real flag).

- [ ] **Step 1: Write the failing tests:** `r_schaltet_crop` (`R` without modifier, editable → `GEOMETRY_CROP_TOGGLE`), `r_nicht_bei_texteingabe`, `r_nicht_ohne_bearbeitbares_bild`, `r_nicht_reserviert`, `esc_reihenfolge_mit_crop` (picker + crop → `EndPicker`, then crop alone → `LeaveCrop`, nothing → `Nothing`), `hilfe_zeigt_r` (`shortcut_table()` contains a row for `GEOMETRY_CROP_TOGGLE` with „R“). Adapt `keymap.rs:211`.
- [ ] **Step 2: Run** `cargo test -p lumen-core --test editor_keys` (local). Expected: FAIL.
- [ ] **Step 3: Implement**, including the `input.rs` interim arm; check with `TB 'cargo check -p lumen --all-targets'`.
- [ ] **Step 4: Run** `TB 'cargo test -p lumen-core && cargo test -p lumen --lib keymap && cargo clippy -p lumen --all-targets -- -D warnings'`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): Taste R fuer Beschneiden, Esc-Stufe Crop verlassen, Befehls-IDs N4`
- [ ] **Step 6: `CLEAN`.**

### Task 7: `lumen-gpu` completion: raster seam (binding 7), background variants, output size, readback timeout, upload on change

**Files:**
- Modify: `desktop/crates/lumen-gpu/src/{pipeline.rs,shader.rs,error.rs,lib.rs,variant.rs,shaders/develop.wgsl}`, `tests/{wgsl_codegen.rs,readback.rs}` + snapshot, `desktop/tools/bench/src/measure.rs` (wait for variants)
- Create: `desktop/crates/lumen-gpu/tests/variants.rs`

**Interfaces:**
- Consumes: Task 2 types.
- Produces: binding 7 `mask_raster: texture_2d_array<f32>` 1×1×1 `R8Unorm` placeholder (value 0, `FRAGMENT`, declared, not read; its view is created with `dimension: Some(TextureViewDimension::D2Array)` — the default view of a 1-layer texture is `D2` and fails validation against `texture_2d_array`); prelude `RASTER_BASE: u32 = RADIAL_BASE + MAX_RADIAL_MASKS` (unused); `Masks.counts.z` always 0.
- Produces: `Developer::new` builds only `Variant::UBER` synchronously and spawns thread `lumen-pipelines` for the other `Variant::COUNT − 1` in the same output format (`Arc<Mutex<[Option<RenderPipeline>; Variant::COUNT]>>`); `pub fn Developer::wait_variants(&self)` (tests/bench only); render picks the most specific **finished** variant, else UBER; build failure → stderr + `LUMEN_DIAG` note, UBER stays. `render_to_rgba8` with a different output format builds only UBER in `READBACK_FORMAT`; renders into `output_size(src.w, src.h, p)`.
- Produces (test hooks, all `#[doc(hidden)]`): `Developer::__new_paused(gpu) -> (Developer, PipelineGate)` (the `lumen-pipelines` thread waits until `PipelineGate::release()`); `Developer::__pipeline_count(&self) -> usize`; `Developer::__new_failing(gpu, fail: Variant)` (fault injection: building `fail` returns an error).
- Produces (readback): `poll(PollType::Wait { submission_index: Some(idx), timeout: Some(READBACK_TIMEOUT) })` with `READBACK_TIMEOUT = 10 s` (today `wait_indefinitely()` at `pipeline.rs:443` blocks before any channel timeout); `PollError::Timeout` → `GpuError::ReadbackTimeout`; the following `recv_timeout(READBACK_TIMEOUT)` on the map channel maps its timeout to the same error.
- Produces: `Geo`/`Masks` written only when bytes change; `#[doc(hidden)] pub fn Developer::__uniform_uploads(&self) -> (u64, u64)`.

- [ ] **Step 1: Write the failing tests:** `wgsl_codegen.rs` `raster_basis_im_prelude` (+ snapshot, `PULL_SNAP`), `bindung_7_im_layout` (bind group layout entry 7 present **and** one render succeeds with the placeholder bound; also passes on WARP); `variants.rs`: `uber_sofort_bereit` (`__new_paused`; first render → `__last_variant() == Variant::UBER`; `release()` + `wait_variants()`; params without masks/TCA → `__last_variant() == Variant::PLAIN` and bytes equal to the UBER render), `nach_warten_spezifisch` (`wait_variants`, params without masks → `Variant::PLAIN`; masks → masks variant; by `Variant::ALL`, no struct literals), `ausgabeformat_abweichend_nur_uber` (`render_to_rgba8` with a non-display format → `__pipeline_count() <= Variant::COUNT + 1` and the readback pipeline is UBER), `pipeline_fehler_behaelt_uber` (`__new_failing(PLAIN)`: `wait_variants()` returns, render without masks still uses UBER, bytes valid, stderr line captured via the diag hook), `uniforms_nur_bei_aenderung` (3 renders same params → `(1, 1)`; change exposure only → still `(1, 1)`; change a mask → `(1, 2)`; change crop → `(2, 2)`), `nan_maske_rendert_wie_ohne` (action-style NaN feather mask → bytes equal to no mask); `readback.rs`: `render_to_rgba8_in_crop_groesse` (crop 0.1/0.15→0.85/0.9 on the 512×341 golden source → length = `output_size` w·h·4), `readback_timeout_ist_fehler` (unit test on the extracted wait helper: `PollError::Timeout` → `ReadbackTimeout`; never-sending channel with 10 ms → `ReadbackTimeout`).
- [ ] **Step 2: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen-gpu --test variants --test readback --test wgsl_codegen'`. Expected: FAIL.
- [ ] **Step 3: Implement.** Bench and all GPU tests that compare bytes call `wait_variants()` first and check the specific variant (spec decision 31).
- [ ] **Step 4: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen-gpu'`, lavapipe goldens + `variants`, `R 'goldens'`. Expected: PASS, goldens 56 on anv/llvmpipe/radv.
- [ ] **Step 5: Commit** `feat(gpu): Raster-Naht Bindung 7, Varianten im Hintergrund, Ausgabegroesse, Readback-Timeout`
- [ ] **Step 6: `CLEAN`.**

### Task 8: Goldens 70 (7 new sets with `edit`)

**Files:**
- Modify: `frontend/golden/{sets.ts,harness.ts}`, `frontend/src/editor/Canvas.tsx` (export `buildMasksUniforms`, pure move if needed into `webgl.ts`), `desktop/crates/lumen-gpu/tests/goldens.rs`, `desktop/crates/lumen-gpu/tests/common/golden.rs` (serde of `edit`), `tests-fixtures/goldens/` (new PNGs + `sets.json`)

**Interfaces:**
- Produces: `GoldenSet.edit?: { crop?, straightenAngle?, lensCorrection?, masks? }` (wire form of `ImageEditState`), `sets.json` key `edit`; Rust `#[derive(Deserialize)] #[serde(rename_all = "camelCase", deny_unknown_fields)] struct GoldenEdit { crop: Option<CropRect>, straighten_angle: Option<f64>, lens_correction: Option<LensCorrection>, masks: Option<Vec<EditMask>> }` (field types deserialize the camelCase wire keys, e.g. `tcaR`) → `DevelopParams::with_geometry/with_masks` (masks via `wire_to_masks` + `CountingIds`); `UMSETZBAR_N4` = N3 list + `crop-rotate`, `lens-distortion-vignette`, `lens-tca`, `mask-linear`, `mask-radial`, `masks-max`, `geo-combo-pv1`; `GEPRUEFT_N4 = 70`; `sets.len() == 30`; `NOCH_NICHT_IM_SHADER` stays empty.

- [ ] **Step 1: Write the sets** exactly per spec table „Neue Sets“ (`masks-max`: 4 linear + 4 radial, feather 0.2–0.8, one mask with local values 0, one degenerate linear p1 = p2; builder picks the remaining values and records them in the ledger). Harness: without `edit` the call stays byte-for-byte today's; with `edit` the spec call (`uvTransformMatrix(crop, angle, small.width/small.height)`, …, `cropOutputSize(…)`, `tcaR`, `tcaB`).
- [ ] **Step 2: Generate** `TBF 'pnpm golden'`, copy `tests-fixtures/goldens` back. Check: `git diff --stat tests-fixtures/goldens` shows **no** modified existing PNG (only new files and `sets.json`); `cd frontend && pnpm test` (TBF) green.
- [ ] **Step 3: Write the Rust side:** tests `golden_edit_parst_sets_json` (every `edit` in `sets.json` deserializes; a wrong key fails), `noch_nicht_im_shader_leer` (`assert!(NOCH_NICHT_IM_SHADER.is_empty())`), and the end-of-N3 assertion at `goldens.rs:191` becomes `assert_eq!(erwartet, GEPRUEFT_N4, "Ende N4: Formel")`. Run `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen-gpu --test goldens -- --nocapture'`. Expected: `geprueft 70, Stufe fehlt 8, PNG fehlt 0` (`Stufe fehlt` unchanged from the Task 1 run and the N3 ledger: 4 N5 sets × 2 fixtures; the 7 new sets are all implementable).
- [ ] **Step 4: Run** lavapipe and `R 'goldens'`. Expected: 70/70 on anv, llvmpipe, radv; adapter table + new PNG sizes into the ledger.
- [ ] **Step 5: Commit** `test(goldens): 7 Sets fuer Geometrie, Linse und Masken, 70 Vergleiche`
- [ ] **Step 6: `CLEAN`** and `ssh testbox 'rm -rf ~/work/lumen-n4/frontend/node_modules'`.

### Task 9: Performance ladder stages 2–5

**Files:**
- Modify: `desktop/crates/lumen-gpu/src/{shaders/develop.wgsl,masks.rs,pipeline.rs,shader.rs,variant.rs}` as the stages require; `desktop/crates/lumen-gpu/tests/{masks_stage.rs,variants.rs}`; ledger

**Interfaces:**
- Produces (only if stage 3 is kept): binding 6 (`Masks`) visibility `VERTEX | FRAGMENT` (the vertex shader reads the coefficients); layout tests `geo_layout_wie_wgsl`/`masken_layout_wie_wgsl`/`bindung_7_im_layout` re-run, also on WARP (Task 19).
- Produces (only if stage 5 is taken): `Variant { masks, tca, lens: bool }` (`COUNT` 8, `LENS_STAGE` override, `for_params`: lens iff `flags.x != 0 || flags.y != 0`), `lumen-pipelines` builds all `COUNT − 1`; everything else is internal.

Start: the Task 7/8 state. Each stage: `tb-status` quiet, implement, goldens 70 on anv (+ lavapipe at the end of the task), `BENCH5`, ledger row (stage, worst/mean per gate, `gpu_wall_ms_p50` per series, `STATS` of the affected variants). **Stop criterion (checked after every stage):** worst of 5 `edit_p95` < 8 and mean ≤ 7.6; worst `heavy_p95` < 9.6 and mean ≤ 9.2; worst `heavy_drag_p95` < 8; worst `core_p95` < 8; and, if ruling 5 made stage 5 mandatory, stage 5 done. When met, stop and skip the remaining stages (ledger: „Stufe n–5 nicht nötig“). **Revert rule:** each stage names its target series — stages 2–4: `edit` and `heavy`; stage 5: `core` — and is reverted if the mean over the 5 runs of `gpu_wall_ms_p50` does not improve by ≥ 0.05 ms in at least one target series (ledger row stays).

- [ ] **Step 1: Check the stop criterion** on the Task 8 state (`BENCH5`). If met: ledger entry, go to Step 7.
- [ ] **Step 2: Stage 2**, rounding-equal rewrites (shared `dc`/`dr2`, `eff` vec4 ops, common subexpressions; N3 Task 9 style). Golden table unchanged (max deviation per row equal).
- [ ] **Step 3: Stage 3**, affine mask parts as vertex varyings for up to 2 linear + 2 radial (builder may take fewer, spec „Offen für den Builder“); binding 6 becomes `VERTEX | FRAGMENT` (Interfaces); test `varyings_wie_fragment` (bytes within 1/255 of the Task 8 render for `masks-max` and `geo-combo-pv1`); re-run the layout tests. If reverted, binding 6 goes back to `FRAGMENT`.
- [ ] **Step 4: Stage 4**, radial bounding-box skip (`if (any(abs(q) > box)) { continue; }` with `box` from the ramp-extended ellipse, packed in `ramp.zw`); test `bbox_exakt_null_ausserhalb` (CPU formula: outside the box factor == 0 exactly). The heavy set stays as fixed in ruling 3.
- [ ] **Step 5: Stage 5**, `LENS_STAGE` variant (helps `core_p95`/N3 set). Tests: `varianten_gleich_uber` extended to all 8 combinations (each specific variant byte-equal to UBER on params it covers), `for_params_linsen_flag` (N3 set → `lens == false`; `frame_edit` → `true`), `nach_warten_spezifisch` over `Variant::ALL`. Update `Variant::COUNT`/`ALL`, the `lumen-pipelines` build list and the pipeline-count assertion of `ausgabeformat_abweichend_nur_uber`.
- [ ] **Step 6: If a limit is still missed after stage 5** (worst of 5 ≥ limit): for `edit_p95` or `core_p95` stop and report to Manuel with the ledger numbers (spec stage 7; the only allowed question). For `heavy_*` (limit or work goal missed): continue with Task 10. If all limits hold but a work goal is missed: ledger + report line to Manuel, not blocking (ruling 1).
- [ ] **Step 7: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen-gpu'` + lavapipe + `R 'goldens'` (70/70 each) and `STATS` for the final variants.
- [ ] **Step 8: Commit** per kept stage, `perf(gpu): Leistungsleiter Stufe <n> (<kurz>)`; final ledger commit `docs(n4): Leistungsleiter Ergebnis`.
- [ ] **Step 9: `CLEAN`** (keep `target/release`).

### Task 10: Δ-field for the heavy sets (conditional, ruling 9)

**Files:**
- Create: `desktop/crates/lumen-gpu/src/delta_field.rs`, `src/shaders/mask_delta.wgsl`, `tests/delta_field.rs`
- Modify: `pipeline.rs`, `variant.rs`, `develop.wgsl`, `shader.rs`, `timer.rs` (if needed), `tests/variants.rs`, `desktop/tools/bench/src/measure.rs`, `desktop/app/lumen/src/diag.rs` (timing span only)

**Interfaces:**
- Produces: a pre-pass writing `Σ mᵢ·localᵢ` (vec4: exposure, contrast, saturation, temperature) into an `Rgba16Float` texture of the target size (reallocated with the output targets, inside the OOM scope; the drag target has its own, so `heavy_drag` uses Δ on the drag proxy too); develop reads it at **binding 8** (`delta_field: texture_2d<f32>`, `FRAGMENT`, a 1×1 zero placeholder when the variant does not use it) with `textureLoad` at the fragment position, in a new variant flag `delta: bool` (`Variant::COUNT` doubles, `DELTA_STAGE` override). `Variant::for_params(geo, masks)` keeps its signature: `delta` iff `masks.counts.x + masks.counts.y > DELTA_MIN_MASKS` (builder sets the threshold from measurement, ≥ 5 per spec „lohnt erst ab ~5 Masken“) — never for `FRAME_EDIT` (2 masks).
- Produces (timing): the `GpuTimer` span starts before the Δ pass and ends after the develop pass (bench and `LUMEN_DIAG`), so `heavy_p95`/`heavy_drag_p95` include the pre-pass.

- [ ] **Step 0: Skip check.** Task 9 met the heavy limits and work goals → ledger „Task 10 nicht nötig“ with the numbers; commit the ledger only; done (no `CLEAN` needed).
- [ ] **Step 1: Write the failing tests:** `bindung_8_im_layout` (entry 8 present, render with placeholder succeeds; also on WARP), `delta_wie_analytisch` (`masks-max` and `heavy` params: delta variant bytes within 1/255 of the analytic variant on the D7100 source), `frame_edit_nie_delta` (`let p = frame_edit(base); Variant::for_params(&Geo::new(&p, w, h), &pack_masks(&p.masks)).delta == false`), `heavy_drag_mit_delta` (heavy params on the drag target → `__last_variant().delta`), `zeitmessung_umfasst_delta_pass` (timer query pair brackets both passes: a test hook reports the pass labels between start and end), `varianten_vollstaendig` (`Variant::ALL` all built by `wait_variants`, each byte-equal to UBER on params it covers).
- [ ] **Step 2: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen-gpu --test delta_field --test variants'`. Expected: FAIL.
- [ ] **Step 3: Implement**; update `Variant::ALL`, the `lumen-pipelines` build list, `variants.rs` and the pipeline-count assertion.
- [ ] **Step 4: Run** goldens 70 (anv, lavapipe, radv) and `BENCH5`; ledger: worst/mean per gate and `gpu_wall_ms_p50` of `heavy`/`heavy_drag` with and without Δ. Expected: all limits met. If `heavy_p95` or `heavy_drag_p95` is still at or above its limit: stop, report to Manuel with numbers (limits are not loosened). Work goal missed with limits met: ledger + report line, not blocking.
- [ ] **Step 5: Commit** `perf(gpu): Delta-Feld fuer viele Masken (heavy)`
- [ ] **Step 6: `CLEAN`.**

### Task 11: Sidecar read rule „unknown tag = newer version“; `format` in `Editable`

**Files:**
- Modify: `desktop/crates/lumen-sidecar/src/read.rs` (`walk`), `desktop/crates/lumen-raw/src/{staged.rs,lib.rs}` (`StageEvent::Editable { …, format: SourceFormat }`), callers with exhaustive matches (`tools/bench/src/measure.rs`, `crates/lumen-gpu/tests/proxy_parity.rs`, `crates/lumen-raw/tests/staged.rs`, `app/lumen/src/loader.rs`)
- Test: `desktop/crates/lumen-sidecar/tests/read.rs`, `crates/lumen-raw/tests/staged.rs`

**Interfaces:**
- Produces: in stage 3 of `parse`, an object at a tagged-union position (all `oneOf` branches carry a `const` property under the same key; today `masks[].type`) whose tag value no branch knows → `Parsed::Newer`; tag not a string or missing → falls through to stage 4 → `Corrupt`.
- Produces: `StageEvent::Editable { proxy, meta, format: SourceFormat, … }` (from `detect_format`/`refine_format`), `LoaderEvent::Editable { …, format: SourceFormat }`.

- [ ] **Step 1: Write the failing tests:** `read.rs`: `unbekannter_tag_ist_neuer` (`{"type":"raster","localAdj":{…}}` → `Newer`), `unbekannter_tag_mit_fremden_schluesseln_ist_neuer`, `tag_als_zahl_ist_defekt`, `tag_fehlt_ist_defekt`, `bekannte_tags_unveraendert` (linear/radial file → `Ok`), `web_stand_4_plus_4_rundreise` (4+4 masks, `crop: null`, `straighten_angle`/`tca_r` aliases → `Ok`, `to_bytes` stable on second round), `n3_datei_mit_masken_unveraendert` (bytes in → parse → `to_bytes` equal). `staged.rs`: `editable_traegt_format` (D7100 → `SourceFormat::Raw(_)`, temp JPEG with EXIF → `Jpeg`).
- [ ] **Step 2: Run** `cargo test -p lumen-sidecar --test read` (local) and `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen-raw --test staged editable_traegt'`. Expected: FAIL.
- [ ] **Step 3: Implement**; schema file unchanged (`git -C $R diff --exit-code schemas/` locally).
- [ ] **Step 4: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen-sidecar -p lumen-raw && cargo test -p lumen-gpu --no-run && cargo build -p lumen-bench -p lumen'`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(sidecar): unbekannte Maskenart gilt als neuere Version; Quellformat im Editable-Ereignis`
- [ ] **Step 6: `CLEAN`.**

**Gate before Task 12:** the Task 9/10 ledger shows all four gates green as worst of 5 below the limit (`core_p95` < 8, `edit_p95` < 8, `heavy_p95` < 9.6, `heavy_drag_p95` < 8; ruling 1). Otherwise no app task starts. A missed work goal is reported, not blocking.

### Task 12: App render path: full state → `DevelopParams`, output-size targets, skip unchanged renders

**Files:**
- Modify: `desktop/app/lumen/src/{app.rs,render.rs,render/fake.rs,session.rs,strings.rs,ui/viewport.rs}`, `desktop/crates/lumen-gpu/src/error.rs`
- Test: `desktop/app/lumen/tests/{ui_viewport.rs,session.rs}`, `tests/common/mod.rs` (fake renderer records params + target sizes, can be told to fail target allocation with OOM)

**Interfaces:**
- Consumes: `Geometry`, `output_size`, `DevelopParams::with_geometry/with_masks` (Task 1), `selected_mask`.
- Produces (lumen-gpu): `GpuError::OutOfMemory` (from a popped `ErrorFilter::OutOfMemory` scope around target allocation), text from `strings` on the app side.
- Produces (app): `RenderError` gains `pub oom: bool` (`From<GpuError>` sets it for `OutOfMemory`; the fake renderer can return it); `ViewUi { …, crop_mode: bool, aspect: AspectRatio }` (`reset_for_new_image` sets only `crop_mode = false`, `aspect` stays, ruling 12); `fn LumenApp::develop_params(&self, bypass: bool) -> DevelopParams` (crop identity in crop mode; masks = `state.masks`); `Renderer::render` resizes targets when `output_size` differs (in `logic()`, `push_error_scope(OutOfMemory)`, egui ids re-pointed via `update_egui_texture_from_wgpu_texture`, `GpuTimer::invalidate()`, `before_dirty = true`); `RenderError { oom: true, .. }` → banner `strings::CROP_OOM` = „Zu wenig Grafikspeicher für diesen Ausschnitt.“, old targets stay; render skipped when params and target equal the last render; `before_dirty` on every geometry/lens change (not on mask changes: the before side has no masks); pan clamped after leaving crop mode (spec `:536`); `pending_features` without masks/crop/lens and `PENDING_MASKS`/`PENDING_CROP`/`PENDING_LENS` removed.

- [ ] **Step 1: Write the failing tests** (kittest with the fake renderer): `crop_modus_rendert_identitaet` (crop set + `crop_mode` → recorded params crop identity, target = proxy size), `verlassen_aendert_zielgroesse`, `undo_crop_wechselt_zielgroesse_und_vorher` (compare on; undo of a crop → new target size, before side re-rendered), `undo_waehrend_zug_im_crop_modus` (crop mode on, slider drag in progress, Ctrl+Z → target size per the restored crop, egui texture id unchanged, `before_dirty` set, no panic), `pipette_nach_crop_trifft_texel` (texel coordinates use the cropped `out_full` size), `gleiche_parameter_kein_render`, `maskenauswahl_kein_render`, `seitenverhaeltnis_kein_render` (changing `ViewUi.aspect` alone → no render), `maskenaenderung_ohne_vorher_dirty` (local exposure of a mask → render, `before_dirty` stays false), `schwenk_nach_crop_geklemmt` (zoomed and panned to the edge, leave crop mode with a smaller output → pan clamped to the new bounds), `pending_banner_ohne_masken_crop_linse` (state with masks + crop + lens → no banner; sharpness 0.5 → N5 banner), `oom_banner_bei_zielanlage` (fake renderer returns `RenderError { oom: true }` → banner text, old targets stay, crop mode stays on).
- [ ] **Step 2: Run** `TB 'cargo test -p lumen --test ui_viewport --test session'`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen -p lumen-gpu --lib'`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): Geometrie und Masken im Render-Pfad, Zielgroesse folgt dem Zuschnitt`
- [ ] **Step 6: `CLEAN`.**

### Task 13: Commands, toolbar (crop toggle, group 2), crop mode, keys, strings, IDs

**Files:**
- Modify: `desktop/app/lumen/src/{commands.rs,keymap.rs,app.rs,input.rs,strings.rs,ui/toolbar.rs,ui/ids.rs,ui/menubar.rs}`
- Test: `desktop/app/lumen/tests/{commands.rs,ui_chrome.rs,ui_keys.rs,ui_ids.rs,glyphs.rs}`

**Interfaces:**
- Consumes: `cmd::*` and `escape_step(…, crop_mode)` (Task 6), `add_mask`, `count_by_kind`, `MaskKind::ALL`.
- Produces: bus rows per spec „Tastenbelegung“ (titles „Beschneiden“, „Automatisch begradigen“, „Geometrie zurücksetzen“, „Verlauf hinzufügen“, „Radialmaske hinzufügen“, „Maske entfernen“; all `needs_editable`; add commands disabled at `count_by_kind == max_count`); menu „Bearbeiten → Beschneiden/Geometrie zurücksetzen/Verlauf hinzufügen/Radialmaske hinzufügen“; toolbar crop toggle after bypass (`editor-crop-toggle`, „Beschneiden“/„Crop fertig“, tooltip „Beschneiden (R)“, AccessKit `toggled`), group 2 as rows over `MaskKind::ALL` (`editor-linear-mask-toggle` „+ Verlauf“ / „Linearen Verlaufsfilter hinzufügen“, `editor-radial-mask-toggle` „+ Radial“ / „Elliptische Radialmaske hinzufügen“); all new test IDs of spec „Barrierefreiheit und Test-IDs“ as constants in `ids.rs` (`ids.rs:198` branch for `geometry-section-toggle`/`lens-section-toggle`); `Polite` announcements „Beschneiden aktiv“, „Beschneiden beendet“, „Verlauf {k} hinzugefügt“, „Radial {k} entfernt“; pan disabled in crop mode; `input.rs` passes `view_ui.crop_mode` and the `LeaveCrop` arm leaves crop mode.

- [ ] **Step 1: Write the failing tests:** `crop_per_knopf_taste_menue` (button, `R`, menu each toggle; Esc leaves; Esc with picker first ends the picker), `bildwechsel_beendet_crop` (crop mode off after an image change, `ViewUi.aspect` 1:1 survives), `schwenken_im_crop_modus_aus`, `verlauf_viermal_fuenfter_deaktiviert` (and radial), `he_alles_deaktiviert`, `ansagen_crop_und_masken` (crop on/off, add via button, removal via `MASK_REMOVE_SELECTED` → „Radial 1 entfernt“), `alle_neuen_ids_mit_label` (every new constant exists in the AccessKit tree after opening the relevant UI and carries a label), `glyphen_n4` (`✕ · ° ±` render with the bundled fonts).
- [ ] **Step 2: Run** `TB 'cargo test -p lumen --test commands --test ui_chrome --test ui_keys --test ui_ids --test glyphs'`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `TB 'cargo test -p lumen'`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): Beschneiden-Modus, Werkzeugleiste Gruppe 2, Befehle und Tasten N4`
- [ ] **Step 6: `CLEAN`.**

### Task 14: Sidebar: 7 panels, host fields, mask list, local panel, geometry, lens

**Files:**
- Modify: `desktop/app/lumen/src/{builtin_panels.rs,strings.rs,ui/sidebar.rs,ui/panels.rs,ui/ids.rs,ui/slider.rs,settings.rs}`
- Create: `desktop/app/lumen/src/ui/mask_list.rs`
- Test: `desktop/app/lumen/tests/{ui_sidebar.rs,settings.rs}`, unit tests in `builtin_panels.rs` (`reihenfolge_und_ids` with 7 entries, test `:469` forbidding only „Detail“/„Lichter retten“, new `geometrie_und_objektiv_in_ihren_panels`)

**Interfaces:**
- Consumes: `selected_mask`, mask/lens/geometry actions (Task 4), `next_straighten_angle` (Task 3; the auto button only issues the command here, readback is Task 17), `ViewUi.aspect` (Task 12, ruling 12). The lens status text is derived from `EditorState.lens_profile_id` and `manual_lens_override` (no separate status type): `None` → „Kein Profil“, id → „<id> (auto)“, with override → „<id> (manuell überschrieben)“; an id unknown to `profiles()` is shown as stored (spec error table).
- Produces: `builtin_panels::all() -> [BuiltinPanel; 7]` in `after` chain `light → color → masks.local → hsl → curve → geometry → lens`; `panel_id::{MASKS_LOCAL = "builtin.masks.local", GEOMETRY = "builtin.geometry", LENS = "builtin.lens"}` and `panel_id::ALL: [&str; 7]` (today `[&str; 4]`, `builtin_panels.rs:29`); `PanelCache.panels: [BuiltinPanel; 7]` (today `:339`); `BuiltinPanel { …, chrome: SectionChrome, shown: fn(&EditorState) -> bool }`, `pub enum SectionChrome { Collapsible, Bare }`; `PanelCache` computes `pub struct SectionView { pub chrome: SectionChrome, pub shown: bool, pub container_test_id: Option<&'static str> }` per desc in `logic()`; `ids::panel_container(panel_id: &str, state: &EditorState) -> Option<&'static str>` (today one argument, `ids.rs:207`; all callers in `ui/sidebar.rs` updated; local panel → `local-mask-section`/`radial-mask-section` by exhaustive `match` on the selected kind); `pub struct MaskListView { pub rows: Vec<MaskRow> }`, `pub struct MaskRow { pub id: MaskId, pub kind: MaskKind, pub index: usize /* 1-based per kind */, pub selected: bool }` (owned, built in `logic()`, so `SidebarView<'a>` needs no new lifetime); `SidebarView { …, mask_list: Option<MaskListView> }`, `mask_list::show(ui, &MaskListView) -> Option<MaskListAction>` with `enum MaskListAction { Select(MaskId), Delete(MaskId) }`; `param_defs` table for `builtin.mask.{exposure,contrast,saturation,temperature,feather}`, `builtin.geometry.{straighten,aspect}`, `builtin.lens.{distortion,vignette,tca_r,tca_b}` (range, step, default, format, value text); `builtin.geometry.aspect` is a host field over `ViewUi.aspect` (read and write), not edit state; `ids::command_a11y_label` („Automatisch begradigen“); `ids::label_test_id` branch `builtin.lens` → `lens-profile-status`; `ChoiceStyle::Combo` drawn as egui `ComboBox`.
- Texts and formats exactly per spec „Seitenleiste“, „Geometrie-Sektion“, „Begradigen“, „Objektiv-Sektion“ (table with value texts and `lensValueText` port), „Maskenliste“, „Lokal-Panel“.

- [ ] **Step 1: Write the failing tests:** `sieben_panels_reihenfolge`, `geometrie_und_objektiv_in_ihren_panels` (unit: the geometry panel contains straighten + aspect + auto button + reset, the lens panel contains status + four sliders; spec `:349-350`), `lokal_panel_nur_mit_auswahl` (no selection → not drawn, no header, no `sections.builtin.masks.local` written), `maskenliste_vor_lokal_auch_ohne_auswahl`, `maskenliste_texte` („Masken (2)“, „Verlauf 1“, „Radial 1“, delete label „Verlauf 1 löschen“, `toggled` on the selected row, description „linear“/„radial“), `klick_auf_gewaehlte_bleibt_gewaehlt`, `loeschen_ueber_liste_angesagt` (delete „Radial 1“ in the list → `Polite` „Radial 1 entfernt“), `undo_nach_loeschen_ohne_auswahl` (mask back, local panel gone), `lokal_regler_und_uebergang` (prefixes `local-`/`radial-`, exposure shows „0.50“ two decimals, others `round(v·100)`, double click → 0, reset button `editor-reset-mask`/`editor-reset-radial`), `begradigen_gradanzeige` („2.5°“, „-0.3°“, value text equal, double click 0), `seitenverhaeltnis_combo` (five entries, change writes `ViewUi.aspect`, keeps the crop, no undo step), `objektiv_status` („Kein Profil“, „nikon-d7100-dx-wide (auto)“, after a slider „… (manuell überschrieben)“, state with id `unbekannt-xyz` → „unbekannt-xyz (auto)“ and the stored correction rendered), `objektiv_wertetexte` („0 % (keine Korrektur)“, „-70 % (Tonnenverzeichnung ausgleichen)“), `geometrie_zuruecksetzen` (also resets lens and profile; status „Kein Profil“ afterwards; the profile automation does not run again for this image, no further state change after `logic()`), `sektionen_auf_zu_gespeichert` (`sections.builtin.geometry`, `sections.builtin.lens` in `settings.toml`, default closed), `regler_zug_nutzt_drag_proxy` (straighten, lens, local sliders render `Target::Drag` while dragging).
- [ ] **Step 2: Run** `TB 'cargo test -p lumen --test ui_sidebar --test settings --lib builtin_panels'`. Expected: FAIL.
- [ ] **Step 3: Implement.** `PanelDesc`, `Widget`, WIT and the plugin spec stay unchanged (plugin sync tests must stay green without edits).
- [ ] **Step 4: Run** `TB 'cargo test -p lumen -p lumen-plugin-api -p lumen-plugin-manifest'`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): Seitenleiste mit Maskenliste, Lokal-Panel, Geometrie und Objektiv`
- [ ] **Step 6: `CLEAN`.**

### Task 15: Crop overlay

**Files:**
- Create: `desktop/app/lumen/src/ui/overlay/{mod.rs,crop.rs}`
- Modify: `desktop/app/lumen/src/{ui/viewport.rs,app.rs,input.rs,events.rs}` (`raw_input_hook`: ←/→ do not browse while a handle has focus; `events.rs`: `interaction` flag for overlay drags)
- Test: `desktop/app/lumen/tests/ui_overlay_crop.rs`

**Interfaces:**
- Consumes: `lumen_core::editor::overlay::{OverlayCtx, crop_frame, crop_handles, hit_test, drag, nudge, position_value, position_text, HandleId, DragStart, OverlayEdit}` (Task 5), `set_crop_rect`, `ViewUi.aspect` (ratio).
- Produces: `pub struct OverlayOutput { pub edits: Vec<OverlayEdit>, pub dragging: bool, pub handle_focused: bool, pub click_uv: Option<PointUv> }`; `overlay::show(ui, &OverlayCtx, state: &EditorState, view: &mut ViewUi) -> OverlayOutput`; the drag state lives in `ViewUi.overlay_drag: Option<(HandleId, DragStart)>` (set on drag start, cleared on release and by `reset_for_new_image`); the app sets the `interaction` flag in `events.rs` and renders into `Target::Drag` while `dragging`, `Target::Full` after release; `handle_focused` feeds the `raw_input_hook` arrow-key rule; `click_uv` (click without drag) feeds the WB picker. Drawing per spec „Overlay“ (dim outside 50 % black over the image rect only, frame `#fde68a` 80 % 1 px, thirds 30 %, handles 12 px dot / 24 px hit in constant screen size, cursors per handle, focus ring 2 px amber, may extend beyond the image rect); AccessKit `Role::Group` + web labels + roledescription „Ziehpunkt“/„Zuschnittfläche“ + value text from `position_text`; order of drawing: image → overlays → compare bar; WB picker: click without drag anywhere sets the WB point, a handle drag does not.

- [ ] **Step 1: Write the failing tests:** `crop_overlay_nur_im_modus`, `griff_ziehen_ein_undo_schritt`, `griff_ziehen_mit_pause_zwei`, `eins_zu_eins_haelt_verhaeltnis`, `flaeche_verschieben`, `griff_tasten_schubsen` (ArrowRight → +0.01, Shift → +0.05; one undo step within 250 ms), `pfeile_bei_griff_fokus_blaettern_nicht` (through `step_with_hook`), `r_bei_fokus_auf_griff_beendet_crop` (focus returns to the viewport), `pipette_klick_auf_griff_setzt_wb`, `pipette_zug_setzt_kein_wb`, `crop_zug_nutzt_drag_proxy` (fake renderer records `Target::Drag` and the `interaction` flag during the drag, `Target::Full` after release), `griff_labels_und_werte` (`crop-handle-nw` label „Zuschnitt-Ecke oben links verschieben (Pfeiltasten)“, roledescription „Ziehpunkt“, value text == `position_text(position_value(…))`, e.g. „x 10 %, y 15 %“).
- [ ] **Step 2: Run** `TB 'cargo test -p lumen --test ui_overlay_crop'`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `TB 'cargo test -p lumen'`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): Crop-Overlay mit Griffen, Seitenverhaeltnis und Tasten`
- [ ] **Step 6: `CLEAN`.**

### Task 16: Mask overlays (linear and radial)

**Files:**
- Create: `desktop/app/lumen/src/ui/overlay/{linear.rs,radial.rs}`
- Modify: `desktop/app/lumen/src/ui/overlay/mod.rs`, `desktop/app/lumen/src/{app.rs,events.rs}` (apply `OverlayEdit` with id, `interaction` for mask drags)
- Test: `desktop/app/lumen/tests/ui_overlay_masks.rs`

**Interfaces:**
- Consumes: `mask_handles`, `radial_outline`, `drag`, `nudge`, `position_value`, `position_text` (Task 5); mask actions (Task 4); `selected_mask`; `OverlayOutput` (Task 15).
- Produces: overlay for the **selected** mask only (also in crop mode), exhaustive `match` over `MaskShape`; linear `linear-mask-overlay` dashed p1→p2 (`#fde68a` 70 %, 1.5 px, 4/4 px), handles `linear-mask-handle-p1/p2` (16 px dot); radial `radial-mask-overlay` 64-point exact ellipse, handles `radial-mask-handle-{center,rx,ry}` (16/12/12 px dots, cursors ew/ns-resize); labels per spec; Tab order viewport → overlay handles in drawing order (crop handles, then mask handles) → sidebar → toolbar; no selection by clicking into the image, no Del/Esc effect on masks.

- [ ] **Step 1: Write the failing tests:** `overlay_nur_fuer_gewaehlte`, `verlauf_punkt_ziehen` (one undo step), `radial_zentrum_und_radien_ziehen`, `radial_tasten_rueckfall` (rx ArrowUp grows), `maskengriff_vor_cropgriff` (crop mode + selected mask on top of a crop handle → mask wins), `griffe_mit_drehung_auf_ellipse` (θ 0.1: drawn handle position == `mask_handles` result), `kein_abwaehlen_per_klick`, `entf_wirkt_nicht`, `maskengriff_zug_nutzt_drag_proxy` (`Target::Drag` + `interaction` during the drag, `Target::Full` after), `pfeile_bei_maskengriff_fokus_blaettern_nicht` (through `step_with_hook`), `tab_reihenfolge_griffe` (crop mode + selected radial: Tab from the viewport visits the crop handles in drawing order, then `radial-mask-handle-center/rx/ry`, then the first sidebar control), `masken_griff_labels_und_werte` (labels for p1/p2/center/rx/ry per spec, roledescription „Ziehpunkt“, value texts „x 50 %, y 25 %“ for points and „Radius 25 %“ for rx/ry).
- [ ] **Step 2: Run** `TB 'cargo test -p lumen --test ui_overlay_masks'`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `TB 'cargo test -p lumen'`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): Masken-Overlays fuer Verlauf und Radial`
- [ ] **Step 6: `CLEAN`.**

### Task 17: Auto-straighten readback and lens-profile automation

**Files:**
- Modify: `desktop/app/lumen/src/{app.rs,loader.rs,strings.rs,render/fake.rs}`
- Test: `desktop/app/lumen/tests/{sidecar_integration.rs,ui_sidebar.rs}`

**Interfaces:**
- Consumes: `LoaderEvent::Editable { format, meta, … }` (Task 11), `auto_lens`, `next_straighten_angle`, `lumen_core::auto_adjust::area_average_rgba`, `lumen_core::auto_straighten::{analyze_straighten_angle, ANALYSIS_SIZE}` (= 256, `usize`; **not** `auto_adjust::ANALYSIS_SIZE` = 200).
- Produces: `ReadbackPurpose::AutoStraighten { generation: u64, angle_at_request_bits: u64 }` (`f64::to_bits` of `straighten_angle` at request time, so the enum keeps `Clone, Copy, Debug, PartialEq, Eq` and the `==` at `app.rs:2194` compiles; the result is discarded when the current angle's bits differ, which also handles NaN). Readback of `out_full` reduced with `area_average_rgba(…, 256, 256)` → buffer of `256·256·4` bytes into `analyze_straighten_angle`; if bypass is held, a normal render runs first; result discarded when `straighten_angle` changed; button disabled while pending, second click ignored; no result → `Polite` „Keine eindeutige Neigung gefunden.“; readback error → stderr, no change. Profile automation call: `auto_lens(Some(&meta.make), Some(&meta.model), meta.focal_len.map(f64::from))` (`RawMeta` has `make: String`, `model: String`, `focal_len: Option<f32>`); `fn LumenApp::default_state_for_open_image(&self) -> ImageEditState` used at exactly the three places of spec „Ablauf in der Ereignisfolge“ (`try_become_editable` branches `Missing`/`None`, `Corrupt`, `Newer`, `Unreadable`, `Ok` with wrong size — before `autosave.loaded`; `check_fingerprint` → `ForeignUnchanged` with `set_baseline`; `sidecar_discard` as one undo step); automation only for `SourceFormat::Raw(_)` and only for the image of the current load generation.

- [ ] **Step 1: Write the failing tests:** auto-straighten `auto_begradigen_wendet_an` (fake readback with a tilted horizon buffer → angle changes, one undo step), `analysepuffer_256` (the buffer handed to `analyze_straighten_angle` has length `256·256·4`), `auto_begradigen_schwelle` (low confidence → no change, announcement), `auto_begradigen_verworfen_nach_aenderung`, `auto_knopf_waehrend_readback_aus`, `auto_begradigen_mit_bypass_rendert_zuerst` (bypass held → a non-bypass render precedes the readback), `auto_begradigen_readback_fehler` (fake readback error → angle unchanged, stderr line, no banner); profile automation kittest cases (a)–(g) of the spec as `profil_ohne_datei_auto`, `profil_passende_datei_gewinnt`, `profil_editable_vor_fingerabdruck_fremd`, `profil_fingerabdruck_vor_editable_fremd`, `profil_verwerfen_ein_undo`, `profil_trotzdem_anwenden_nimmt_datei`, `profil_jpeg_mit_d7100_exif_nie` (each asserts: status text, files written in the folder = none for a–d and g, undo count), `bildwechsel_waehrend_profilautomatik` (open D7100 RAW, switch to the Z6III before its `Editable` is handled → no write, no undo step, the D7100 profile is not applied to the Z6III, status „Kein Profil“), plus `raster_begleitdatei_unberuehrt` (sidecar with `{"type":"raster"}` → banner „neuere Version“, bytes and mtime unchanged, no `.bak`).
- [ ] **Step 2: Run** `TB 'cargo test -p lumen --test sidecar_integration --test ui_sidebar'`. Expected: FAIL.
- [ ] **Step 3: Implement.** Profile lookup happens in `try_become_editable` (in `logic()`), never in `ui()`.
- [ ] **Step 4: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen'`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): Auto-Begradigen per Readback, Objektivprofil-Automatik beim Oeffnen`
- [ ] **Step 6: `CLEAN`.**

### Task 18: Render over the app path, `LUMEN_DIAG=frames` with `FRAME_EDIT`, self-test with geometry

**Files:**
- Modify: `desktop/app/lumen/tests/render_path.rs`, `desktop/app/lumen/src/{diag.rs,selftest.rs}`
- Test: same files

**Interfaces:**
- Consumes: `frame_sets::frame_edit` (Task 1), goldens `geo-combo-pv1`, `masks-max` (Task 8).
- Produces: `render_path.rs` cases `geo_combo_pv1_ueber_aktionen`, `masks_max_ueber_aktionen` (state set through the editor actions → `develop_params` → GPU → golden compare with ΔE as in N3); `DiagJson::edit_p95_ms: Option<f64>` (diag renders the N3 set then `FRAME_EDIT`; `diag::check` requires `edit_p95_ms` < 8 like `core_p95_ms`); self-test step `geometry_sidecar` (writes a sidecar with the `geo-combo-pv1` edit state into the temp folder, loads it through the normal open path, renders, compares max deviation ≤ 2/255 with `<golden>/Nikon_D7100/geo-combo-pv1.png`), inserted after `sidecar_roundtrip`: `selftest::STEPS: [&str; 9]` (today `[&str; 8]`, `selftest.rs:42`).

- [ ] **Step 1: Write the failing tests** (names above; `selftest_schritte_vollstaendig` with nine steps in order; `diag_check_edit` (`edit_p95_ms` 8.1 → one finding)).
- [ ] **Step 2: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 cargo test -p lumen --test render_path --lib diag selftest'`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `TB 'LUMEN_REQUIRE_FIXTURES=1 make ci'`. Expected: PASS (whole workspace).
- [ ] **Step 5: Commit** `test(app): Geometrie und Masken ueber den App-Pfad, Diagnose mit FRAME_EDIT`
- [ ] **Step 6: `CLEAN`.**

### Task 19: Windows build and self-test

**Files:**
- Modify: `desktop/scripts/build-windows.sh` (copy the 14 new golden PNGs via `goldens.expected`, unchanged flow otherwise; new test binaries `variants`, `masks_stage`, `mask_coeffs`, `delta_field` if built), `desktop/.win-test/oem/install.bat` / `selftest.ps1` only if the new self-test step needs it

- [ ] **Step 1: Build and run:** rsync (TB), `ssh testbox "tb-run 'lumen-n4:win-build (cachytop)' -- bash -lc 'cd ~/work/lumen-n4 && LUMEN_LIBOMP_DIR=~/work/libomp-win/dl/x/Library/lib desktop/scripts/build-windows.sh'"`, then `ssh testbox "tb-win run lumen-n4 ~/work/lumen-n4/desktop/.win-test --until install-result.txt --timeout 30"`.
- [ ] **Step 2: Check** `install-result.txt`: every test binary green on DX12-WARP (incl. `bindung_7_im_layout`, `bindung_8_im_layout` if Task 10 ran, layout tests after stage 3), goldens **70/70**, `variants`/`masks_stage`/`mask_coeffs`/`delta_field` (if built) green, expected `SKIP … (Windows)` lines unchanged from N3, `SKIP core_p95 (Software-Adapter)`, `selftest.json` `ok: true` with nine steps incl. `geometry_sidecar` listed and passed. Record in the ledger.
- [ ] **Step 3: Clean up** `ssh testbox 'rm -rf ~/work/lumen-n4/desktop/target/x86_64-pc-windows-msvc ~/work/lumen-n4/desktop/.win-test/share/* ~/work/lumen-n4/desktop/target/debug/incremental; df -h ~ | tail -1'` and `ssh testbox tb-win status` (no VM left).
- [ ] **Step 4: Commit** `test(win): N4 auf DX12-WARP, Goldens 70/70, Selbsttest mit Geometrie`

### Task 20: Docs, ledger, roadmap (AI masks after N9), full CI, reference gate, acceptance

**Files:**
- Modify: `CLAUDE.md` (Desktop section: N4 state, bindings 5/6/7 (+ 8 if Δ), binding 6 visibility as built, `Geo`/`Masks` layout, variants (`Variant::COUNT` as built) + `lumen-pipelines`, gates `edit_p95`/`heavy_p95`/`heavy_drag_p95`, goldens 70 / `GEPRUEFT_N4`, `frame_sets`, `bench5.sh`/`shader-stats.sh`, sidecar rule for unknown tags, testbox disk rule), `docs/06-roadmap.md` (N4 row, AI-mask row per ruling 8, stretch item), `docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md` (milestone table row `KI` after N9, ruling 8), `docs/superpowers/specs/2026-12-01-n4-geometry-masks-design.md` (amendment „Nachtrag N4-Plan“: ruling 1 order of Task 1/2/9/10 and the gate before Task 12; ruling 3 heavy values; ruling 5 split; f64 matrix helpers (ruling 11); `OverlayEdit`/`DragStart` as built; binding 6 visibility if stage 3 was kept; binding 8 and the `delta` flag if Task 10 ran; final variant/pipeline count replacing „genau 4 Pipelines“ if stage 5 or Δ was taken), ledger (all rulings as applied, measurements of Tasks 1/2/9/10/19, acceptance results, deferred minors)

- [ ] **Step 1: Full CI** `TB '../ci.sh'` (in `~/work/lumen-n4`, `tb-status` quiet). Expected: desktop (fmt, clippy, test, deny `licenses ok`), bench gate testbox (`core_p95` < 8, `edit_p95` < 8, `heavy_p95` < 9.6, `heavy_drag_p95` < 8), frontend (incl. `LUMEN_VECTORS_CHECK=1 pnpm vectors`, golden harness unchanged for old sets), backend green, shellcheck incl. the two new scripts. Any red gate is a bug of this branch.
- [ ] **Step 2: Reference gate on CachyTop:** `TB 'cargo build --release -p lumen-bench -p lumen'`, then `scp testbox:work/lumen-n4/desktop/target/release/{lumen-bench,lumen}` into the scratchpad. Run `LUMEN_REPO_ROOT=/home/manuel/claude/lumen-n4 <scratch>/lumen-bench --gate reference --runs 5 /home/manuel/claude/lumen-n4/tests-fixtures/raw-samples/Nikon_Z6III_lossless.NEF` (corpus symlink from „Once before Task 1“). Expected: exit 0 with all four GPU gates. Then `LUMEN_DIAG=frames` with the scp'd release `lumen`: `edit_p95_ms` < 8 (three runs, median) into the ledger.
- [ ] **Step 3: Manual acceptance on CachyTop** (Manuel; spec „Abnahme“ list, each result into the ledger): crop all handles/move/ratios/keys, frame = result at 10° off-centre; straighten slider + auto on a tilted horizon from the corpus (repeated auto converges); D7100 RAW automation „(auto)“ and no sidecar on open, slider → „(manuell überschrieben)“; Z6III „Kein Profil“; JPEG with D7100 EXIF no automation; 4+4 masks create/edit/delete/undo/redo, overlay only for the selected, smooth drag; a web-edited `.lumen` with masks/crop/lens looks the same as in the web editor and stays byte-stable after save-without-change; raster sidecar → „neuere Version“, untouched; Orca run over crop handles and mask list.
- [ ] **Step 4: Clean up on testbox:** `rm -rf ~/work/lumen-n4/desktop/target/debug/incremental ~/work/lumen-n4/frontend/node_modules`, `du -sh ~/work/lumen-n4/desktop/target`, `df -h ~`, `tb-status`; name what stays (corpus symlink, `target/release`). Locally delete the scp'd binaries from the scratchpad.
- [ ] **Step 5: Commit** `docs(n4): Geometrie und Masken abgeschlossen, Ledger, Roadmap, KI-Masken nach N9`
