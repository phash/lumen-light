# Lumen · light

Browser-RAW-Editor (Lightroom-Alternative). Selfhost auf IONOS-VPS,
privat. FastAPI + React 19/WebGL2, Keycloak, Postgres, Garage S3.

## Stack hochfahren

```bash
# 1. Postgres + Keycloak 26.8 + Garage-S3 (Ports nur auf 127.0.0.1)
docker compose -f deployment/docker-compose.dev.yml up -d
# Wartet bis Keycloak ready
until curl -fs http://localhost:19000/health/ready >/dev/null; do sleep 2; done

# 2. Migrations
cd backend && DATABASE_URL="postgresql+asyncpg://lumen:lumen@localhost:5433/lumen" \
  .venv/bin/alembic upgrade head

# 3. Backend
DATABASE_URL="postgresql+asyncpg://lumen:lumen@localhost:5433/lumen" \
KEYCLOAK_ISSUER="http://localhost:18080/realms/lumen" \
KEYCLOAK_AUDIENCE="lumen-api" \
GARAGE_S3_ENDPOINT="http://localhost:9000" GARAGE_S3_REGION="garage" \
GARAGE_S3_BUCKET="lumen-images" \
GARAGE_S3_ACCESS_KEY_ID="GKde7000000000000000000001" \
GARAGE_S3_SECRET_ACCESS_KEY="de70000000000000000000000000000000000000000000000000000000000001" \
CORS_ORIGIN="http://localhost:5173" \
.venv/bin/uvicorn app.main:app --host 127.0.0.1 --port 8000

# 4. Frontend (anderes Terminal)
cd frontend && pnpm dev   # http://localhost:5173
```

`frontend/.env.example` → `.env.local` kopieren (KC + API_BASE).

## Test-User in Keycloak

```bash
TOKEN=$(curl -s -X POST http://localhost:18080/realms/master/protocol/openid-connect/token \
  -d "username=admin&password=admin&grant_type=password&client_id=admin-cli" \
  | python3 -c "import sys,json; print(json.load(sys.stdin)['access_token'])")
curl -X POST http://localhost:18080/admin/realms/lumen/users \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"username":"manuel","email":"manuel@local.test","enabled":true,
       "emailVerified":true,"requiredActions":[],
       "credentials":[{"type":"password","value":"lumen","temporary":false}]}'
```

Login mit `manuel@local.test` / `lumen` — der Realm hat
`registrationEmailAsUsername=true`, also wird die Email zum Username.

## Tests

```bash
# Backend (testcontainers für PG + Garage + Keycloak 26.8 — Docker muss laufen)
cd backend && .venv/bin/pytest -q

# Frontend Unit/Component
cd frontend && pnpm test

# Frontend E2E (Stack muss komplett laufen)
cd frontend && pnpm exec playwright test

# Lint + Build
cd frontend && pnpm lint && pnpm build
cd frontend && pnpm exec tsc -b --noEmit
```

`LUMEN_RATELIMIT_DISABLED=1` ist im backend `conftest.py` automatisch
gesetzt — pytest läuft sonst gegen 429er.

## Architektur

- **backend/** — FastAPI, async SQLAlchemy 2 + asyncpg, Alembic. Auth
  via Keycloak-JWT (Whitelist `RS256`). S3 via boto3. Pre-Signed POSTs
  für Bild-Uploads (Pixel laufen NICHT durch FastAPI). Rate-Limit via
  slowapi (`@limiter.limit`).
- **frontend/** — React 19 + Vite 8 + TypeScript strict +
  noUncheckedIndexedAccess. WebGL2-Pipeline in einem Fragment-Shader
  mit Uniform-Arrays für Multi-Mask. Zustand 5 für State.
  react-oidc-context für OIDC.
- **deployment/** — `docker-compose.dev.yml` (PG + KC + Garage-S3 + garage_init/aws-cli-Init fuer Bucket/CORS),
  `docker-compose.prod.yml` (db + api + web hinter Caddy-Proxy auf VPS).
- **docs/** — `01-konzept.md` bis `08-risiken-offene-fragen.md`,
  `06-roadmap.md` zeigt Iterationsstand.
- **docs/superpowers/specs/** — pro Iteration eine Spec.
- **docs/superpowers/plans/** — Implementierungs-Pläne.

## Schlüssel-Dateien

| Pfad | Inhalt |
|------|--------|
| `backend/app/auth.py` | JWT-Verify (PyJWT, RS256-Whitelist), JIT-User-Provisioning + 20 Default-Presets (4 Looks + 6 Genre + 10 Motiv: Macro/Astro/Food/Hochzeit/Innen/Konzert/Strand/Schnee/Herbst/Architektur). `current_admin`-Dep prueft Realm-Role `admin`. |
| `backend/app/schemas.py` | Adjustments, Mask-Discriminated-Union (`MAX_LINEAR_MASKS=4`, `MAX_RADIAL_MASKS=4`), `extra="forbid"`. `CAMEL_BASE_CONFIG`/`CAMEL_OUT_CONFIG` mit `serialize_by_alias=True` → Wire-Keys camelCase, Eingang akzeptiert beide via `populate_by_name=True`. |
| `backend/app/rate_limit.py` | slowapi-Limiter (SHA-256-Token-Hash-Key, IP-Fallback). `LUMEN_RATELIMIT_STORAGE` ueber env auf Redis-URI fuer Multi-Worker-Setups |
| `backend/alembic/versions/` | 001_initial → 002_keycloak → 003_images → 004_preset_masks → 005_marketplace → 006_preset_reports_set_null → 007_admin_feedback → 008_image_edits (C1: `image_edits`-Tabelle, Edit-State pro Bild als JSONB) → 009_preset_geometry (nullable `geometry` JSONB auf `presets`) → 010_purges_tombstones (`storage_purges`: Janitor-Retry fehlgeschlagener S3-Prefix-Purges aus DELETE /me; `account_tombstones`: SHA-256(sub)+deleted_at gegen JIT-Wiederbelebung) → 011_review_2026_11 (`presets.preview_key`, `preset_applies` fuer Apply-Dedupe pro User/Tag, `storage_purges.not_before`) → 012_review_2026_11_r2 (`keycloak_deletions`-Retry-Tabelle, `users.publish_blocked_until`, Index `preset_applies(preset_id)`) → 013_h2a_thumbnails (`images.thumb_key`/`images.preview_key`, nullable) → 014_h2b_ratings (`images.rating` 0..5, `images.color_label` red/yellow/green/blue/purple\|NULL, `images.flag` none/pick/reject, Index `(user_id, rating)`) → 015_edit_revisions (`image_edits.revision`) → 016_review_2026_11_r3 (`users.email` ohne Unique = nur Spiegel; `users.publish_block_floor` = Sperr-Untergrenze nach Loeschen eines auto-versteckten Presets) |
| `backend/schemas/edit-groups.json` | Single Source fuer das Gruppen->Feld-Mapping (8 Gruppen: tone/color/hsl/curve/detail/masks/crop/lens). Backend liest zur Laufzeit, Frontend importiert beim Build (Vite-Repo-Root-Context). |
| `backend/app/profile_groups.py` | Laedt die JSON, stellt `GROUPS`, `KNOWN_GROUP_KEYS`, `merge_edit_state(...)` bereit. Batch-Apply-Endpoint nutzt `merge_edit_state` fuer nicht-destruktiven Merge. |
| `frontend/src/editor/profileGroups.ts` | Importiert `backend/schemas/edit-groups.json`, exportiert `GROUPS`, `defaultEnabledGroups()`, `mergeGroups(base, profile, enabled)`. Gleicher Repo-Root-Build-Context wie `lensProfile.ts`. |
| `frontend/src/editor/profileYaml.ts` | `serializeProfileYaml` / `parseProfileYaml` (yaml-npm). YAML-Format-Version 1 (`lumenProfile: 1`). Import schickt geparste Struktur an `POST /presets` — Pydantic validiert. |
| `frontend/src/editor/StepCheckboxes.tsx` | Geteilte Schritt-Checkbox-Gruppe (8 Gruppen, crop/lens default aus mit bildspezifisch-Hinweis). Genutzt in PresetDialog + BatchApplyModal. |
| `frontend/src/library/` | H2b-Lighttable: `LibraryGrid.tsx` (Raster, Roving-Tabindex, Erweiterungspunkt `onTileKey` fuer H2c), `MetaControls.tsx` (Sterne/Farblabel/Markierung, auch Batch), `FilterBar.tsx` (serverseitige Filter + Raster/Liste-Umschalter), `meta.ts` (Labels, Ansagetexte, `nextGridIndex`), `viewPrefs.ts` (Ansicht, Modul-Cache), `ImageThumb.tsx`, `ImageActions.tsx` (Lupe/Editor/Loeschen, testids in beiden Ansichten gleich). H2c: `Loupe.tsx` (Vollbild-Dialog, Blaettern, Auto-Weiter), `CompareView.tsx` (2 Bilder), `PreviewImage.tsx` (previewUrl → thumbUrl → Hinweis), `libraryKeys.ts` (Lightroom-Tasten als reine Funktion + `isShortcutBlocked`). H2d: `LibraryList.tsx` (Listenansicht, Zeilen fokussierbar), `LoupeZoom.tsx` + `zoom.ts` (1:1-Zoom der Lupe), `filterUrl.ts` (Filter <-> URL). Optimistische Updates + Rollback und Tasten-Dispatch (`onTileKey`) in `pages/Library.tsx`. |
| `frontend/src/pages/BatchApplyModal.tsx` | Library-Batch-Modal: Preset-Auswahl + StepCheckboxes + `POST /presets/{id}/apply` → `onApplied(applied, total)`. Triggerbar per `batch-apply-open`-Button wenn ≥1 Bild selektiert. |
| `backend/app/routers/admin.py` | Admin-Endpoints (Users-Liste/Disable, Stats, Feedback-Inbox + PATCH). Gating via `current_admin` Dep |
| `backend/app/routers/feedback.py` | User-Feedback-Submit. Honeypot `website` (silent drop), Rate-Limit 5/h |
| `frontend/src/auth/useIsAdmin.ts` | Decodet `auth.user.access_token` (KC schreibt `realm_access`/`resource_access` nur dort, nicht ins ID-Token); ID-Token-Profile als Fallback. `RequireAdmin` schuetzt `/admin`. |
| `frontend/src/onboarding/{state,steps,OnboardingTour}.tsx` | 9-Schritt-Tour (Welcome → Bild → Auto-Ton → Slider → Bypass → Crop → Preset → Export → Done). Spotlight-Overlay + Tooltip mit Wait-Gate (`waitForTestId`). Persistenz in localStorage (`lumen.onboarding.v1`); Auto-Trigger im Editor, Restart aus Account. Parent-Unmount via `{open && <Tour/>}` statt `open`-Prop. |
| `frontend/src/pages/Admin.tsx` | Tabs Users + Feedback, Stats-Strip oben |
| `frontend/src/components/FeedbackDialog.tsx` | Header-Button-getriggert, Honeypot a11y/visuell versteckt |
| `frontend/e2e/{auth,keycloak,api}-helper.ts` | E2E-Helpers: `loginAsNewUser`, `assignAdminRole`, `apiTokenFor` (ROPC), `seedPublishedPreset`. **Auth-Tests brauchen `await context.clearCookies()` in `beforeEach`** — KC-Session leakt sonst zwischen Tests. Realm-Roles VOR erstem Login zuweisen (Token-Roles-Liste ist fix bis Cookie-Clear + Re-Login). |
| `backend/app/routers/marketplace.py` | F1: 7 Endpunkte (list, detail, apply, fork, report, profile, published-presets), Atomic-Increment, Auto-Hide bei 3 Reports, Cursor-Validation MAX_CURSOR_OFFSET=10000 |
| `infra/keycloak/lumen-realm.json` | Dev-Realm: ROPC + verifyEmail off (Tests). Prod nutzt `lumen-realm.prod.json` (gehaertet) |
| `infra/caddy/lumen.caddyfile` | Prod-Snippet: CSP, HSTS-preload, Permissions-Policy, /docs Block |
| `frontend/src/editor/shaders.ts` | Fragment-Shader mit `MAX_LINEAR_MASKS = 4` und `MAX_RADIAL_MASKS = 4` (Schema-Sync-Test prüft) |
| `frontend/src/editor/store.ts` | Zustand-Store inkl. Undo/Redo (history-Snapshot debounced 250ms) |
| `frontend/src/editor/mask.ts` | Linear-/Radial-Typen, Limits-Konstanten — Single Source |
| `frontend/src/editor/Canvas.tsx` | Renderer-Mount, `takeBypassSnapshot()` für Compare-Split, `exportFullResCanvas()` für Full-Res-Export (C2, offscreen-Renderer auf Original-Quelle). `loadFile()` liefert Natural-Dims zurück |
| `backend/app/routers/images.py` | Upload (init/confirm mit Magic-Byte-Check)/list/url/delete + `GET`/`PUT /{id}/edit` (C1: Edit-State, Ownership übers Bild, Upsert). Blockierendes boto3 via `run_in_threadpool` |
| `frontend/src/editor/rawPixels.ts` + `float16.ts` | H1b: `Rgb16Image` (16-bit-RAW-Quelle), CPU-Box-Verkleinerung, `chooseRawBitDepth` (`deviceMemory` < 4 → 8 bit), unorm16→Half-LUT. Upload in `webgl.ts:uploadRgb16Texture` (RGB16F in Streifen, Rueckfall RGB8). |
| `frontend/src/editor/lensProfile.ts` | 18 Lens-Profile aus `infra/lensfun/profiles.json` |
| `frontend/src/editor/EditorToolbar.tsx` | Untere Action-Bar (Bypass/Crop/Auto-Tone/Auto-WB/Compare/WB-Picker/Zoom/Undo/Redo + Mask + Help/Presets/Marketplace/Export) |
| `frontend/src/editor/EditorBanners.tsx` | 4 absolute Banners: Fehler, Decoding, Smart-Suggestion, Camera-Info |
| `frontend/src/editor/EditorOverlayCanvas.tsx` | Canvas + Pan/Zoom-Transform + 4 Overlays (Crop/Linear/Radial/Compare-Split) |
| `frontend/src/editor/HslPanel.tsx` | E1: 3 Achsen-Tabs (Hue/Sat/Lum) × 8 Farbkanal-Slider |
| `frontend/src/editor/ToneCurvePanel.tsx` | E2: SVG-200x200 Spline-Editor mit Drag-Punkten |
| `frontend/src/editor/toneCurve.ts` | Monotone Cubic Hermite + 256-Eintrag-LUT, Tangenten-Cache via WeakMap |
| `frontend/src/editor/autoStraighten.ts` | E5: Sobel + Hough-Voting fuer Tilt-Korrektur |
| `frontend/src/editor/faceDetector.ts` | E4: Lazy-loadende TF.js Face-Detection mit Consent-Gate |
| `frontend/src/editor/consent.ts` | DSGVO Consent-Toggles (Modul-Cache + localStorage) |
| `frontend/src/pages/Marketplace.tsx` | F1: Public-Preset-Browser mit Filter/Sort/Pagination + Detail-Modal |
| `frontend/src/pages/Editor.tsx` | Orchestrator, ~640 Zeilen. Sidebar/Toolbar/Banners/OverlayCanvas extrahiert |
| `desktop/crates/lumen-catalog/src/` | N6-Katalog: `db.rs` (Oeffnen, Sperre, Migration, Sicherung), `catalog.rs` (Handle, `poll`), `writer.rs`/`reader.rs` (Threads), `query.rs` (Abfragen = Web-API-Semantik), `import.rs`/`walk.rs`/`jobs.rs` (Referenz-Import, Job-Pool), `card.rs`/`card_import.rs` (Karte, Kamera-Import), `volumes.rs` (online/offline), `watch.rs`/`reconcile.rs`, `sidecar_sync.rs`/`own_writes.rs`/`pending.rs`, `xmp.rs`, `thumbs.rs` (`thumbs.sqlite`) |
| `desktop/app/lumen/src/catalog_bridge.rs` + `catalog_bridge/` | `CatalogPort` (App ↔ Katalog, Fake in `tests/common/fake_catalog.rs`), `RowCache`, Textur-LRU, `lumen-thumb-io` |
| `desktop/app/lumen/src/library/` | N6-Bibliothek: Raster/Liste (virtualisiert, Roving-Fokus, Scroll-Anker), Kachel-Widgets, Filter-/Quellen-/Stapel-/Jobleiste, Kamera-Import-Dialog, Entfernen |
| `desktop/tools/bench/src/catalog.rs` | `lumen-bench catalog` (G1–G10), Gate-Grenzen in `gate.rs` |
| `desktop/crates/lumen-core/src/library/{loupe,compare}.rs` | N7: `LoupeState` (Blaettern, Listenaenderung, Auto-Weiter, Ansagen), `compare_pair` |
| `desktop/crates/lumen-core/src/editor/{view_window,defaults}.rs` | N7: Zoom-Kachelplan `zoom_tile_plan` (Deckel 12/6 MP), `default_edit_state`/`batch_base_without_edit(is_raw, …)` |
| `desktop/crates/lumen-core/src/{presets,batch}.rs` | N7: Default-Presets aus `backend/schemas/default-presets.json`, `PresetBody`, Namensregeln; `batch_states` (Merge, Validierung ohne Klemmen) |
| `desktop/crates/lumen-gpu/src/{sharpness,sharpness_overlay,half}.rs` + `shaders/sharpness_overlay.wgsl` | N7: Schaerfemessung (CPU, lineares Y), Overlay-Pass `sharpness-overlay`, F16C-Upload unorm16 -> Half |
| `desktop/crates/lumen-catalog/src/{presets,batch,edits}.rs` + `migrations/002_presets.sql` | N7: Presets/Seeding/Tombstones, Batch-Transaktion + Rueckgaengig, Edits mit Revision |
| `desktop/app/lumen/src/loupe/` | N7: Lupe (`app.rs` Verdrahtung, `open.rs` Thread `lumen-loupe-open`, `prep.rs` `lumen-loupe-prep`/`-sharp`, `prefetch.rs`, `zoom.rs`, `sharpness.rs`, `ui.rs`), Vergleich (`compare.rs`, `compare_app.rs`) |
| `desktop/app/lumen/src/ui/{preset_dialog,step_checkboxes,batch_apply,suggestion,library_compare}.rs` + `src/app/batch.rs` | N7: Preset-Dialog, Schritt-Checkboxen, Batch-Dialog/Toast, Smart-Suggestion, Vergleichsansicht |
| `desktop/tools/bench/src/{loupe,catalog_batch}.rs` + `desktop/app/lumen/src/diag_loupe.rs` | N7: Lupen-Gates, `catalog-batch`-Gate, `LUMEN_DIAG=loupe` |

## Desktop (Phase N)

Native App in `desktop/` (Cargo-Workspace, Rust 1.100.0 via `rust-toolchain.toml`, Versionen `=x.y.z`
gepinnt). Crates: `libraw-sys` (LibRaw 0.22.3 statisch, LGPL-2.1 oder CDDL), `lumen-raw` (Decode in Stufen,
`box_downscale`), `lumen-gpu` (wgpu 30, WGSL-Port aus `shaders.ts`), `lumen-core` (reine Editor- und
Bibliothekslogik aus `frontend/src/{editor,library}`, kein I/O, kein GPU), `lumen-sidecar` (`.lumen`-Format,
atomares Schreiben, Ausweichordner, `app_dirs`), `lumen-catalog` (N6: SQLite-Katalog, Import, Kamera-Import,
Watcher, XMP, Vorschaubild-Cache; nie an `lumen-gpu`/egui), `tools/bench` (`lumen-bench`, N6 zusaetzlich
`lumen-bench catalog`), App `app/lumen` (eframe/egui 0.37, N3-Editor + N4 Geometrie/Masken + N5 Detail +
N6 Bibliothek, Binary `lumen`).
`spikes/ui-proto` = egui-Wegwerf-Prototyp, eigener Workspace, nicht in `make ci`.
Decode-/Golden-Tests SKIPpen ohne `tests-fixtures/raw-samples`; `ci.sh` holt den Korpus
(`scripts/fetch-test-images.sh`) und setzt `LUMEN_REQUIRE_FIXTURES=1` (dann Pflicht; jeder Korpus-Test
prueft die exakte Anzahl gepruefter Dateien, nicht nur `checked > 0`).
Plan + Ledger N2: `docs/superpowers/plans/2026-11-29-n2-raw-gpu.md`, `...-n2-ledger.md`.
Shader-Konstanten (TM_*, TEMP/TINT_GAIN, HSL_*, Masken-Limits, Linsen-Gains) kommen per Codegen aus `lumen-core`:
`lumen_gpu::shader::develop_wgsl()` = generiertes Prelude + `develop.wgsl` (deklariert sie nicht selbst, allein kein
gueltiges Modul). Test `lumen-gpu/tests/wgsl_codegen.rs`; PV1-Block als insta-Snapshot
(`tests/snapshots/`, neu annehmen mit `INSTA_UPDATE=always`). lumen-core ist per Vektoren gegen TS geprueft.
Spec `docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md`, Spike-Ergebnis
`docs/superpowers/specs/2026-11-27-n0-spike-results.md`.

- **LibRaw ist Submodule**: nach Clone `git submodule update --init`, sonst bricht `build.rs` ab.
  bindgen braucht libclang samt Resource-Headern (Ubuntu: `libclang-common-21-dev`).
- **OpenMP ist Standard** (N2, Ruling 10): keine Cargo-Features, `LUMEN_OPENMP` (unset/1 = an, 0 = aus,
  sonst Build-Fehler) in `libraw-sys/build.rs`. Linux linkt System-`libgomp`. **Windows (MSVC) braucht
  `LUMEN_LIBOMP_DIR`** = Ordner mit LLVM-`libomp.lib` (`libomp.dll` in `../bin`, wird mit ausgeliefert;
  testbox: conda `llvm-openmp` unter `/srv/tbdata/archive/work/libomp-win/dl/x/Library/lib`, von
  `tb-cleanup` aus `~/work` archiviert, nur lesen), sonst bricht der Build ab
  statt still `libomp140` zu linken. Thread-Deckel pro Decode: `TaskCx::max_threads`.
- **`lumen-raw` (N2)**: `RawSource` (mmap nur fuer Kopf + eingebettete Vorschau, Decode auf einer Kopie
  `read_all()`, kein SIGBUS bei gezogener SD-Karte, F7), Format per Magic Bytes + TIFF-Inhalt
  (`refine_format`, Endung zaehlt nicht). `DecoderRegistry::with_builtin()` = LibRaw + `image`-Crate
  (JPEG/PNG/TIFF, EXIF-Orientierung angewandt); jede Decoder-Antwort geht durch `check_answer`
  (Masse, max. 16384², Orientierung). `open_staged(src, cfg)` liefert auf eigenem Worker-Thread
  `StageEvent::Preview` (kleinste ausreichende eingebettete JPEG-Vorschau) → `Editable` (Proxy =
  `box_downscale(voller Decode, proxy_long_edge(display, dpr))`, F3) → `Full` (gleiche Pixel), `cancel()`
  bzw. Drop beendet ohne weitere Stufe. Nikon HE/HE★ = `UnsupportedCompression` mit festem deutschem
  Text, eigener Makernote-Leser (`tiff.rs`). Metadaten: `RawMeta` (LibRaw) bzw. kamadak-exif;
  `MetadataReader`-Trait erst N6 (F6).
- **Korpus auf testbox = `/srv/tbdata/archive/work/lumen-raw-samples`** (F4, USB-Platte `nofail`):
  `tests-fixtures/raw-samples` ist dort ein Symlink, `ci.sh` setzt auf testbox `LUMEN_CORPUS_DIR`, das
  Fetch-Skript bricht ab, wenn `/srv/tbdata` nicht gemountet ist. **Jeder rsync nach testbox mit
  `--exclude tests-fixtures/raw-samples`** (und `--exclude desktop/.win-test/share`), sonst ersetzt
  `--delete` den Symlink durch die lokale Kopie. Ausserdem `--exclude .pindex --exclude .mcp.json
  --exclude .claude/settings.local.json`, sonst loescht `--delete` den pindex-Index von testbox.
  `~/work/lumen/tests-fixtures/raw-samples` auf testbox ist ein echtes Verzeichnis mit fremden Dateien
  (nicht loeschen) — fuer Laeufe `~/work/lumen-n3` nehmen (dort Symlink).
  **`mm-zweit` rsynct selbst** (`--delete`, ohne `tests-fixtures/raw-samples`-Exclude) nach `~/work/<basename>`:
  danach ist der Korpus-Symlink dort ein toter Link auf den CachyTop-Pfad -> nie waehrend eines Laufs im
  selben Ordner starten, danach `ln -sfn /srv/tbdata/archive/work/lumen-raw-samples
  ~/work/<P>/tests-fixtures/raw-samples`. Aus einem Git-Worktree kann Mammouth kein `git diff` (`.git`
  zeigt auf CachyTop): Diff als ungetrackte Datei mitgeben und `mm-zweit ask` nutzen.
- **`lumen-core` (N1)**: ein Modul pro TS-Modul; der TS-Code ist das Orakel. `frontend/scripts/vectors/<modul>.ts`
  ruft die echten TS-Funktionen auf und schreibt `desktop/crates/lumen-core/tests/fixtures/<modul>.json`
  (`cd frontend && pnpm vectors`, vitest-Runner `vitest.vectors.config.ts`); `LUMEN_VECTORS_CHECK=1 pnpm vectors`
  vergleicht nur und scheitert bei Drift (laeuft in `ci.sh`, Toleranz 1e-14 relativ wegen libm-ulp zwischen
  Node-Builds; PNG-Beilagen pixelgenau). Je Modul ein Rust-Test `tests/<modul>.rs`, `NaN`/`Infinity`/`-0`
  als Strings (`common::num`). TS-Logik aendern = Vektoren neu schreiben (auf testbox, sonst libm-Drift) +
  Rust nachziehen. Fixture-Budget 2 MiB als Test (`tests/fixture_budget.rs`, aktuell fast voll: neue Vektoren
  erst andere Fixtures verkleinern). JS-Zahlensemantik nur ueber `lumen_core::js` (`max`/`min`/`round`/
  `to_fixed`/`fmt_number`), nie `f64::max`. `profile_yaml.rust-out.json` per `LUMEN_BLESS=1 cargo test -p
  lumen-core --test profile_yaml`. Datenquellen per `include_str!` von ihrem heutigen Ort (Builder-Ruling 1):
  `backend/schemas/edit-groups.json`, `backend/schemas/adjustments.schema.json` (Schema-Sync-Test),
  `infra/lensfun/profiles.json` — sie wandern erst mit der Web-Abschaltung (N9) nach `schemas/`.
  Kein Editor-Store und kein Lighttable-Reducer in N1 (kommen mit N3 bzw. N7). Plan + Rulings:
  `docs/superpowers/plans/2026-11-28-n1-lumen-core.md`, Bestandsaufnahme `...-n1-core-inventory.md`.
- **CI**: `make -C desktop ci` (fmt --check, clippy -D warnings, test, deny). Root-`ci.sh` = Desktop +
  Frontend + Backend-Gates (Pruefschritt fuer tb-ci). Nur auf testbox ueber tb-run:
  `ssh testbox "tb-run 'lumen:ci (cachytop)' -- bash -lc 'cd ~/work/lumen && ./ci.sh'"` (vorher rsync).
- **App `app/lumen` (N3)**: `src/lib.rs` (alle Module) + duenne `main.rs`, damit `tests/` `LumenApp` per
  egui_kittest steuern. Arbeit nur in `logic()` (`tick_logic`) und Threads `lumen-open`/`lumen-prepare`/`lumen-io`,
  `ui()` zeichnet nur; gerendert wird nur bei `dirty`, genau ein `Developer` auf dem UI-Thread. Jede Aktion
  (Knopf, Menue, Taste) laeuft als `builtin.*`-Befehl ueber den `CommandBus` (`commands.rs`); Tastentabelle =
  `lumen_core::editor::keys::BINDINGS` (einzige Quelle, auch fuer den Hilfedialog). Seitenleiste aus
  `PanelDesc`-Daten (`builtin_panels.rs`), gezeichnet von einem `DeclarativePanel`. Alle UI-Texte in
  `strings.rs` (Test `strings_only.rs` findet verstreute Literale), Schriften eingebettet (Noto, kein
  `default_fonts`; kittest-Harness immer mit `lumen::setup_context`, sonst Panik bei fehlender Glyphe).
  **kittest-Test-IDs = exakte Web-`data-testid`-Namen** als AccessKit `author_id` (`ui/ids.rs`,
  `tests/ui_ids.rs` prueft Vollstaendigkeit). kittest ruft `raw_input_hook` nicht: Eingabe-Tests ueber
  `tests/common::step_with_hook`. Plan + Ledger: `docs/superpowers/plans/2026-11-30-n3-editor-ui.md`,
  `...-n3-ledger.md`, Spec `docs/superpowers/specs/2026-11-30-n3-editor-ui-design.md`.
- **App N4 (Geometrie/Masken)**: voller Zustand -> `DevelopParams` (Geometrie + Masken) -> Zielgroesse
  `output_size`; Render wird uebersprungen, wenn Parameter und Ziel gleich sind; alle drei Ziele
  (`out_full`/`out_drag`/`out_before`) wechseln die Groesse gemeinsam in `logic()`, `before_dirty` folgt
  Crop/Winkel/Linse/Crop-Modus. Crop-Modus = Identitaets-Crop in der Anzeige, Rahmen aus
  `lumen_core::editor::overlay` (reine Hit-/Zieh-/Tasten-Mathematik, f64-UV-Matrix). Overlays in
  `ui/overlay/` in zwei Schritten: `overlay::show` registriert Griffe direkt nach `viewport::register`
  (Tab-Reihenfolge Viewport -> Griffe -> Seitenleiste), `overlay::paint` zeichnet aus `viewport::show`
  zwischen Bild und Vergleichsbalken; Overlays nur fuer `EditorState::selected_mask()` (einziger Lesepfad
  der Auswahl). Ansagen ueber die unsichtbare Live-Region `editor-announce`. Maskenliste = fester Block
  (`ui/mask_list.rs`), Lokal-/Geometrie-/Objektiv-Panel als `PanelDesc`. Auto-Begradigen per Readback in
  `logic()` (Knopf aus, solange ein Readback laeuft). Objektivprofil-Automatik nur fuer
  `SourceFormat::Raw(_)` (`Editable.format`) in `default_state_for_open_image()`: kein Undo-Schritt,
  keine Begleitdatei beim Oeffnen, vorhandene Begleitdatei gewinnt. Plan + Ledger:
  `docs/superpowers/plans/2026-12-01-n4-geometry-masks.md`, `...-n4-ledger.md`, Spec
  `docs/superpowers/specs/2026-12-01-n4-geometry-masks-design.md`.
- **App N5 (Detail)**: Panel „Detail“ nach der Tonkurve (zugeklappt, Kopf `editor-section-detail-toggle`):
  Schärfen, Klarheit, Entrauschen Luminanz/Detail/Farbe; „Lichter retten“ im Panel „Licht“; Detail-Regler
  deaktiviert solange Luminanz ≤ 0,001. **Rauschmodell-Lebenszyklus**: `PrepareJob::Proxy` schaetzt
  `estimate_noise(proxy, 2)` vor dem Upload (zaehlt in `editable_ms`), nach `Full` reiht der Loader
  `PrepareJob::Noise` (voller Decode) ein; volles Modell ersetzt das Proxy-Modell, nie umgekehrt; Modell
  einer alten Generation wird verworfen (`NoiseState`). Ziehen/Tasten an den drei Entrauschen-Reglern
  rendert `Target::DenoiseDrag` (`min(960, Ziehbild)`, eigene Textur nur wenn kleiner als das Ziehbild,
  sonst Rueckfall `Drag` -> `Full`); `drag_denoise` wird mit jeder Geste zurueckgesetzt (Griffe, Kurve).
  Banner „ausstehende Stufen“ gibt es nicht mehr.
  **Neue Felder** `noiseReductionColor` (0), `noiseReductionDetail` (0,5), `noiseReduction` = Luminanz:
  optional mit Default in lumen-core, TS-Wire-Typ, Backend-Schema/Pydantic. `AdjustmentKey::ALL`/
  `ADJUSTMENTS` bleiben die 14 Web-Regler, `AdjustmentKey::DESKTOP` (2) / `EVERY` (16) /
  `DESKTOP_ADJUSTMENTS` (TS ebenso). **`webgl.ts` und `EditorSidebar.tsx` iterieren nur `ADJUSTMENTS`**
  (sonst wirft `webgl.ts` in Prod „Uniform … nicht gefunden“). Fehlendes Feld = Standard in
  `apply_adjustments`, TS `mergeGroups`, Python `merge_edit_state`.
- **Katalog `lumen-catalog` (N6)**: `data_dir()/catalog.sqlite` + exklusive Sperre `catalog.lock` (zweite Instanz
  = Fehlerseite) + `backups/catalog-v{alt}-{JJJJMMTT-hhmmss}.sqlite` (letzte 3). Schema 001, `KNOWN_VERSION` 1,
  `application_id` 0x4C554D4E (fremde Datei wird nie angefasst), WAL/`synchronous=NORMAL`/`foreign_keys`, keine
  Kollation (Sortierung per `lumen_core::util::natural`). Nie von aelterer Version migriert, nie ohne Sicherung
  migriert; zusaetzlich beim sauberen Schliessen hoechstens einmal je 24 h `VACUUM INTO` (Ruling 11, von Manuel
  angenommen, ~22 ms bei 10 000 Bildern). Vorschaubild-Cache getrennt: `cache_dir()/thumbs.sqlite` (400er,
  eingebettete Kamera-Vorschau im Import, O5 = a: unbearbeitete RAWs nie selbst rendern) + `thumbs/ab/cd/<id>-<sig>-1600.jpg`
  (bei Bedarf ab Kachel x dpr >= 480 Geraetepixel); Schluessel erst SHA-256(size, mtime_ns), nach dem Inhalts-Hash
  umgeschluesselt (A70). **Threads**: `lumen-catalog-w` (einziger Schreiber, meldet jede Meta-/Edit-Aenderung
  als `CatalogEvent::ImagesChanged`), `lumen-catalog-read`, Job-Pool (Groesse aus `lumen_core::sched::CpuBudget`,
  Kerne von der App injiziert), `lumen-volumes`, `lumen-hash`, `lumen-sidecar` (alle `.lumen`-/XMP-Lesezugriffe),
  `lumen-watch` (notify + Debouncer), `lumen-reconcile`, `lumen-card-scan`/`lumen-card-hash`, Kurzlaeufer
  `lumen-tmp-clean`/`lumen-free-space`/`lumen-photo-root`; App `lumen-thumb-io-{i}` (4 Threads, JPEG-Dekodieren; Textur-Uploads: sichtbare Kacheln
  zuerst und ohne Grenze, Vorlauf <= 8 je Frame, A31 geaendert Manuel 2026-12-10, G3b = A; bei offener
  Sprung-Anforderung (`request_scroll`: Tasten, Scroll-Anker; nicht `request_scroll_continuous` = Bench-Scrollen
  wie Mausrad/Rollbalken, Review Task 23) fordert `tick_view` die Kacheln des Ziels per `LibraryState::visible_at` schon vor `ui()` an,
  die Anforderung bleibt fuer `ui()` stehen, Manuel 2026-12-11, G3b = A3),
  GPU `lumen-thumb-gpu`; N7: `lumen-loupe-open`, `lumen-loupe-prep`, `lumen-loupe-sharp`, Kurzlaeufer
  `lumen-suggest`/`lumen-trim` (siehe N7-Punkt). `Catalog::open(paths, notify)` ist asynchron (Ergebnis `CatalogEvent::Opened`/`OpenFailed`,
  Zeiten `at_ms` = ms UTC). **Die App spricht nur ueber `Catalog::poll()` aus `logic()`** und den Port
  `catalog_bridge::CatalogPort`; jede neue `Catalog`-Methode bzw. `CatalogEvent`-Variante erweitert im selben
  Commit `app/lumen/src/catalog_bridge.rs` und `tests/common/fake_catalog.rs` (kittests der Bibliothek laufen
  gegen den Fake, echte Integration `tests/library_catalog.rs`). Einziger Lesepfad fuer Zeilen in `ui()` ist
  `RowCache` (LRU 2 000), Texturen in `catalog_bridge/textures.rs` (Budget bis 384 MiB). Testhaken
  `Catalog::__*` (z. B. `__with_card_roots` statt `LUMEN_CARD_ROOTS` in Tests, prozessweite Env stoert parallele Tests).
  **Lesemodus**: Dateien auf `Removable`/`Network`-Volumes nie mmap (`RawSource::open_read`), Kartendateien unter
  Linux mit `O_NOATIME`. **Anti-Ziele**: nichts auf der Karte schreiben (auch keine `.lumen`/`.xmp` daneben, A47),
  Kamera-Import kopiert mit SHA-256 im selben Durchgang nach `<Fotowurzel>/JJJJ/JJJJ-MM-TT/` (Temp-Name,
  `fsync`, `rename`, Verzeichnis-`fsync`; nie unvollstaendig unter Endnamen), ausgehaengtes Laufwerk = offline,
  nie „fehlt“; „Entfernen“ nimmt nur aus dem Katalog (O2 = a). **XMP (O1 = b)**: Lesen immer; Schreiben nur
  `xmp:Rating`/`xmp:Label` nach `<base>.xmp` (`settings.toml` `[import] xmp_write`, Standard an,
  `xmp_label_names` Standard `"de"`), nie `<name>.xmp` (darktable), nie andere Felder, nie bei unerwarteter
  Struktur, Einschalten schreibt nichts rueckwirkend. **Lizenzen**: `notify` (CC0-1.0) und `xxhash-rust`
  (BSL-1.0) als enge `[[licenses.exceptions]]` in `desktop/deny.toml`, `windows-sys@0.60.2` (nur ueber
  `file-id`) als `[[bans.skip]]`. lumen-core N6: `formats::SUPPORTED_EXT`, `library::{query, selection,
  shortcut_gate, view_prefs}`, `sched::CpuBudget`. GPU N6: `GpuScheduler` (Tor fuer Hintergrund-Submits, lehnt
  zu teure Auftraege mit `ERR_TOO_EXPENSIVE` ab) und `ThumbRenderer` (`Developer::new_lazy`, `render_uncached`
  an Masken-/Entrauschen-/Detail-Cache vorbei, A51). App: Bibliothek in `app/lumen/src/library/` (feste Bloecke,
  kein `PanelDesc`), `Enter` oeffnete in N6 den Editor (Ruling 12); seit N7 oeffnet Enter immer die Lupe, Desktop-IDs
  `card-detected-import` und `source-card-{n}`. Windows: `canonicalize` liefert `\\?\C:\…` -> Pfadvergleiche
  ueber `own_writes::same_key`. Plan + Ledger: `docs/superpowers/plans/2026-12-05-n6-catalog.md`,
  `...-n6-ledger.md`, Spec `docs/superpowers/specs/2026-12-05-n6-catalog-design.md` (Nachtrag „Umsetzung“).
- **Volles Dateisystem (Tests `platte_voll`, `platte_voll_temp_weg`)**: `desktop/scripts/n6-loopfs.sh up|down`
  legt per sudo ein kleines ext4-Loop-Dateisystem an (bei Fehler in `up` raeumt eine ERR-Falle Mount, Loop-Geraet
  und Ordner wieder weg; Selbsttest ohne sudo `desktop/scripts/n6-loopfs-test.sh`). `desktop/scripts/n6-card-tests.sh`
  (nur testbox, NOPASSWD-sudo) setzt `LUMEN_TEST_FULL_FS` auf den Mount und `LUMEN_REQUIRE_FULL_FS=1`: dann ist
  ein SKIP von `platte_voll_temp_weg` ein Fehler. Ohne die Variablen SKIPpen beide Tests gezaehlt.
- **Export `lumen-export` (N8)**: Crate ohne GPU/egui/Katalog (nur `lumen-export → image/tiff`, `lumen-catalog → lumen-export`
  fuer `EXPORT_DIR`): `ExportOptions` (3 Vorgaben Web/Voll/TIFF + zuletzt benutzte Werte), `naming` (Stamm, Kollision `-2`, `-3`,
  nie ueberschreiben), `resize_to` (sRGB-Werte, Box bis 2x dann Lanczos3, E5), `encode` (JPEG/PNG/TIFF16 Deflate, EXIF aus
  Einzelfeldern + sRGB-ICC), `write_new`/`write_new_in` (Temp `.<stamm>.<hex>.lumen-tmp`, `RENAME_NOREPLACE`, Rueckfall harter
  Link, dann Platzhalter + `rename`, E20; `DirMode::Create|MustExist`: fester Zielordner fehlt = `TargetMissing`, nie angelegt,
  E19; eigene Temp-Altlasten > 1 h raeumt der naechste Export, E21). **Render**: `lumen_gpu::export::ExportRenderer` in
  Kacheln (Start 1024, Halbieren bei `Admit::TooBig`/OOM bis `EXPORT_TILE_MIN`), je Kachel `source_window` (CPU, f64, Linse/
  Geometrie, + `EXPORT_TILE_BORDER` 64 Texel = Starlet 62 + 2 Detail-Cache, an der Quelle geklemmt), Teil-Upload, `Developer::
  render_uncached_ref` mit `RenderRef` (aufloesungsabhaengiges bleibt aus ganzer Quelle/Ausgabe, Rauschmodell einmal je Bild
  `estimate_noise(voll, 2)`, E11 = N5-Modell), jeder Pass ueber `GpuScheduler::submit_background_or_stop`; der Upload selbst
  laeuft nicht ueber den Scheduler (Gate `export_bg_core_p95` deckt das). Readback `Rgba16Float` -> u16 (~11 Bit, E13).
  **App**: Thread `lumen-export` (`export_worker.rs`: Stapel-Queue, hoechstens 2 Bilder gleichzeitig, Decode auf Hintergrund-
  Workern, `ExportEvent`/`ExportProgress` per Kanal an `logic()`, Abbruch, GPU-Verlust, Panik -> `ERR_THREAD_PANIC`),
  Dialog `ui/export_dialog.rs` (Strg+E, `builtin.file.export`, Bibliothek und Editor; Testids `export-*` + `export-waiting-{n}`),
  `start_state.rs` (`start_state`/`default_state_for`: Stand wie der Editor beim Oeffnen, defekte/neuere Begleitdatei = `StartHint`,
  kein Fehler, E14; Bildwechsel vor Vollbild: In-Memory-Stand), Jobleiste zeigt Export neben Katalog-Jobs (E6, wartender Stapel
  „Export wartet 0/n“ mit Abbrechen, zaehlt fuer die Beenden-Rueckfrage, E18). Fester Zielordner auf erkannter Karte wird
  abgelehnt (E15, A47, Pruefung ueber `kanonisch_ueber_vorfahr` + `own_writes::same_key`; **Kartenwurzeln kommen nur aus dem
  Katalog**). **`Export`-Unterordner nie im Katalog** (E17): `walk::is_export_dir`/`in_export_dir` in Walk, Reconcile
  (`NewDir`), Watcher; gilt fuer jeden Ordner dieses Namens unterhalb einer Wurzel, auch fuer einen Nutzerordner `Export`;
  eine Wurzel namens `Export` wird normal importiert. **Gates** (`lumen-bench --gate`, Z6III, Params `detail(frame_edit)`):
  `export_ms` (Vorgabe Voll, JPEG 92; reference **hart < 3 000 ms**, testbox nur `BERICHT`, 6 015 ms im Mittel der Serie,
  Rendern ~62 %), `export_web_ms` (nur Bericht), `export_bg_core_p95` (Frame-Set `core_p95` waehrend eines 5er-Stapel-Exports
  ueber denselben Scheduler, **hart < 8 ms** beide Profile, testbox worst 7,87; gilt als GPU-Frame-Gate: `--retry-red-frames`
  wiederholt nur diese Messung, `gate.frame_first_attempt.export_bg`). Software-Adapter: Export-Gates SKIP (`--allow-software`)
  sonst FEHLER. JPEG 92 24 MP allein 861 ms -> kein `jpeg-encoder` (E3). **Paritaet Kachel gegen ganzes Bild**
  (`lumen-gpu/tests/export_tiles.rs`): Anteil Werte > 1/255 <= 0,01 % und je Kachelkante hoechstens 2 (Naht); **nur auf
  Software-Adaptern (`DeviceType::Cpu`, WARP) 0,1 %** (`ANTEIL_SW`), Ursache = Sampler-Rundung zwischen Texeln (Crop/Winkel/
  Linse), Identitaetsgeometrie bitgleich; `export_wie_render_to_rgba8` erzwingt 1 Kachel. Selbsttest: Schritt `export` (letzter
  in `STEPS`). Testhaken: `ExportRenderer::__export_tile_size`/`__full_window`/`__set_pass_ns_per_px`/`__last_stats`,
  `ExportBackend::__fail_write(ok, err)`/`__write_attempts`/`__tiles`/`__lose_device_after`/`__panic_at`, `App::__forget_full_image`.
  `regler_null`-Hashes mit N4-Stand auf Mesa 26.2.4 neu (`e889ecb`). Spike (Rauschen in voller Aufloesung, E11) unter
  `desktop/spikes/n8-noise/` (eigener Workspace, nicht in `make ci`). Plan + Ledger: `docs/superpowers/plans/2026-12-12-n8-export.md`,
  `...-n8-ledger.md`, Spec `docs/superpowers/specs/2026-12-11-n8-export-design.md` (Nachtrag „Umsetzung“, E17–E21).
- **Lupe/Vergleich/Presets/Batch (N7)**: Plan + Ledger `docs/superpowers/plans/2026-12-05-n7-loupe-presets.md`,
  `...-n7-ledger.md`, Spec `docs/superpowers/specs/2026-12-05-n7-loupe-presets-design.md` (Nachtrag „Nachtrag N7-Plan“,
  Rulings 1–20). testbox-Ordner `~/work/lumen-n6` (nicht `lumen-n7`).
  **Lupe** (`app/lumen/src/loupe/`): `lumen_core::library::loupe::LoupeState` (Blaettern, Listenaenderung, Auto-Weiter,
  Ansagen), Enter in der Bibliothek oeffnet immer die Lupe (auch ohne Einzeltasten, Ruling 1; hebt N6 A56 auf),
  Doppelklick auf Kachel/Zeile ebenso, Knopf `image-loupe-{id}`. Sofortbild Kachel-LRU -> eigener `ThumbIo` (1 Thread)
  -> eingebettete Vorschau, dann Live-Bild (Proxy + Develop). Edits liest die Lupe ueber `Catalog::read_edit` ->
  `CatalogEvent::EditRead` auf `lumen-catalog-read` (N6-`load_edit` bleibt fuer den Editor). Fenster = aktuell + zwei
  Nachbarn; aktuelles Bild immer in `RenderSlot::Loupe(0)`, Blaettern tauscht Plaetze (`Renderer::swap_slots`, kein
  Develop im Blaetter-Frame). Vorab-Entwickeln: hoechstens ein Nachbar-Render je Frame, Blaetterrichtung zuerst, schwer
  (`rule_predict_ms` = Entrauschen mit Modell oder Maske) erst nach 250 ms ohne `AppEvent::Interaction`; OOM beim
  Vorab-Render schaltet Vorab-Laden fuer die offene Lupe aus. Jedes Bild bekommt beim Eintritt ins Fenster eine eigene
  Generation; Ergebnisse von Opener/Prep zaehlen nur mit passender Generation. Lupe/Vergleich schreiben nie eine
  Begleitdatei; Bewertung/Label laufen ueber N6 `set_meta` (XMP nach N6 O1 = b).
  **Threads**: `lumen-loupe-open` (Decode fuer Lupe/Vergleich, ein Decode zugleich, Prioritaet aktuell > Nachbar in
  Richtung > anderer, Abbruch beim Verlassen des Fensters, Port `LoupeOpenPort`, Attrappe `FakeLoupeOpen`),
  `lumen-loupe-prep` (Upload/sigma/Kachel-Schnitt, `LoupePrepJob { slot, generation, job }`, auch Neuaufbau der
  Editor-GPU), `lumen-loupe-sharp` (nur Schaerfemessung), `lumen-suggest` (Kurzlaeufer: Smart-Suggestion-Statistik aus
  eigenem Readback `request_stats_readback`, nicht `lumen-prepare`), `lumen-trim` (Kurzlaeufer `malloc_trim` beim
  Schliessen von Lupe/Vergleich). Der N3-Loader (`Loader`, `prepare_tx`) bleibt privat.
  **Renderer-Slots** (`render.rs`): `RenderSlot { Editor, Loupe(u8), Tile }` (Tile `Nearest`, sonst `Linear`),
  `install_slot`/`render_slot`/`slot_texture`/`request_thumb_slot` (statt `Target::Thumb`)/`release_slot_source`/
  `drop_slot`/`swap_slots`/`release_editor_gpu`; `Editor` = N3-Wege. Ein `Developer`; Freigabe je Quelle ueber
  `Developer::evict_source(source_id)` (nur Entrauschen-/Detail-Eintraege). Lupe auf = `release_editor_gpu`;
  Rueckweg baut die Editor-GPU aus dem CPU-Proxy (`Arc`, ~26 MB) ueber `lumen-loupe-prep` neu. **Die ruhende
  Editor-Sitzung gibt ihr `Full` ab**, solange Lupe/Vergleich offen sind (`Loader::take_full`; Uebergabe an die Lupe per
  `LoupeOpenPort::provide` ohne Kopie, Sitzung haelt nur `Weak`); zurueck: dasselbe `Arc`, wenn die Lupe es noch haelt,
  sonst `reload_full` im Hintergrund (Editor laeuft solange mit dem Proxy).
  **1:1-Zoom** (Manuel O2 = a, nur in der Lupe, O4 = a): ueber die N8-Naht (`RenderRef { src_size, window, out_size,
  out_tile }`, `source_window`, `Developer::render_uncached_ref`), kein eigenes `ViewWindow`. Kachelplan
  `lumen_core::editor::view_window::zoom_tile_plan` (V + 25 % je Seite, Deckel 12 MP bzw. 6 MP mit Entrauschen; R = V
  ab `OomStage::Half`), `PrepareJob::Tile { generation, full, r, thresholds }` schneidet das Fenster aus `Full`, Upload
  per `SourceTexture::upload_window` (4-MiB-Streifen), Zeichnen `NEAREST` im physischen Raster; hoechstens ein Auftrag
  unterwegs. Zoom braucht `Full` (+ `noise_full` bei Entrauschen); fehlende/offline Bilder mit Cache-Bild zoomen
  hochskaliert mit Hinweis (Ruling 15). Editor ab 100 % = Abzeichen `editor-zoom-preview` „Vorschau“ +
  `builtin.view.loupe_1to1` (Lupe ueber dem Editor, zeigt den eigenen, auch unbestaetigten Stand).
  **Vergleich**: genau zwei ausgewaehlte Bilder (`compare_pair`), Plaetze `Loupe(0)`/`Loupe(1)`, `compare-open`,
  `builtin.library.compare_open`/`builtin.compare.close`; Raster/Liste werden unter Lupe/Vergleich nicht gezeichnet.
  **Schaerfe-Overlay** (Spec „Schärfe-Overlay“): `lumen_gpu::sharpness::measure(img, noise, edges_long_edge)` auf
  **linearem** Y des unbearbeiteten `Full` (nie Proxy/Cache), CPU auf `lumen-loupe-sharp`, Schwelle `T = K_EDGE ·
  max(sigma_Y(Klasse), SIGMA_FLOOR) · SOBEL_NOISE_GAIN` (`K_EDGE` 7,0, `SIGMA_FLOOR` 1,0 8-Bit-Stufe,
  `MIN_EDGE_FRACTION` 0,02, `HEAT_LO`/`HEAT_HI` 3,1/5,0, Block 64 px), `heat: Vec<f32>`; Zoom-Kachel per
  `measure_tile(img, window, &Thresholds)` in voller Aufloesung. Kantenmaske `R8`: 0 nichts, `EDGE_RAND` 1 = dunkler
  Rand (CPU), 2..=255 Staerke. GPU-Pass `sharpness-overlay` (`shaders/sharpness_overlay.wgsl`, `fs_edges`/`fs_heat`,
  Bindungen 10–12, Ausgabetextur je Platz wiederverwendet), Linsenabbildung `lens_uv` liegt jetzt in `shared.wgsl`
  (Develop ruft sie; Goldens bytegleich, `shader-stats` ≤ Baseline). Taste `S` (Scope `LOUPE | COMPARE`), Zustand
  Aus -> Kanten -> Heatmap nur im Speicher (nie `settings.toml`); Overlay entsteht beim Vorab-Entwickeln, Blaettern
  macht 0 Overlay-Paesse. Vor `Full`: „Schärfe wird gemessen …“.
  **Tasten**: `Binding.scopes: ScopeSet` (`GLOBAL|EDITOR|LIBRARY|LOUPE|COMPARE`, Ruling 3), Ereignistyp bleibt
  `KeyEvent` (Ruling 2); Lupe/Vergleich sehen nur eigene Bindungen. `Overlay { None, Loupe { zoomed }, Compare, Dialog }`.
  Esc-Stapel `escape_step(&EscInput) -> EscStep` (ClosePopup -> ClosePanel -> LeaveZoom -> CloseOverlay -> CloseModal ->
  EndPicker -> LeaveCrop -> ClearSelection, Ruling 17) ist die einzige Esc-Regel in `app.rs`/`input.rs`. Hilfe hat
  Abschnitte Bibliothek/Vergleich/Editor (`shortcut-section-*`).
  **Presets**: Migration `002_presets.sql` (`KNOWN_VERSION` 2: `presets` mit AUTOINCREMENT wie A66, `builtin_key`,
  `preset_builtin_tombstones`, `batch_undo` (eine Zeile), `batch_undo_items` mit `prev_hash`/`new_sidecar_sha256` als
  `BLOB(32)`, `pending_deletes` = nach Rueckgaengig zu loeschende Batch-`.lumen`). Defaults aus `backend/schemas/default-presets.json` (`include_str!` in `lumen_core::presets`,
  `default_presets() -> &'static DefaultPresets { version, presets }`, Ruling 14; Werte = `auth.py`, Sync-Test
  `backend/tests/test_default_presets_sync.py`, `auth.py` unveraendert). Seeding im Writer beim Oeffnen nur fuer neue
  `versionAdded` (`catalog_meta.presets.defaults_version`), geloeschte Defaults per Tombstone nie wieder, geaenderte nie
  ueberschrieben, Namenskonflikt „<Name> (Lumen)“. Body-Zustand `Ok`/`Damaged`/`Newer`; beschaedigte Zeilen nur
  Loeschen und YAML-Export (Rohtext, zum Retten). Dialog `ui/preset_dialog.rs` (Taste `P` im Editor), Schritt-
  Checkboxen `ui/step_checkboxes.rs`, YAML ueber `lumen-io` (`read_profile`, max 256 KiB, `[presets] last_dir`).
  **Batch** (`lumen_catalog::batch::apply_batch(tx, ids, preset: PresetId, groups, now)`, Ruling 8, Writer laedt Preset
  und Basis selbst; Basis ohne Edit `batch_base_without_edit(is_raw, …)` aus `images.format LIKE 'raw:%'`, Ruling 16):
  alles oder nichts in `BEGIN IMMEDIATE`, kein Klemmen, Fehlertexte „Das Preset gibt es nicht mehr oder es ist
  beschädigt.“ / „Preset nicht gefunden.“. Rueckgaengig per Toast (8 s) und Menue `builtin.presets.batch_undo`, gueltig
  bis zur naechsten Edit-Revision/Entfernen eines Bildes (Ruling 19; jede Stelle, die eine `edits`-Zeile loescht,
  loescht in derselben Tx `batch_undo_items` des Bildes). Status laeuft auf dem Writer (`batch_undo_status`, Ruling 18).
  `PendingWrites` traegt die Revision, `sidecar_written(id, revision, sig, saved_at)`; veraltete Datei ->
  `SidecarObsolete { id, photo, sha256 }`, App loescht nur bei gleicher SHA-256 (Ruling 10). Editor-Autosave mit
  Revision (`upsert_edit` -> `EditStored`/`EditConflict`; Katalog gewinnt, eigener Stand als Undo-Schritt). Server-
  Vertrag: 12 Endpoint-Faelle `backend/tests/test_batch_vectors.py` (Drift-Gate gegen `lumen-catalog/tests/fixtures/batch_vectors.json`, neu schreiben per `LUMEN_WRITE_BATCH_VECTORS=<pfad>`).
  **Speicher** (`lumen_raw::alloc`): `configure()` setzt die glibc-mmap-Schwelle fest auf 16 MiB (nur glibc, erste Zeile in
  `main` von App **und** `lumen-bench`, gleiche Konfiguration fuer Gates und Auslieferung), `trim()` (`malloc_trim(0)`)
  nach jedem vollen Decode und beim Schliessen von Lupe/Vergleich. **Upload**: unorm16 -> Half per F16C
  (`lumen_gpu::half`, Laufzeiterkennung avx2+fma+f16c, Rundung zum Ungeraden, bitgleich zur LUT fuer alle 65 536 Werte,
  LUT als Rueckfall) fuer Proxy, `upload_window`, Vorschaubild, Export-Kachel.
  **Gates** (`lumen-bench --gate`, Bench-Modul `loupe.rs`, Z6III): `prefetch_render_ms` 40/40, `zoom_tile_ms` (inkl.
  `measure_tile`) 250/150, `zoom_tile_denoise_ms` 700/350, `sharpness_ms` 150/95, `sharpness_overlay_ms` (Kanten,
  warmer Einzelpass, GPU-Frame-Gate mit `--retry-red-frames`) 1,7/0,8 (testbox/reference); Bericht
  `prefetch_render_denoise_ms`, `sharpness_tile_ms`, Overlay-Heatmap. `lumen-bench catalog-batch --gate testbox|reference`
  (synthetischer Katalog, 1 000 Bilder, Median aus 5, < 1 500 / < 600 ms, `catalog-batch-bench.json`) laeuft in `ci.sh`
  nach dem N6-Katalog-Gate. `lumen-bench loupe-mem` (VmHWM je Schritt) und `lumen-bench upload-trace DATEI [N]`
  (Upload-Phasen, Kerntakt) sind Diagnose. `prefetch_render_ms`-Ausreisser waren intel_pstate/HWP-Takteinbruch nach dem
  GPU-Warten (Umrechnung lief mit ~2 GHz) -> F16C statt EPP-Aenderung.
  **`LUMEN_DIAG=loupe`** + `LUMEN_DIAG_DIR` (>= 41 Dateien = 2 x 20 Blaettern ohne Umlauf + Start, Blaettern ohne Bildwechsel = Fehler, `scripts/loupe-corpus.sh` -> `~/work/lumen-bench-data/loupe/`,
  nie tmpfs) ohne Fenster (`diag_loupe.rs`), mit ruhender Editor-Sitzung; schreibt `loupe_cache_ms_p95`,
  `loupe_live_ms_p95` (dazu je Takt `_slow`/`_fast`; Bild kam vor dem Weiterblaettern nicht = zensiert mit der Zeit bis
  dahin, `cache_missed`/`live_missed`), `zoom_tile_ms_p95`, `zoom_first_ms`, `sharpness_ms_p95`, `ui_cpu_p95_ms`, `gpu_peak_mb`,
  `gpu_zoom_delta_mb`, `cpu_peak_mb` (VmHWM ab Lupe, vor beiden Abschnitten zurueckgesetzt, schlechterer aus anderem/gleichem
  Bild, Ziel < 850); fehlt eine Probe (`samples_cache/live/sharpness`, `pan_frames` = 0, `samples_zoom` < 2) -> Exit != 0. Lupen-Bench:
  `sharpness_ms` ist CPU-Gate und zaehlt auch auf WARP/ohne Encoder-Zeitstempel (`LoupeResult::gpu_error` trifft nur die
  vier GPU-Gates). Selbsttest
  `--selftest-catalog`: neue Schritte `presets_default`, `lupe`, `batch_applied` und Felder `loupe_tile_hash`,
  `presets_default` (20), `batch_applied` (2), `batch_sidecars` (Windows: `selftest.ps1 -Catalog` + `install.bat` pruefen).
  Windows `PFLICHT_TESTS` + 25 N7-Binaries (175 gesamt).
- **Begleitdatei `.lumen`** (`lumen-sidecar`): `<exakter Dateiname>.lumen` neben dem Foto (z. B.
  `DSC_0001.NEF.lumen`), nie `.xmp`. Inhalt = `lumenSidecar: 1`, `writer`, `savedAt`, `image` (`path`, `fileName`,
  `size`, SHA-256-`fingerprint`), `editState` (Web-Edit-State); Schema `schemas/lumen-sidecar.schema.json` (Repo-Wurzel, Builder-Ruling 1,
  neu schreiben per `LUMEN_BLESS=1 cargo test -p lumen-sidecar --test schema`). Ordner nicht beschreibbar ->
  still in den Ausweichordner `<data_dir>/sidecars/<32 hex>.lumen`; beide vorhanden -> neuerer `savedAt`,
  bei Gleichstand gewinnt die Datei neben dem Foto; Ausweichdatei mit fremdem `image.path` wird nie
  angewandt oder geloescht. Autosave entprellt 1 200 ms, sofort bei Bildwechsel/Fokusverlust/Beenden, nie
  beim blossen Oeffnen; neuere Version oder unlesbar -> nie ueberschreiben, defekt -> vorher `.bak`.
  Leseregel N4: unbekannter Tag einer getaggten Union (heute `masks[].type`, z. B. kuenftig `"raster"`)
  = neuere Version (Datei unberuehrt, kein `.bak`); Tag fehlt oder ist keine Zeichenkette = defekt.
- **App-Umgebungsvariablen**: `LUMEN_DATA_DIR` / `LUMEN_CONFIG_DIR` lenken Daten- bzw. Konfigordner um
  (Standard Linux `~/.local/share/lumen` / `~/.config/lumen` bzw. XDG, Windows `%LOCALAPPDATA%\Lumen`;
  `settings.toml` im Konfigordner). `LUMEN_DIAG=frames` misst nach `Editable` 200 Frames und schreibt
  `lumen-diag.json` (`core_p95_ms`, `drag_p95_ms`, `ui_cpu_p95_ms`, `preview_ms`, `editable_ms`) ins aktuelle
  Verzeichnis (N4: danach 100 Frames `FRAME_EDIT` -> `edit_p95_ms`, Grenze 8,8; JSON `frames` 300), schreibt
  nie eine Begleitdatei (fuer Messungen trotzdem `LUMEN_CONFIG_DIR`/`LUMEN_DATA_DIR` auf
  Scratch-Ordner setzen). `LUMEN_RESTARTS` / `LUMEN_RESTART_AT` = Neustart-Zaehler nach Grafikfehler
  (zweiter Neustart binnen 60 s -> Fehlerseite). `lumen --selftest PFAD` schreibt `selftest.json`
  (Windows-VM-Selbsttest, `LUMEN_SELFTEST_HEADLESS=1` ohne Fenster). N6: `LUMEN_CACHE_DIR` lenkt den
  Vorschaubild-Cache um (Standard Linux `$XDG_CACHE_HOME/lumen` bzw. `~/.cache/lumen`, Windows
  `%LOCALAPPDATA%\Lumen\cache`); `LUMEN_CARD_ROOTS` (Pfadliste wie `PATH`) ersetzt die Kartenerkennung (Karte
  = `path:<wurzel>`, Tests/Selbsttest); `LUMEN_DIAG=library` + `LUMEN_DIAG_PHASE=open5k|open10k|grid|cold|empty`
  treibt `LumenApp` **ohne Fenster** (`diag_headless.rs`, Offscreen-Textur 1600 x 1000 auf `Gpu::headless()`,
  Ruling 16) und schreibt `lumen-diag.json` (G1–G3b, G10); `lumen-bench catalog` startet das Release-`lumen`
  so je Phase. `lumen --selftest-catalog ORDNER` schreibt `catalog-selftest.json` (Katalog im eigenen
  Temp-Ordner, Referenz-Import, Karte, Kamera-Import, Duplikate, Bewertung, XMP, `watcher_start_ms` ueber
  `LUMEN_SELFTEST_WATCH`). Echte App mit Testkatalog: `LUMEN_DATA_DIR`/`LUMEN_CACHE_DIR` auf frische Ordner,
  sonst oeffnet `lumen` den Nutzerkatalog.
- **Goldens** = Look-Referenz aus dem WebGL-Renderer: `frontend/golden/` + `cd frontend && pnpm golden`
  (Playwright/SwiftShader, deterministisch) schreibt `tests-fixtures/goldens/<fixture>/{source.rgb16,
  source.json,<set>.png}` + `sets.json`. Ruling R7: alle 23 Sets nur fuer Nikon_D7100 und
  Nikon_1_S2_portrait, sonst nur neutral-pv2/neutral-pv1/combo-pv2. Toleranz max 2/255.
  `lumen-gpu/tests/goldens.rs` prueft die Sets aus expliziten Listen (`UMSETZBAR_N2` … `UMSETZBAR_N5`,
  neue Stufe = Liste von Hand erweitern; `pending_stages` gibt es seit N5 nicht mehr). N3: 19 Sets = **56 Vergleiche** (`GEPRUEFT_N3`, `curve-s` dazu,
  Stufe 7c Tonkurve als gepackte 257x1-`Rg8Unorm`-LUT ohne Sampler), 4 Sets SKIP
  (Schaerfe/Rauschen/lokaler Kontrast/Lichterrettung N5). Fehlende PNGs sind mit
  `LUMEN_REQUIRE_FIXTURES=1` FAIL, sonst gezaehlter SKIP. Eingang ist nur `lumen_core::Adjustments`
  (`DevelopParams`), kein JSON. N4: 7 Sets mit `edit` (Crop/Winkel/Linse/Masken, `GoldenSet::params()`)
  nur fuer die zwei Voll-Fixtures -> **70 Vergleiche** (`GEPRUEFT_N4`, `UMSETZBAR_N4`), alte PNGs
  bytegleich; `scripts/golden-diff.sh <alt> <neu>` vergleicht zwei Golden-Tabellen. ΔE-Modus `LUMEN_DE_MODE=mean|pixel|off` (Default mean = Gate, pixel nur
  berichtet, F1). `proxy_parity.rs` prueft den `open_staged`-Proxy gegen die Goldens.
  N5: `highlight-recovery-max`, `sharpness-max`, `local-contrast-max` dazu -> **76 Vergleiche**
  (`GEPRUEFT_N5`); `noise-max` = dauerhaft gezaehlter SKIP „Verfahren ersetzt (N5, 4b)“ ueber `ERSETZT_N5`
  (eigene Zaehlkategorie). Zeile `geprueft 76, ersetzt 2, Stufe fehlt 0, PNG fehlt 0`.
  **Desktop-Sicht-Goldens** (Entrauschen, keine Web-Referenz): `tests-fixtures/goldens-desktop/
  Panasonic_DC-G9/{denoise-luma,denoise-color,denoise-combo}.png` (1024er Quelle), `tests/denoise_sicht.rs`,
  Toleranz 2/255, neu schreiben nur mit `LUMEN_BLESS=1` (auf testbox/anv); SKIP auf WARP.
  **`regler_null.rs`** (Regler 0 bytegleich N4): Hashes `lumen-gpu/tests/fixtures/n4-render-hashes.json`
  gelten nur fuer UHD 630 anv mit gleichem `driver_info`; jeder andere Adapter/Treiber = gezaehlter
  `SKIP regler_null (…)`, auch mit `LUMEN_REQUIRE_FIXTURES=1`. Mesa-Update auf testbox -> Hashes mit dem
  N4-Stand neu schreiben (`-- --ignored hashes_schreiben`), nicht mit dem aktuellen Code.
- **GPU N4 (`lumen-gpu`)**: Bindungen 0..=8. Neu: 5 = `Geo` (80 B, `VERTEX | FRAGMENT`; UV-Matrix-Spalten,
  Linse nach `clamp_lens`, Flags x Verzeichnung/TCA, y Vignette, z TCA > 0,001; `v_uv` kommt aus dem
  Vertex-Shader), 6 = `Masks` (400 B, `FRAGMENT`, 8 `MaskSlot` je 48 B, CPU-gepackte Koeffizienten ohne
  Division, linear vor radial, Null-/nicht-endliche Masken fallen weg; Develop liest 6 seit E3 nicht
  mehr, nur der Masken-Pass), 7 = Raster-Naht (`texture_2d_array`, 1x1-Platzhalter, nicht gelesen,
  `RASTER_BASE` 8, `counts.z` 0 — fuer den KI-Masken-Meilenstein nach N9), 8 = **Masken-Wirkungs-Textur**
  (Manuel E2 = A, `Rgba16Float`, `textureLoad`): eigener Pass `mask-effect` (`shaders/mask_effect.wgsl`,
  gemeinsamer Block `shared.wgsl`) rendert `Σ m·local` nur bei Cache-Fehlschlag; LRU 2 Eintraege (voll +
  Drag-Proxy), Schluessel = Zielgroesse + gepackte Masken + UV-Matrix (+ Raster); Linse/Vignette loesen
  keinen Pass aus; Cache leert sich bei Geraeteverlust, `invalidate_mask_effects()` nach OOM.
  Develop liest 8 nur bei `Uniforms.mask_effect_on` (sonst 1x1-Nullplatzhalter). Varianten per
  `override` (`MASK_STAGE`, `TCA_STAGE`, `LENS_STAGE`): `Variant::COUNT` = 8, Labels
  `develop-m{0|1}-t{0|1}-l{0|1}`; `Developer::new` baut nur `UBER`, Thread `lumen-pipelines` die 7
  anderen, bis dahin Uber; `wait_variants()` nur Tests/Bench. App = 8 Develop-Pipelines + 1 Masken-Pass.
  Frame-Sets `lumen_gpu::frame_sets` (`frame_edit`, `heavy`; Werte fest, Plan-Ruling 3).
  Messen: `desktop/scripts/bench5.sh` (5 Gate-Laeufe, schlechtester/Mittel je Gate),
  `desktop/scripts/shader-stats.sh <variante>` (`INTEL_DEBUG=fs`, Befehle/SIMD/Spills), beide ueber TB.
  (N5 aendert: Bindungen 0..=9, Schalter im `flags`-Bitfeld statt `mask_effect_on`, `Variant::COUNT` 16,
  siehe naechster Punkt.)
- **GPU N5 (Detail, `lumen-gpu`)**: `Params`/`Uniforms` bleibt 160 B mit Bitfeld (Ruling 1): 40
  `process_version`, 44 `flags`, 48 `highlight_recovery`, 52 `sharpness`, 56 `local_contrast`, 60 Reserve;
  `params::flag` `TONE_CURVE 1`, `BYPASS 2`, `MASK_EFFECT 4`, `DETAIL 8` (WGSL `FLAG_*` per Codegen).
  Stufen aktiv bei `> 0.001` (lokaler Kontrast `abs`), Regler 0 = kein Pass, bytegleich N4.
  **Vorpaesse synchron im Render-Encoder, nur bei Cache-Fehlschlag**: `denoise-h1..5`/`denoise-v1..5`/
  `denoise-compose` (Starlet, Fragment, Ping-Pong, `shaders/denoise.wgsl`) -> `detail-cache` -> `mask-effect`
  -> `develop`. **Bindung 1 = `denoised`** (`Rgba16Float`, Quellgroesse) bei aktivem Entrauschen, sonst die
  Quelle; Bypass immer die Quelle (Vorher ohne Entrauschen). **Bindung 9 = Detail-Cache** (`Rgba32Float`,
  `rgb = avg4`, `a = gauss5x5(Y)`, aus `denoised` bzw. Quelle), **um 2 Texel je Seite erweitert**
  (`DETAIL_BORDER` per Codegen, `detail_cache_size`), dadurch auch am Rand exakt wie der direkte Filter;
  kein Randband-Code mehr. Lesen per `detail_at` aus zwei WGSL-Quellen (`develop_wgsl_for(DetailFilter)`,
  `shaders/detail_at_hw.wgsl` = ein `textureSampleLevel` mit `FLOAT32_FILTERABLE`, `detail_at_load4.wgsl`
  = 4 Loads als Rueckfall); `OPTIONAL_FEATURES = TIMER_FEATURES | FLOAT32_FILTERABLE`, Geraet (headless
  und App `device.rs`) fordert es an, Leseweg folgt `device.features()` (nur GL hat es nicht). Ein
  `override` fuer den Leseweg geht nicht: wgpu prueft Textur-Sampler-Paare auch in toten Zweigen.
  Caches: `lru.rs` (2 Eintraege, Proxy + ein Ziehbild) fuer Entrauschen, Detail und Masken-Wirkung;
  Entrauschen-Schluessel = `SourceTexture::id` (eindeutig je Upload) + Groesse + Regler + `sigma`
  (`scaled`), Detail-Schluessel = Eingang + Groesse; `invalidate_caches()` (frueher
  `invalidate_mask_effects`) leert alle nach OOM/Geraeteverlust. Varianten-Bit `DETAIL_STAGE`
  (`Variant::COUNT` 16, Labels `…-d1`, Uber `develop-m1-t1-l1-d1`).
  **Rauschmodell auf der CPU** (`lumen_gpu::denoise`, rein): `estimate_noise(img, 2)` (Schwachtextur-
  Bloecke, 8 Klassen ueber sRGB-Y, je Y/Cb/Cr, Rauschhuelle, `MIN_CLASS_SAMPLES` 8000), `NoiseModel::scaled`
  auf die Zielgroesse, Stufe i = `sigma · k_i`, `level_uniforms` (Garrote-Faktoren, Chroma-Fuehrung E0 3)
  je Stufe auf der CPU; `DevelopParams::noise: Option<NoiseModel>` (`None` = kein Entrauschen). Faktoren
  LG 3 / CG 3 / DG 0,8 vom Spike, nicht ohne neue Messung aendern. Testhooks `__denoise_passes`,
  `__detail_passes`, `__read_denoised`, `__read_detail_cache` (erweiterter Cache), `__with_detail_filter`.
  Spike-Code `desktop/spikes/n5-denoise/` (eigener Workspace, nicht in `make ci`). Plan + Ledger:
  `docs/superpowers/plans/2026-12-04-n5-detail.md`, `...-n5-ledger.md`, Spec
  `docs/superpowers/specs/2026-12-04-n5-detail-design.md`.
- **GPU-Tests teilen ein Geraet**: `tests/common/golden.rs::gpu_fuer_test()` liefert `&'static Gpu` (OnceLock);
  mehrere `Gpu::headless()` parallel liessen Mesa anv sporadisch mit SIGSEGV abstuerzen. Nur `errors.rs`
  (Device-lost) baut eigene Geraete.
- **Benchmark-Gate**: `lumen-bench --gate testbox|reference --runs 5 <Z6III.NEF>` (Exit 1 bei verfehltem
  Ziel; testbox 300/2000/3000 ms + `core_p95` < 8 ms, reference 150/1250/1500/8; Warnziel bearbeitbar
  `editable_target_ms` testbox 1000, reference 500). `ci.sh` ruft es auf
  testbox nach `make -C desktop ci`. Frame-Set mit Tonkurve (`curve-s`, N3). N4: drei weitere harte
  Frame-Gates auf beiden Profilen: `edit_p95` (`FRAME_EDIT` = Linse D7100-Profil + 1 Verlauf + 1 Radial)
  < 8,8 ms, `heavy_p95` (4+4 Masken, Linse, TCA) < 9,6 ms, `heavy_drag_p95` (Maskenzug, Drag-Proxy)
  < 8 ms. N5: Frame-Set `detail` (`frame_sets::detail`, alle vier Stufen an, Caches warm) hart
  `detail_p95` < 9,6 ms, dazu hart `denoise_drag_ms` <= 16 (Vorpass + Detail-Cache + Develop auf dem
  960er-Ziehbild) und `denoise_proxy_ms` <= 114 (auf dem Proxy, beim Loslassen); Grenzen vom Spike,
  beide Profile, nicht lockern. Auf Software-Adaptern werden die Entrauschen-Serien gar nicht gemessen
  (WARP-Bench sonst > 100 min). `editable_ms` enthaelt die Proxy-Schaetzung (+11–13 ms).
  `ci.sh` macht genau einen Lauf `lumen-bench --gate testbox --retry-red-frames --runs 5` (nicht den
  schlechtesten von 5); `--retry-red-frames` (nur mit `--gate`, Manuel 2026-12-09, 4C): ist ein
  Frame-Gate rot, misst `lumen-bench` die Frames einmal neu, ein Frame-Gate zaehlt nur rot, wenn es auch
  in der Wiederholung rot ist (je Gate; Erstversuch im JSON unter `gate.frame_first_attempt`); die
  Abnahme wertet zusaetzlich den schlechtesten von 5 Gate-Laeufen (`bench5.sh`, von Hand ueber TB,
  ohne den Schalter, dort gilt die Serienregel). Gleiche SKIP/FEHLER-Regeln wie
  `core_p95`. **Messregel Serien (Manuel 2026-12-07)**: `bench5.sh` und `bench-catalog.sh` starten
  nur auf ruhiger testbox (`scripts/ruhige-testbox.sh`: kein fremder tb-run-Slot, PSI cpu avg300
  < 5 %, wartet bis 30 min, sonst Exit 3 = Serie ungueltig, nicht rot); ein roter Einzellauf wird
  sofort einmal wiederholt und zaehlt nur rot, wenn auch die Wiederholung rot ist (erster Versuch
  bleibt als `/tmp/n5-bench-rot-<i>.json` bzw. `/tmp/n6-catalog-bench-rot-<i>.json`, beide Werte
  ins Ledger). Fuer den Einzellauf in `ci.sh` gilt sie nur fuer die GPU-Frame-Gates
  (`--retry-red-frames`, s. o.). N6-Katalog-Gates: G3 `thumb_visible_p95` zaehlt nur Kacheln, die ohne
  Vorschaubild sichtbar werden (Vorlauf nicht als 0 ms, Manuel 2026-12-09, 1A), G3b `thumb_cached_p95`
  nur Anforderungen sichtbarer Kacheln (Vorlauf-Anforderungen nicht, 2A), gemessen in der Raster-Phase mit
  12 Spruengen ausserhalb von Vorlauf und Textur-LRU (Manuel 2026-12-10, G3b = B; 0 Messwerte = FEHLER); G6 auf testbox nur
  BERICHT (Manuel 2026-12-08: `BERICHT G6 …` mit Lumen-MB/s, Vergleichskopie und Verhaeltnis, nie
  Exit 1, fehlende Messung bleibt FEHLER; DRAM-lose testbox-SSD mit SLC-Cache-Einbruch nach ~2 GB,
  Verhaeltnis schwankte 69-134 %), reference hart (Lumen >= 90 % der Vergleichskopie davor/danach im selben Lauf: dieselben Dateien je
  Datei seriell mit demselben SHA-256 auf eigenem Thread, `fsync`, Warten auf den Hash, `rename` +
  Verzeichnis-`fsync` wie Lumen; misst Lumens Mehraufwand, nicht den Hash: ohne SHA-NI begrenzt
  `sha2` den Kamera-Import auf ~210 MB/s), reference zusaetzlich >= 600 MB/s; G7/G8 laufen je Lauf zuerst, vor der Importlast von G4/G5 (testbox-SSD); G9 `bg_core_p95` (Frame-Set `core_p95` unter Hintergrund-Last)
  < 8 und G9e `bg_edit_p95` (`FRAME_EDIT` unter Last) < 8,8, beide hart. **Katalog-Bench**: `lumen-bench
  catalog --gate testbox|reference [--quick] [--runs n] [--out datei]` (Schritte per
  `LUMEN_BENCH_CATALOG_STEPS`, z. B. `app,g9`), Bench-Daten per `desktop/scripts/catalog-corpus.sh` nach
  `LUMEN_BENCH_DATA` (Standard `~/work/lumen-bench-data`, ~2,7 GB: 10 000 Hardlinks, 2 GB Kartenkopien;
  nie tmpfs, das Skript bricht dort ab), 5er-Serie `desktop/scripts/bench-catalog.sh` (worst/mean je Gate).
  `ci.sh` laeuft `--quick` (G5 mit 1 000 Bildern). Stand 2026-12-01: testbox
  gruen (`core_p95` 7,42 ms, Marge zu 8 ms klein, F10 per `HslLut` + N3-Shader-Umformungen), reference
  gruen (bearbeitbar 1 177 ms, Grenze 1 250 ms nach F8, Warnziel 500 ms). Grenzen nicht lockern.
  `--allow-software` nur fuer WARP (Windows-VM).
  `bearbeitbar` auf testbox ~1650 ms allein, bis ~2050 ms wenn parallel ein anderes Projekt in tb-run laeuft
  (Grenze 2000) — bei rotem Gate erst `tb-status` pruefen. Software-Adapter/keine Zeitstempel = FEHLER.
  Shader-Profil: Stufen in `develop.wgsl` per sed abschalten, je Variante `lumen-bench --gate testbox --runs 1`.
  Testbox-Platte: N3-`target/` wuchs auf 60 GB (debug + xwin) und fuellte die Platte; nach Laeufen
  `target/debug` und `target/x86_64-pc-windows-msvc` loeschen, `df -h ~` pruefen. N4: `make ci` mit
  Debuginfo braucht ~31 GB und lief beim Linken voll -> `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
  CARGO_PROFILE_TEST_DEBUG=0 make ci` (target/debug ~2,4 GB, prueft dasselbe).
- **`LUMEN_REPO_ROOT`** ueberschreibt die Repo-Wurzel fuer Fixtures/Goldens (Binaries ausserhalb des
  Repos, z. B. auf CachyTop oder in der Windows-VM). Gilt in allen drei Crates: `lumen_raw::testutil::
  repo_path`, lumen-gpu `tests/common/golden.rs`, lumen-core `tests/common/mod.rs` (`repo_root()`,
  `fixture_path()`). Laufzeit-Pfade nie direkt aus `env!("CARGO_MANIFEST_DIR")` bauen; `include_str!`
  (eingebettet) ist davon nicht betroffen.
- **Windows-Check**: rsync, dann auf testbox `LUMEN_LIBOMP_DIR=... desktop/scripts/build-windows.sh`
  (cargo-xwin, clang-cl; baut Testbinaries von lumen-raw, lumen-gpu, lumen-core, lumen-sidecar, App `lumen`
  + `lumen-bench` + `lumen.exe` (Selbsttest im echten Fenster, `oem/selftest.ps1`), kopiert
  ganzen Korpus laut Manifest, Goldens, lumen-core-Beilagen, insta-Snapshots nach `share/repo/`), dann
  `ssh testbox "tb-win run lumen ~/work/lumen/desktop/.win-test --until install-result.txt --timeout 80"`
  (N4: 84 Testbinaries, kittests auf WARP ~10 min; mit 30 min kam kein Ergebnis; N5: 91 Testbinaries,
  ~48 min gesamt, `install.bat` schreibt Zeiten je Binary nach `share/progress.log`; N6: 135 Testbinaries,
  `lumen-catalog`-Tests dynamisch aus `crates/lumen-catalog/tests/*.rs`, Katalog-Selbsttest mit
  `subst K: C:\lumen-card` als Karte und 10 000 Dateien in `C:\lumen-watch` fuer `watcher_start_ms`). `build-windows.sh`
  bricht ab, wenn ein Binary aus `PFLICHT_TESTS` fehlt, und schreibt `goldens-png.expected` (78 PNGs),
  das `install.bat` einzeln prueft. Build mit `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
  CARGO_PROFILE_TEST_DEBUG=0` (Platte).
  `install.bat` setzt `LUMEN_REPO_ROOT`, `LUMEN_REQUIRE_FIXTURES=1`, `INSTA_WORKSPACE_ROOT=repo\desktop`,
  `INSTA_UPDATE=no`; FAILED bei Binary mit 0 Tests, fehlendem Golden-Ordner, fehlender Bench-JSON.
  Reihenfolge wichtig: `rsync --delete` leert `.win-test/share/` (Inhalt entsteht nur auf testbox).
  VM hat keine GPU -> DX12-WARP, nur Funktion (`SKIP core_p95 (Software-Adapter)`).
  Rechte-Tests sind `#[cfg(unix)]` mit gezaehltem `SKIP <name> (Windows)`; `windows-skips.expected` wird
  aus den Quellen erzeugt, `install.bat` scheitert bei jeder Abweichung.
- **testbox-Voraussetzungen**: `libclang-common-21-dev`, `clang-21`/`lld-21`/`llvm-21`, `cargo-xwin`,
  Target `x86_64-pc-windows-msvc`, User in `render`/`video` (sonst faellt wgpu still auf lavapipe
  zurueck), pnpm in `~/.local/bin`. Nach `usermod` erbt der laufende tb-ci-Dienst die Gruppen nicht:
  `grep Groups /proc/$(systemctl --user show -p MainPID --value tb-ci)/status` muss 44 und 991 zeigen,
  sonst bei leerer testbox `sudo systemd-run --on-active=2 systemctl restart user@1000.service`.
- **Plugin-Crates** (`lumen-plugin-manifest`, `lumen-plugin-api`, MIT OR Apache-2.0, ohne Host): Sync-Tests
  lesen Codeblöcke direkt aus `docs/superpowers/specs/2026-11-28-plugin-system-design.md` (Beispiel-Manifest,
  `SIGNATURES`, WIT). Spec-Beispiel ändern bricht Tests: Spec, Code und `wit/since_v0.1.0/lumen-plugin.wit`
  zusammen ändern. Manifest-Schema `schemas/lumen-plugin.schema.json` per
  `LUMEN_BLESS=1 cargo test -p lumen-plugin-manifest --test schema`. `make -C desktop deny` = cargo-deny
  (Lizenzen inkl. `AdditionRef-Lumen-Plugin-Exception`), auf testbox installiert.
- **Unter Windows sind bindgen-C-Enums `i32`** (Linux `u32`) -> bindgen-Typalias nutzen, nicht `u32`.
- **egui-Gotchas**: KWin schickt bei Bildschirm aus/DPMS keine Frame-Callbacks -> eframe ruft `ui()`
  nicht mehr auf; Hintergrundarbeit nie an `ui()` haengen. Entwicklungs-Ausgabe als `Rgba8Unorm`
  (nicht `*Srgb`, Shader schreibt sRGB-kodiert) und `NativeOptions::dithering = false`, sonst
  doppelte Kodierung bzw. ±1 Rauschen. ★ ⚑ ✖ sind ohne eingebettete Symbolschrift Tofu.
  egui 0.37 bricht API pro Minor (`App::ui`, `Panel::left`) — Quellen lesen, nicht Web-Beispiele.

## Code-Style

- **Backend Python**: Pydantic 2 mit `model_config = ConfigDict(extra="forbid")` auf In-Schemas. SQLAlchemy 2 declarative (Mapped[]). Typing strikt. Tests mit testcontainers, function-scope-Engine + SAVEPOINT-Rollback.
- **Frontend TS**: kein `any`, kein non-null assertion ohne Grund. ESLint mit `react-hooks/refs` und `no-unsafe-*`. Imports sortiert (lokal alphabetisch nach Modul). Comments deutsch ohne Umlaute.
- **Tests**: Beschreibung in deutsch ohne Umlaute (z.B. „Belichtung wird geklemmt"). `data-testid` ist die stabile Test-API.
- **UI-Strings (User-sichtbar) MIT echten Umlauten** — `ä`, `ö`, `ü`, `ß`, `Ä`, `Ö`, `Ü`. Betrifft JSX-Text, `title=`, `aria-label`, `placeholder`, Toast-Texts, Error-Messages an User. Code-Comments und Test-Beschreibungen bleiben ohne Umlaute. Faustregel: Wenn der String im Browser angezeigt wird, gehoeren echte Umlaute rein.

## Wireformat

- **Komplett camelCase** (D4 erledigt). Pydantic-Attribute bleiben
  snake_case, `alias_generator=to_camel` + `serialize_by_alias=True`
  in `CAMEL_BASE_CONFIG`/`CAMEL_OUT_CONFIG` mappen sie. Eingang
  akzeptiert via `populate_by_name=True` weiterhin Snake-Case
  (Backwards-Compat fuer alte Clients).
- Frontend-Typen in `src/api/client.ts` sind 1:1 camelCase.

## Gotchas

- **Schema-Drift**: `MAX_LINEAR_MASKS=4`, `MAX_RADIAL_MASKS=4`,
  `HSL_CHANNELS=8`, `DISTORTION_GAIN`, `VIGNETTE_GAIN` leben in
  TS-Modulen UND als GLSL-Literal. Sync-Test in
  `frontend/tests/shader-limits-sync.test.ts`.
- **Prozessversion (H1)**: `adjustments.processVersion` 1|2|null, kein Slider.
  Lightroom-Semantik: Edit-State ohne Version = 1 (`ImageEditState`-Validator,
  `normalizeProcessVersion`); Presets ohne Version bleiben `null` und lassen
  beim Anwenden die Version des Bildes unangetastet (`explicitProcessVersion`,
  `merge_edit_state` kopiert nur nicht-null). `defaultAdjustments()` und
  frische Bilder im Batch-Apply = 2. PV1-Shaderblock (`toneProcessV1`) ist
  per Snapshot-Test eingefroren. PV2-Konstanten leben in `tonemap.ts` UND als
  GLSL-Literal (Sync-Test); `tonemap.ts:toneStage` ist die TS-Referenz der
  Shader-Tonstufe (Tests laufen dagegen, jsdom hat kein WebGL).
- **edit-groups.json ist Single Source** fuer das Gruppen->Feld-Mapping:
  `backend/schemas/edit-groups.json`. Das Backend liest sie zur Laufzeit aus
  `backend/schemas/` (Backend-Build-Context `../backend`, per `COPY . .` im
  Image). Das Frontend importiert sie beim Vite-Build via
  `../../../backend/schemas/edit-groups.json` (`profileGroups.ts`). **Docker-
  Falle:** anders als `lensProfile.ts`/`infra/` ist das NICHT frei — die
  Datei muss aktiv in den Frontend-Build-Context: (1) Root-`.dockerignore`
  schliesst `backend/schemas/*` aus, mit Ausnahme
  `!backend/schemas/edit-groups.json`; (2) `frontend/Dockerfile` macht
  `COPY backend/schemas/edit-groups.json /app/backend/schemas/edit-groups.json`
  vor `pnpm build`. Ohne beides bricht NUR der Prod-Docker-Build (lokal/CI
  `pnpm build` findet die Datei auf der Platte). `infra/` liegt zudem nicht im
  Backend-Image — deshalb `backend/schemas/` statt `infra/` als Ablageort.
- **`pnpm exec` braucht `cwd=frontend/`**: aus dem Repo-Root kommt
  `ERR_PNPM_RECURSIVE_EXEC_NO_PACKAGE`. `cd frontend && pnpm exec ...`.
- **localStorage in vitest ist flaky**: Module-Level-Variable als
  primaere Wahrheit + localStorage als Sync-Backup (siehe `consent.ts`
  `cachedConsent`-Pattern). `setItem` in `beforeEach` greift nicht
  zuverlaessig im naechsten Test.
- **WebGL-Tests in jsdom**: Canvas-getContext fehlt. Pure-Funktion
  schreiben, die einen RGBA-`Uint8Array` nimmt (siehe
  `autoStraighten.ts:analyzeStraightenAngle`) — Tests benutzen
  synthetische Buffer ohne OffscreenCanvas.
- **`@typescript-eslint/unbound-method` mit `vi.fn()`**: wenn ein Mock
  ueber Spread an einen ApiClient-Method-Slot gebunden wird, lint
  meckert. Fix: in der FakeApi-Interface die jeweilige Method als
  `: Mock` typisieren statt von ApiClient erben.
- **Mediapipe ESM-Bundling**: `@mediapipe/face_detection` ist UMD-only
  und bricht Rolldown. Vite-`resolve.alias` auf
  `src/editor/__shims__/mediapipe-face-detection-shim.ts`; TF.js-Runtime
  macht den Mediapipe-Pfad ohnehin nicht aktiv.
- **Crop-Output-Pipeline**: Canvas-Groesse = `imageDims × cropSize`
  (in `Renderer.render` via `outputSize`-Parameter, sonst wird das Crop
  gestreckt). Mask-Overlays speichern Mask-UV im Source-System;
  Drag/Anzeige laufen via `forwardUvTransform` /
  `invertUvTransform` aus `transform.ts`.
- **Bildschirmfoto*.png im Repo-Root** ist gitignored — bei `git add -A`
  trotzdem aufpassen, dass keine versehentlichen Screenshots reinrutschen.
- **Adjustments-Form**: 10 numerische Slider plus `hsl: HslAdjustments
  | null`. `Object.values(adjustments)` enthaelt daher `null` —
  ueber `ADJUSTMENTS` iterieren oder `hsl` separat behandeln. `null`
  bedeutet HSL inaktiv (spart 24 Felder im Preset-JSONB).
- **GLSL-Loop-Bound**: Const-Loop-Bound `MAX_*_MASKS` mit
  `if (i >= u_num*) break;` als uniform-driven Early-Termination —
  GLSL ES 3.00-konform. Nicht ändern auf dynamic loop bound.
- **Keycloak-Realm**: `registrationEmailAsUsername=true` macht aus
  Username automatisch die Email. `directAccessGrantsEnabled=true` ist
  für Tests an, sollte vor Public-Launch aus.
- **Upload-Groesse doppelt geprueft**: die POST-Policy begrenzt auf die
  angekuendigte Groesse; `confirm_upload` prueft zusaetzlich gegen
  `max_image_size_bytes` + Object löschen + DB-Row weg + 413 (Defense-in-Depth).
- **Histogram-Readback** im Frontend nutzt `OffscreenCanvas` +
  `drawImage()` auf das WebGL-Canvas — funktioniert weil Renderer mit
  `preserveDrawingBuffer: true` läuft.
- **Sidebar-Section-State** in `localStorage.lumen.section.<id>`
  persistiert pro User-Browser. E2E-Tests müssen Sections via
  `${testId}-toggle` klicken, falls collapsed-by-default.
- **Default-Presets**: 20 Stück werden beim JIT-Provisioning
  angelegt (siehe `auth.py`-Eintrag oben). Bestehende User bekommen
  Erweiterungen nicht nachträglich — nur über manuellen `POST /presets`.
  Sync-Endpoint ist Backlog.
- **WebGL-Compile-Time**: bei Shader-Änderungen kann der Renderer
  beim ersten Image-Load crashen. Browser-Devtools-Console gibt
  `WebGLRendererError` mit GLSL-Log aus.
- **Pydantic EmailStr und Test-User**: `EmailStr` lehnt special-use-TLDs
  (`.local`, `.test`, `.invalid`) ab. Wenn Legacy-Test-User mit
  `@test.local` in der DB stehen, bricht Output-Validation. Fix: `str`
  statt `EmailStr` in Out-Schemas (z.B. `AdminUserOut.email`,
  `FeedbackOut.userEmail`); Validation am Token-Decode reicht.
- **Keycloak-Realm-Roles im access_token**: `realm_access.roles` und
  `resource_access.<client>.roles` stehen im **Access-Token**, nicht im
  ID-Token. `auth.user.profile` (oidc-context) ist der ID-Token —
  Frontend-Role-Checks muessen `auth.user.access_token` decoden (siehe
  `useIsAdmin.ts`). Backend dekodiert ohnehin den access_token, also
  kein Drift.
- **react-hooks/set-state-in-effect**: ESLint blockt `setState` im
  `useEffect`-Body. Ersatz: lazy `useState(() => init())`, `useMemo`
  fuer derived state, oder Parent-Unmount via `{open && <X/>}` statt
  `open`-Prop. Beispiel: `OnboardingTour` wird vom Editor unmountet
  statt intern via `open`-Prop reset.
- **JSX + deutsche „..."-Quotes**: ASCII-`"` als Closing-Quote
  terminiert JS-Strings. In JSX-Text geht's, in JS-String-Literalen
  nutze U+201C (`"`) oder ASCII-single-quotes als Workaround.
- **Overlay-pointer-events**: Vollbild-Wrapper (Tour, Spotlight)
  muessen `pointer-events: none` sein und nur die Tooltip-/Modal-
  Karten `pointer-events: auto` setzen — sonst blockiert der Wrapper
  Klicks aufs hervorgehobene Target.

- **S3 = Garage ueberall** (Prod, Dev, pytest, CI; dxflrs/garage v1.3.1).
  Image hat keine Shell -> Einrichtung (Layout, Key-Import, Bucket) ueber die
  Admin-API mit `backend/scripts/garage_init.py` (stdlib-only, auch von der
  conftest genutzt). Key-Format `GK`+24 hex, Secret 64 hex, Region `garage`,
  Bucket-Namen >= 3 Zeichen. Dev-Key hat Owner-Recht (nur fuer CORS),
  Prod-Key nicht. Fehlermeldung steht im Response-Body der Admin-API.
- **Uploads = Pre-Signed POST** (nicht PUT): `POST /images` liefert
  `uploadUrl` + `uploadFields`; Browser schickt multipart mit allen Feldern
  und `file` ZULETZT. Policy bindet Key, Content-Type und
  `content-length-range` (= angekuendigte Groesse) — groessere Bodies lehnt
  Garage mit 400 ab. Test-Helper: `backend/tests/s3_upload.py`.
- **Netztrennung Prod**: nur `lumen-web` im `caddy-proxy`-Netz; nginx
  (`frontend/nginx.conf`) proxied `/api`, `/auth`, `/lumen-images` intern.
  Caddy-Block routet alles an `lumen-web:8080`, Pfad-Policies bleiben im Caddy.
  Neue Services NICHT ins `caddy-proxy`-Netz haengen.
- **Keycloak >= 26.x Audience-Mapper**: `included.client.audience` wirkt nur
  fuer EXISTIERENDE Clients. Es gibt keinen Client `lumen-api` -> Mapper
  muss `included.custom.audience: lumen-api` nutzen, sonst fehlt `aud` und
  jeder API-Call ist 401. `deploy.sh` migriert den Live-Mapper.
- **Uploads ueber Staging-Key**: Pre-Signed POST zeigt auf
  `{uid}/staging/{id}`, `confirm` kopiert serverseitig nach `originals/` und
  prueft Groesse + Magic-Bytes am finalen Objekt. Finale Keys werden nie
  zum Schreiben herausgegeben.
- **Marketplace-Vorschau = serverseitiges JPEG** (`app/previews.py`): beim
  Veroeffentlichen re-encodet Pillow das Preview-Bild (max 1600px, ohne
  Metadaten) nach `{uid}/previews/{preset_id}.jpg`. Der Marketplace signiert
  NUR `preview_key`, nie Originale. Test-/E2E-Fixtures brauchen daher echte,
  dekodierbare JPEGs (`backend/tests/images.py`). Bestand: `deploy.sh` ruft
  `scripts.backfill_previews` (idempotent).
- **Kontingente**: `MAX_USER_STORAGE_BYTES` (10 GiB), `MAX_USER_IMAGES`
  (5000), `MAX_USER_PRESETS` (500). `GET /images`/`GET /presets` paginieren
  (`limit`/`offset`, max 500, Header `X-Total-Count`); `listImages` im
  Frontend sammelt alle Seiten ein.
- **RAW-Magic-Bytes**: CR2/NEF/ARW/DNG brauchen TIFF-Header, CR3 `ftypcrx `,
  RAF `FUJIFILMCCD-RAW` — Fake-RAW-Bytes in Tests bekommen 415.
- **DB-Rollen Prod**: API laeuft als `lumen_app`, Keycloak als `keycloak`
  (keine Superuser; `deployment/initdb/02-app-roles.sh`, von `deploy.sh`
  idempotent ausgefuehrt). Passwoerter `LUMEN_DB_APP_PASSWORD` /
  `KEYCLOAK_DB_PASSWORD` in `.env` — manuelle `docker compose`-Aufrufe
  scheitern ohne sie.
- **KC intern**: Backend nutzt `KEYCLOAK_INTERNAL_URL` fuer JWKS/Token/Admin-
  REST; `/auth/admin/*` ist in Caddy+nginx 404. Service-Account-Client
  `lumen-admin` (nur `manage-users`) legt `deploy.sh` an und schreibt das
  Secret in `.env`.
- **Deploy-Env**: `deployment/lib/env.sh` (`load_dotenv`, `ensure_private_file`) statt `. .env` — kein Shell-Expand; `$` nur in `'...'`. `.env` wird auf 600 gesetzt. `KC_BOOTSTRAP_ADMIN_*` nur beim Erst-Install (nie in `.env`).
- **Preview-Builds** gedrosselt: max 2 parallel pro Prozess, 25 MB Quelle, 10/min pro User; versionierte Keys `{uid}/previews/{preset_id}-{hex}.jpg`.
- **Bild-Vorschaubilder (H2a)**: Browser rendert (Library-Upload bzw. Editor via `Canvas.renderThumbnail`, gedrosselt in `useThumbnailUploader`), Server re-encodet in `PUT /images/{id}/thumbnail` (Multipart, max 1 MB = unter dem globalen 1-MiB-Body-Limit, 30/min) — bewusste Ausnahme von „Pixel nicht durch FastAPI". Dekodieren laeuft ueber `previews._decode_clean` und teilt `_BUILD_SEMAPHORE` mit der Marketplace-Vorschau. Keys `{uid}/thumbs/{id}-{hex}-{400|1600}.jpg`; `ImageOut.thumbUrl/previewUrl` werden pro Liste signiert (eigener SigV4-GET-Presigner `app/s3_presign.py`, ~15 µs/URL statt ~0.2 ms mit boto3, byte-identisch per Test; ab 100 Bildern im Threadpool). Braucht `python-multipart`. FormData-Bodies im `request()` des ApiClient bekommen KEINEN JSON-Content-Type.
- **Web-Container unprivilegiert**: `nginx-unprivileged` auf Port 8080.
- **Sicherheits-Audit 2026-11** (`docs/security/2026-11-28-security-audit.md`, Umsetzung + Prod-Runbook
  `docs/security/2026-11-29-security-fixes-runbook.md`):
  - **Bild-Dekodierung nur im Subprozess** (`backend/app/image_decode.py`, aufgerufen aus `previews.py`):
    leere Umgebung, RLIMIT_AS 768 MB (API) bzw. 1,5 GiB (Backfill), CPU 20 s, NPROC 0, eigene
    Prozessgruppe (killpg vor dem Reap), stdout max 16 MB / stderr 4 KB. Protokoll: erstes stdout-Byte
    = Netz-Isolationsstatus, dann JPEGs mit Laenge. Fake-Worker in Tests muessen das Statusbyte
    schreiben. Vorfilter: JPEG nur SOF0/1/2 und nur APPn/DQT/DHT/DAC/DRI/COM vor SOF; TIFF nur
    none/LZW/Deflate/PackBits, max 64 IFDs / 4096 Eintraege, kein BigTIFF; MPO ueber eigenen MP-Index.
    `_isolate_network()` nie im pytest-Prozess aufrufen (netns bricht testcontainers).
  - **Edit-Revisionen** (Migration 015): `GET /images/{id}/edit` liefert `revision`; `PUT` braucht
    `?revision=N` (0 = neu) oder `If-Match`, 409 bei Konflikt, 428 ohne. Der Client verkettet Saves
    und raet nie Revisionen (`client.ts`). Backend-Tests mit PUT /edit brauchen `?revision=`.
  - **Uploads**: Policy max 300 s, `content-length-range` ab angekuendigt − 64 KiB; `confirm` nur fuer
    `pending`; Staging ohne pending-Row loescht der Janitor sofort, Derivate ohne Referenz nach 1 h.
  - **DELETE /me** braucht frische Anmeldung (`auth_time` ≤ `REAUTH_MAX_AGE_SECONDS`, sonst 401
    `reauth_required`); das Frontend loggt neu ein und prueft sub + Einmal-Nonce vor dem Loeschen.
    Backend-Tests holen Tokens per Auth-Code-Flow (`tests/kc_browser_login.py`), nicht per ROPC.
  - **DB-Rollen**: `lumen_migrator` besitzt das Schema (Alembic in `deploy.sh`), `lumen_app` nur DML.
  - **Janitor** laeuft per Cron (`deploy.sh` installiert idempotent, `deployment/janitor.sh` mit flock,
    Timeout, Alarm ueber `ALERT_CMD`). Ops-Tests: `bash deployment/tests/run.sh`.
  - **Matomo** liegt gepinnt unter `frontend/public/vendor/`, nicht auf App-Routen (`trackedPaths.ts`).
  - **ci.sh-Gates** zusaetzlich: `audit` (pip-audit, `pnpm audit --prod`; Ausnahmen in
    `backend/pip-audit-ignore.txt` bzw. `pnpm.auditConfig`), `shellcheck` (Docker-Image
    `koalaman/shellcheck:v0.10.0`), `nginx` (`frontend/scripts/nginx-smoke.sh`), `ops`.
- **libraw-wasm liest nur camelCase-Optionen** (`outputBps`, `useCameraWb`,
  `noAutoBright`, `autoBrightThr`): snake_case wird still ignoriert (bis H1b
  lief deshalb alles mit Tageslicht-WB). Optionen stehen zentral in
  `RAW_DECODE_SETTINGS` (`raw.ts`): Kamera-WB, sRGB, Auto-Helligkeit mit
  `autoBrightThr` 0.005 — gleich fuer 8 und 16 bit, Messwerte im H1b-Spec
  „Nachtrag Kamera-WB". `imageData()` mit `outputBps: 16` = `Uint16Array`,
  `w×h×3`, 8 bit = 16 bit >> 8.
- **RAW-Quelle 16 bit (H1b)**: Canvas haelt `Rgb16Image` (nicht ImageBitmap),
  Live-Vorschau per CPU-Box-Filter verkleinert, Textur `RGB16F` (Half,
  `UNPACK_ALIGNMENT` 1). Welche Praezision aktiv ist: `data-source-precision`
  am `editor-canvas`. Shader sieht weiter sRGB 0..1 — nichts am Shader aendern,
  um „mehr Headroom" zu bekommen, libraw klemmt bei Weiss.
- **Editor-Autosave**: `useEditAutosave` (in `Editor.tsx`) flusht per
  `keepalive` bei Unmount/`pagehide`/Tab-Hidden; jede Bild-Ladung bekommt
  eine Generation (`beginLoad`) und setzt den Store via `resetForNewImage()`
  komplett zurueck.
- **Bibliothek-Ansicht in Tests**: Default ist das Raster (H2b). Tests fuer die
  Listenansicht (`image-row-*`) setzen `setLibraryView("list")` im
  `beforeEach` (Modul-Cache, nicht localStorage); E2E loescht
  `lumen.library.view` per `addInitScript`. Aktions-testids
  (`image-select/edit/delete-*`) sind in beiden Ansichten gleich.
- **Bibliothek-Einzeltasten (H2c)**: laufen nur ueber `getSingleKeyShortcutsEnabled()`
  und `isShortcutBlocked` (Eingabefeld fokussiert oder `[data-popup-open]` im
  Bereich — `ColorLabelPicker` setzt das Attribut, solange die Palette offen
  ist; `Modal` ignoriert Esc darin, damit Esc zuerst nur das Menue schliesst).
  Pfeiltasten in der Lupe sind keine Zeichen-Kuerzel und bleiben immer aktiv.
  Dialog-eigene Tasten gehoeren an `Modal onKeyDown` (Karte), nicht an ein
  inneres div: ohne Layout (jsdom) und nach Klick auf eine nicht-interaktive
  Flaeche hat die Karte selbst den Fokus. Die `library-announce`-Region
  wandert waehrend Lupe/Vergleich in den Dialog (aria-modal) — es gibt sie
  immer genau einmal. H2d: Listen-Zeilen (`image-row-*`, jetzt ein fokussierbares
  `div role=group` im `li`) nutzen denselben Dispatch (`onImageKey`). `Z` ist
  nur in der Lupe belegt.
- **Esc-Reihenfolge in Dialogen (H2d)**: `Modal` faengt Esc per Capture-Listener
  am `document` ab — ein `onKeyDown` der Karte kommt zu spaet. Wer Esc zuerst
  selbst braucht (Lupe: Zoom verlassen), nutzt `Modal onEscape` (true = verarbeitet,
  Dialog bleibt offen).
- **Bibliothek-Filter in der URL (H2d)**: `minRating`/`colorLabel`/`flag`/`sort`
  stehen in den Suchparametern von `/library` (`library/filterUrl.ts`), nicht im
  State. Tests mit Filter-Startzustand: `MemoryRouter initialEntries={["/library?…"]}`
  (Helfer `tests/library-fakes.tsx`: `renderLibraryAt`, `locationSearch`).
  `colorLabel=none` = ohne Label (nur Filter, PATCH lehnt `none` ab).
- **Worktree-Build**: `pnpm build` prerendert und braucht die KC-Variablen —
  in frischen Worktrees fehlt die ignorierte `frontend/.env.local` (`cp
  .env.example .env.local`), sonst bricht `prerender` mit „Run-Time-Config
  'KEYCLOAK_AUTHORITY' fehlt" ab. `backend/.venv` fehlt dort ebenfalls.
- **PATCH /images vs. /images/{id}**: Batch-Route ist `PATCH ""` — `colorLabel:
  null` loescht, weggelassen laesst unveraendert (Pydantic `model_fields_set`).
- **Port 5173 belegt** (anderes Dev-Projekt): Vite weicht auf 5174 aus —
  KC-Client-Redirects, Backend-`CORS_ORIGIN` und S3-Bucket-CORS kennen nur
  5173. Fuer lokale E2E entweder den anderen Server stoppen oder 5174 zur
  Laufzeit freischalten und `LUMEN_BASE_URL=http://localhost:5174` setzen.

## Workflow

- **Iteration starten**: Spec in `docs/superpowers/specs/YYYY-MM-DD-<thema>-design.md`, optional Plan in `docs/superpowers/plans/`. Roadmap-Eintrag in `docs/06-roadmap.md` aktualisieren.
- **Commit-Style**: Conventional `feat()`/`fix()`/`refactor()`/`docs()`/`chore()`. Co-Author-Trailer für Claude-Sessions.
- **Reviews**: Code/Security/DSGVO/UX-Reviews dispatched parallel via Agent-Tool, Findings in einem zentralen Plan zusammengeführt.
- **Vor Push** an Production-Stack: `pnpm build && pnpm lint && pnpm test && pnpm exec tsc -b --noEmit` und `pytest -q` müssen grün.
- **Gestapelte PRs + Squash**: nach Squash des unteren PRs den oberen per `git merge origin/main` nachziehen
  und mit `git diff <alter-HEAD> HEAD` pruefen (muss leer sein). `-X ours` hat sonst schon entfernten Code
  doppelt wieder eingefuegt.
- **`git add -A` erfasst `.pindex/`**, solange die `.gitignore`-Zeile nicht committet ist; rsync mit `--exclude .pindex`.
- **GitGuardian** meldet die Wegwerf-Passwoerter in `deployment/tests/test-db-roles.sh` (False Positive).
- **Repo-Setup**: `gh repo create lumen-light --private --source . --push --description "..."` macht Init+Push in einem Schritt.

### Lokales Stack-Hochfahren

- `docker ps --filter "name=postgres"` checken, ob Port 5433 frei ist.
  Konflikt mit `aum-postgres-dev` (anderes Projekt) ist haeufig:
  `docker stop aum-postgres-dev` plus `docker compose -f deployment/docker-compose.dev.yml up -d --force-recreate postgres` repariert verlorene Port-Bindings.
- **Backend-uvicorn ohne `--reload`**: nach Schema-Aenderungen
  manuell neu starten, sonst alte OpenAPI/Endpoints. Quick-Check:
  `curl -s localhost:8000/openapi.json | python3 -c "import sys,json; print(sorted(json.load(sys.stdin)['paths']))"`.

### Env-Toggles

- `LUMEN_ENV=production` (in `docker-compose.prod.yml` gesetzt) blendet `/docs`, `/openapi.json`, `/redoc` aus.
- `LUMEN_RATELIMIT_STORAGE=redis://lumen-redis:6379/0` schaltet slowapi auf gemeinsamen Counter ueber alle Worker. Default `memory://` = single-worker-only.
- `LUMEN_RATELIMIT_DISABLED=1` schaltet slowapi komplett aus (Backend-Tests).
- `FORWARDED_ALLOW_IPS` (Dockerfile-CMD, Default `127.0.0.1`; Prod-Compose `*`): uvicorn `--proxy-headers` — ohne sieht der Rate-Limiter nur die Caddy-IP.
- `REPORT_MIN_ACCOUNT_AGE_HOURS` (Default 24): Mindest-Kontoalter fuer Marketplace-Reports. E2E setzt `0`, sonst 403 fuer frische Test-User.
- `KEYCLOAK_ADMIN_CLIENT_ID` + `KEYCLOAK_ADMIN_CLIENT_SECRET` aktivieren den Service-Account-Pfad in `delete_me`. Leer = KC-Account bleibt nach `DELETE /me` stehen (Best-effort, kein 5xx).
- Service-Worker registriert nur in PROD-Build (`import.meta.env.PROD`); Dev frisst sonst den Vite-Hot-Reload.

### Janitor-Cron (Production)

`python -m scripts.janitor [TTL_MINUTES]` raeumt pending Uploads aelter als TTL aus DB+S3. Empfohlen alle 5 min im Production-Cluster. Stdout = einzeilige JSON-Statistik fuer Cron-Logging.

## Production-Cluster

VPS auf IONOS (siehe globales CLAUDE.md, MRD-Cluster-ID). Caddy-Network
`caddy-proxy` ist extern. `deployment/docker-compose.prod.yml` baut
backend + web. Keycloak + Garage laufen separat im Cluster (cross-
project shared).

CI: `ci.sh` im Repo-Root (Desktop-, Frontend- und Backend-Gates) ueber `tb-ci` auf testbox;
GitHub Actions sind abgeschaltet. E2E nicht in der Pipeline (Stack-Compose dauert).

## Aktueller Stand

- **Phase N (Desktop, Rust)**: N7 Lupe, Vergleich, 1:1-Zoom, Schaerfe-Overlay, Tasten mit Scope, lokale Presets + 20 Defaults, YAML, Batch-Apply mit Rueckgaengig (Branch `feat/desktop-n7`, Plan Tasks 0–18) Umsetzung fertig 2026-12-16; Task 16: `lumen_raw::alloc` (mmap-Schwelle fest 16 MiB, `malloc_trim` nach vollem Decode und beim Schliessen von Lupe/Vergleich, App = Bench), F16C-Upload unorm16 -> Half (bitgleich zur LUT, LUT-Rueckfall), Editor-Sitzung gibt `Full` bei offener Lupe/Vergleich ab, `LUMEN_DIAG=loupe` mit Editor-Sitzung `cpu_peak_mb` 738 (< 850), `lumen-bench upload-trace`, Overlay-Shader optimiert (Kanten 1,67 ms schlechtester von 5), Raster unter Lupe nicht gezeichnet (`ui_cpu_p95_ms` 1,55), Ursache der `prefetch_render_ms`-Ausreisser = intel_pstate-Takteinbruch nach GPU-Warten, neue Gates + `catalog-batch`, neue Selbsttest-Felder; Task 17: Windows-VM `GESAMT FAILED=0` (175 Testbinaries, `PFLICHT_TESTS` + 25 N7-Binaries). Voller `ci.sh` 2026-12-16: Lauf 1 rot nur an GPU-Gate `edit_p95` 8,83/8,85 ms (Erstversuch und 4C-Wiederholung, Grenze 8,8; `make ci` 2 378 bestanden, Katalog-Gates dadurch nicht gelaufen), Wiederholung auf ruhiger testbox **gruen** (`edit_p95` 8,72, `core_p95` 7,80, `detail_p95` 9,35, `prefetch_render_ms` 24,42, `zoom_tile_ms` 128,62, `sharpness_ms` 132,29, `sharpness_overlay_ms` 1,64, Katalog-Gate bestanden, `catalog-batch` 22,54 ms, Frontend 980 + Vektoren, Backend 691); Reference-Gate N7 nicht gelaufen (CachyTop nur 3–4 GB frei, Swap voll). Offen bei Manuel: `sharpness_tile_ms` 53–66 ms gegen Spec < 30 (nur Bericht), `prefetch_render_ms` Marge nur ~5 ms (intel_pstate), `edit_p95` ohne Marge (8,72–8,85 gegen 8,8), Reference-Gate (N7-Gates + `catalog-batch`), Heat-Skala eng, JPEG-Blockkanten im Kanten-Overlay, Abnahme (Task 19). Mammouth-Zweitmeinung ohne Ergebnis (Budget vermutlich leer), ersetzt durch das Mehragenten-Abschluss-Review.
  N8 Export (`lumen-export`, Kachel-Render, Dialog Strg+E, Stapel-Thread) Umsetzung fertig 2026-12-12, Branch `feat/desktop-n8`; voller `ci.sh` 2026-12-12: Desktop/Frontend/Audit/Shellcheck/nginx/Ops gruen (GPU `edit_p95` 8,83 ms im Erstversuch rot, Wiederholung gruen; `export_bg_core_p95` 7,74 ms; testbox `export_ms` 6 310 ms nur Bericht), Backend-Gate: im ci-Lauf wegen kaputter testbox-venv rot, einzeln 685 bestanden; Windows-VM `GESAMT FAILED=0` (144 Testbinaries; `thumb_render::beenden_bei_budget_null` Drop nach 14,1 ms); Zweitmeinung nicht moeglich (Mammouth-Budget und agy-Kontingent leer); offen bei Manuel: Reference-`export_ms` (hart < 3 000 ms, ungemessen), 0,1 %-WARP-Toleranz bestaetigen, Kartenwurzeln nur aus Katalog, Nutzerordner „Export“ ausgeschlossen (E17), Abnahme (Plan Task 11 Schritt 4). N6 Katalog (`lumen-catalog`: SQLite-Katalog, Referenz- und Kamera-Import, Watcher/Abgleich, `.lumen`-Uebernahme, XMP Bewertung/Label, Vorschaubild-Cache mit Hintergrund-Renderer hinter `GpuScheduler`, Bibliothek mit Raster/Liste/Filtern/Auswahl) Umsetzung fertig 2026-12-11 (Tasks 1–23), gemergt 2026-12-11; voller `ci.sh` gruen in 1 von 3 gueltigen Laeufen (2026-12-11, `ci1211e`, ohne Vorbedingung ruhige testbox; dort Warnung G1c `app_start_ms` 2 360 ms > 1 500): die Leistungs-Gates reissen im CI-Einzellauf bei fremder Last weiter (`ci1211` Katalog G3 726 / G3b 106 ms, `ci1211d` GPU `detail_p95` 9,74/9,78 ms auch mit 4C-Wiederholung), testbox-Katalogserie `5a03f94` je Gate gruen (G3 worst 369 ms, G3b 34 ms nach Manuels Entscheidungen 1A/2A/4C/5A und G3b = B/A/A3), aber vom Skript als ganze rot gewertet (Lauf-1-Wiederholung G4 2 753 / G8 731 ms; Je-Gate-Lesart = Builder-Ruling 14, Frage an Manuel); Bench-Treiber scrollte bis `40fc661` mit Sprung-Vorlauf je Frame, neue Serie UNGUELTIG (fremder Slot), 3 Einzellaeufe auf `40fc661` bestanden (G2 6,26–6,29, G3 335–354, G3b 34–37 ms), Windows-VM `GESAMT FAILED=0`, Reference-GPU-Gate gruen; offen: Reference-Katalog-Gate (G3/G3b/G6) bei freiem Speicher auf CachyTop, echte XMP-Dateien, Zweitmeinung (Kontingente leer), Abnahme (Task 24). N5 Detail (Lichterrettung, Schaerfen, lokaler Kontrast 1:1 wie GLSL; Entrauschen neu als Starlet-Wavelet mit Garrote und kantengefuehrter Chroma-Schwelle, drei Regler; Detail-Cache und Entrauschen-Cache als Vorpaesse; Panel „Detail“) Umsetzung fertig 2026-12-05, gemergt 2026-12-11 (#83); Goldens 76 auf anv/lavapipe/radv/DX12-WARP, testbox-Gates gruen (`detail_p95` Marge ~0,45 ms zur 9,6 ms-Grenze), offen bei Manuel: Handabnahme (Plan Task 13). N4 Geometrie und Masken (Crop, Begradigen/Auto, Linse/TCA/Vignette mit Profil-Automatik, 4+4 Masken mit Overlays, Masken-Wirkungs-Textur) Umsetzung fertig 2026-12-03, Branch `feat/desktop-n4`; voller `ci.sh` gruen (inkl. `audit` nach `react-router-dom` 7.18.7 im Branch), testbox-Gates gruen (`edit_p95` Marge zur 8,8 ms-Grenze nur ~0,2-0,5 ms), Reference-Gate gruen; offen bei Manuel: Handabnahme (Plan Task 20 Schritt 3). KI-Masken = eigener Meilenstein nach N9. N3 Editor-UI (`desktop/app/lumen`, `lumen-sidecar`) Umsetzung fertig 2026-12-01, voller `ci.sh` + Reference-Gate gruen; offen bei Manuel: Handabnahme (Plan Task 23 Schritt 3) und F9 im entsperrten eframe-Fenster (bisher nur gesperrte Sitzung). Branch `feat/desktop-n3`. N2 `lumen-raw` + `lumen-gpu` Umsetzung fertig 2026-11-29, testbox-Gate gruen nach F10-Fix (`HslLut`); F8 von Manuel angenommen (Reference-Grenze 1 250 ms), F9 -> N3. N1 `lumen-core` fertig (2026-11-29, Referenzvektoren gruen). N0-Spike fertig (S1 gruen mit offenem Handtest, S2/S4/S5 gruen, S3 gelb: voller Decode Z6III 1,76 s > 1,5 s), Go/No-Go liegt bei Manuel. Branch `feat/desktop-native`.
- **Phase H**: H1 Prozessversion 2, H1b 16-bit-RAW/Half-Float-Textur und H2 Lighttable komplett (H2a Vorschaubilder, H2b Raster/Sterne/Labels/Filter, H2c Lupe/Vergleich/Einzeltasten, H2d Zoom 1:1/Listen-Tasten/„Ohne Label"/Filter in der URL).
- **Phase E komplett**: HSL (E1), Tonkurve (E2), Sharpening + Noise (E3), Face-Detection (E4, opt-in), Auto-Straighten (E5).
- **Phase F1 komplett**: Preset-Marketplace mit Backend (Migration 005, 7 Endpunkte, Auto-Hide), Frontend (Marketplace-Page, Detail-Modal, PresetDialog-Publish-Toggle, Account-Profil + veroeffentlichte Presets).
- **Phase G komplett**: G1 Highlight-Recovery, G2 Local-Contrast/Clarity, G3 TCA-Korrektur (RawTherapee-inspiriert). G4 (Lensfun-DB-Stuetzstellen-Interpolation) bleibt Backlog.
- **Phase D durch**: D1 (EditorToolbar/Banners/OverlayCanvas), D2 (LocalAdjBuffers), D4 (Wireformat camelCase), D6 (Component-Tests).
- **Reviews abgeschlossen**: Security/DSGVO/Code/UI-UX. Critical + High + Medium-Items umgesetzt.
- **Tests**: backend pytest + frontend vitest + Playwright (admin/feedback/onboarding/marketplace/editor/login). Lint + tsc + build im CI.
- **Admin & Feedback (MVP)**: `/admin` mit Users + Feedback-Inbox; Header-Feedback-Dialog mit Honeypot. Realm `admin`-Rolle muss in KC einem User zugewiesen werden, damit der Backend-`current_admin`-Dep durchlaesst.
- **Post-Review-Hardening + C1/C2**: Reviews-Findings (HIGH→LOW) umgesetzt — Rate-Limiting (default 600/min via SlowAPIMiddleware + `sub`-Key), Async-I/O im Threadpool, JIT-Race-Handling, Magic-Byte-Content-Type-Check, `EmailStr`→`str`, JPEG-Pflicht für Public-Previews, CI-E2E-Cron + Coverage. **C1**: Multi-Device-Resume (Migration 008 `image_edits`, `GET`/`PUT /images/:id/edit`, Library-„Im Editor öffnen", debounced Autosave). **C2**: Full-Res-Export (offscreen-Render des Originals, `Canvas.exportFullResCanvas`).

## Offene Backlog-Items (vor public-Launch nochmal pruefen)

Bereits erledigt (frueher hier als offen gelistet — Stand jetzt korrekt):

- **Janitor-Cron** ✓ — `app/janitor.py` + `scripts/janitor.py` raeumen pending Uploads (>15 min) aus DB+S3. Im Prod-Cluster als Cron alle 5 min einplanen (`python -m scripts.janitor`).
- **DELETE /me Keycloak-Account** ✓ — Service-Account-Pfad in `app/keycloak_admin.py` (Client-Credentials-Grant), aktiv sobald `KEYCLOAK_ADMIN_CLIENT_ID/SECRET` gesetzt sind. Best-effort, KC-Ausfall blockiert App-Cleanup nicht.
- **E2E-Test fuer Marketplace** ✓ — `frontend/e2e/marketplace.spec.ts` (empty-state, publish→browse→detail→apply, fork, report).

Genuin offen:

- **G4 Lensfun-DB-Stuetzstellen-Interpolation** — Backlog, kein Launch-Blocker.
- **Pre-Signed-POST mit Content-Length-Range** ✓ (2026-10, siehe Gotchas).
- **Admin-Moderation gemeldeter Presets** ✓ — Tab „Meldungen" in `/admin`.
- **Backup verschluesselt + Offsite** ✓ — `backup.sh` mit gpg + `BACKUP_REMOTE` (Ziel-Host noch einzurichten).

<!-- pindex:start -->
## PindeX – Codebase Navigation

Dieses Projekt ist mit PindeX indexiert.

**PFLICHT-WORKFLOW** – bei jeder Codebase-Aufgabe:
1. **Unbekannte Datei?** → `mcp__pindex__get_file_summary` ZUERST, dann ggf. `get_context`
2. **Symbol suchen?** → `mcp__pindex__search_symbols`
3. **Abhängigkeiten?** → `mcp__pindex__get_dependencies`
4. **Wo wird etwas verwendet?** → `mcp__pindex__find_usages`
5. **Wie hängen A und B zusammen?** → `mcp__pindex__get_call_path`
6. **Projekt-Überblick?** → `mcp__pindex__get_project_overview`

**VERBOTEN** (solange PindeX verfügbar):
- `Read` auf Quellcode-Dateien ohne vorherigen `get_file_summary`-Aufruf
- `Glob`/`Grep` zur Symbol-Suche statt `search_symbols`

**Kontext auslagern:**
- Wichtige Entscheidungen / Muster → `mcp__pindex__save_context` speichern
- Zu Sessionbeginn → `mcp__pindex__search_docs` für gespeicherten Kontext

**Fallback:** Liefert ein PindeX-Tool kein Ergebnis oder einen Fehler → `Read`/`Grep` als Fallback.
<!-- pindex:end -->

### PindeX in Subagents
Subagents (Explore, general-purpose, Workflows) sehen die PindeX-Regeln oben nicht automatisch.
Jeder Subagent-Prompt mit Code-Erkundung MUSS enthalten: "Nutze zuerst `mcp__pindex__get_file_summary`,
`search_symbols`, `find_usages` und `get_context` (per ToolSearch laden). `Read`/`cat`/`sed -n`/`grep`
auf Quellcode nur, wenn PindeX kein Ergebnis liefert."
