# Lumen · light

RAW-Entwickler (Lightroom-Alternative) als native Desktop-App (Rust, `desktop/`). Der Server
(FastAPI + React 19, Keycloak, Postgres, Redis; Selfhost auf IONOS-VPS) betreibt seit N9 nur noch
den Preset-Marketplace und die App-Download-Seite. Web-Editor, Web-Bibliothek, Upload, Garage-S3 und
Feedback sind mit N9 entfernt.

## Stack hochfahren

```bash
# 1. Postgres + Keycloak 26.8 (Ports nur auf 127.0.0.1)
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
# Backend (testcontainers für PG + Keycloak 26.8 — Docker muss laufen)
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
  via Keycloak-JWT (Whitelist `RS256`). Nur noch Marketplace (lesen, herunterladen,
  veroeffentlichen aus der App, zurueckziehen, melden), Konto, Admin und `GET /api/v1/meta`.
  Vorschaubilder liegen in Postgres (`preset_previews`). Rate-Limit via slowapi (`@limiter.limit`).
- **frontend/** — React 19 + Vite 8 + TypeScript strict + noUncheckedIndexedAccess,
  react-oidc-context. Marketplace lesen (YAML-Download), Download-Seite der App, Konto, Admin.
  Kein Editor, keine Bibliothek, kein WebGL mehr (N9).
- **schemas/** — Single Source an der Repo-Wurzel (seit N9): `edit-groups.json`,
  `adjustments.schema.json`, `default-presets.json`, `lensfun-profiles.json` (per `include_str!` in
  `lumen-core`, Backend-Tests lesen sie aus dem Repo), `preset-wire.json` + `fixtures/marketplace/`
  (Wire-Vertrag Server <-> App), `lumen-sidecar.schema.json`, `lumen-plugin.schema.json`.
- **deployment/** — `docker-compose.dev.yml` (PG + KC),
  `docker-compose.prod.yml` (db + redis + keycloak + api + web hinter Caddy-Proxy auf VPS).
- **docs/** — `01-konzept.md` bis `08-risiken-offene-fragen.md`,
  `06-roadmap.md` zeigt Iterationsstand.
- **docs/superpowers/specs/** — pro Iteration eine Spec.
- **docs/superpowers/plans/** — Implementierungs-Pläne.

## Schlüssel-Dateien

| Pfad | Inhalt |
|------|--------|
| `backend/app/auth.py` | JWT-Verify (PyJWT, RS256-Whitelist), JIT-User-Provisioning (legt seit N9 keine Presets mehr an). `current_admin`-Dep prueft Realm-Role `admin`. |
| `backend/app/schemas.py` | Adjustments, Mask-Discriminated-Union (`MAX_LINEAR_MASKS=4`, `MAX_RADIAL_MASKS=4`), `extra="forbid"`. `CAMEL_BASE_CONFIG`/`CAMEL_OUT_CONFIG` mit `serialize_by_alias=True` → Wire-Keys camelCase, Eingang akzeptiert beide via `populate_by_name=True`. |
| `backend/app/rate_limit.py` | slowapi-Limiter (SHA-256-Token-Hash-Key, IP-Fallback). `LUMEN_RATELIMIT_STORAGE` ueber env auf Redis-URI fuer Multi-Worker-Setups |
| `backend/alembic/versions/` | 001_initial → 002_keycloak → 003_images → 004_preset_masks → 005_marketplace → 006_preset_reports_set_null → 007_admin_feedback → 008_image_edits (C1: `image_edits`-Tabelle, Edit-State pro Bild als JSONB) → 009_preset_geometry (nullable `geometry` JSONB auf `presets`) → 010_purges_tombstones (`storage_purges`: Janitor-Retry fehlgeschlagener S3-Prefix-Purges aus DELETE /me; `account_tombstones`: SHA-256(sub)+deleted_at gegen JIT-Wiederbelebung) → 011_review_2026_11 (`presets.preview_key`, `preset_applies` fuer Apply-Dedupe pro User/Tag, `storage_purges.not_before`) → 012_review_2026_11_r2 (`keycloak_deletions`-Retry-Tabelle, `users.publish_blocked_until`, Index `preset_applies(preset_id)`) → 013_h2a_thumbnails (`images.thumb_key`/`images.preview_key`, nullable) → 014_h2b_ratings (`images.rating` 0..5, `images.color_label` red/yellow/green/blue/purple\|NULL, `images.flag` none/pick/reject, Index `(user_id, rating)`) → 015_edit_revisions (`image_edits.revision`) → 016_review_2026_11_r3 (`users.email` ohne Unique = nur Spiegel; `users.publish_block_floor` = Sperr-Untergrenze nach Loeschen eines auto-versteckten Presets) → 017_desktop_split (N9, nicht umkehrbar: Bild-/Edit-/Feedback-Tabellen weg, alle Presets geloescht, `presets.status` public/hidden/withdrawn + `body` JSONB + `schema_version`, `preset_previews`, `preset_downloads`) |
| `schemas/edit-groups.json` | Single Source fuer das Gruppen->Feld-Mapping (8 Gruppen: tone/color/hsl/curve/detail/masks/crop/lens). `lumen-core` bettet sie ein; das Backend fuehrt nur die Konstante `KNOWN_GROUP_KEYS` (`app/schemas.py`, Test haelt Gleichstand), Image braucht die Datei nicht. |
| `schemas/preset-wire.json` + `schemas/fixtures/marketplace/` | Wire-Vertrag Marketplace (`presetSchemaVersion`, `apiVersion`, Beispielantworten). pytest prueft Server-Antworten dagegen, Rust deserialisiert sie. |
| `backend/app/previews.py` + `image_decode.py` | Preset-Vorschau: JPEG aus der App, Neu-Kodieren nur im Subprozess (max 1600 px, ohne Metadaten), Ergebnis in `preset_previews` |
| `frontend/src/marketplace/` | `profileYaml.ts` (YAML `lumenProfile: 1` schreiben, Test gegen Desktop-Vektor `profile_yaml.json`), `downloadYaml.ts`, `genre.ts`, `previewUrl.ts` |
| `frontend/src/pages/Download.tsx` + `src/download/releases.ts` | Download-Seite der App (`/downloads/releases.json`, Format bindend fuer N10) |
| `backend/app/routers/admin.py` | Admin-Endpoints (Users-Liste/Disable, Stats, gemeldete Presets). Gating via `current_admin` Dep |
| `frontend/src/auth/useIsAdmin.ts` | Decodet `auth.user.access_token` (KC schreibt `realm_access`/`resource_access` nur dort, nicht ins ID-Token); ID-Token-Profile als Fallback. `RequireAdmin` schuetzt `/admin`. |
| `frontend/src/pages/Admin.tsx` | Tabs Users + Meldungen, Stats-Strip oben |
| `frontend/e2e/{auth,keycloak,api}-helper.ts` | E2E-Helpers: `loginAsNewUser`, `assignAdminRole`, `apiTokenFor` (ROPC), `seedPublishedPreset`. **Auth-Tests brauchen `await context.clearCookies()` in `beforeEach`** — KC-Session leakt sonst zwischen Tests. Realm-Roles VOR erstem Login zuweisen (Token-Roles-Liste ist fix bis Cookie-Clear + Re-Login). |
| `backend/app/routers/marketplace.py` | N9: Liste, Detail, `preview.jpg`, `download` (Zaehler je Tages-Client-Hash), Veroeffentlichen (App), Melden, Zurueckziehen; Auto-Hide bei 3 Reports, Cursor-Validation MAX_CURSOR_OFFSET=10000 |
| `infra/keycloak/lumen-realm.json` | Dev-Realm: ROPC + verifyEmail off (Tests). Prod nutzt `lumen-realm.prod.json` (gehaertet) |
| `infra/caddy/lumen.caddyfile` | Prod-Snippet: CSP, HSTS-preload, Permissions-Policy, /docs Block |
| `frontend/src/pages/Marketplace.tsx` | Public-Preset-Browser mit Filter/Sort/Pagination + Detail-Modal, YAML-Download |
| `desktop/crates/lumen-catalog/src/` | N6-Katalog: `db.rs` (Oeffnen, Sperre, Migration, Sicherung), `catalog.rs` (Handle, `poll`), `writer.rs`/`reader.rs` (Threads), `query.rs` (Abfragen = Web-API-Semantik), `import.rs`/`walk.rs`/`jobs.rs` (Referenz-Import, Job-Pool), `card.rs`/`card_import.rs` (Karte, Kamera-Import), `volumes.rs` (online/offline), `watch.rs`/`reconcile.rs`, `sidecar_sync.rs`/`own_writes.rs`/`pending.rs`, `xmp.rs`, `thumbs.rs` (`thumbs.sqlite`) |
| `desktop/app/lumen/src/catalog_bridge.rs` + `catalog_bridge/` | `CatalogPort` (App ↔ Katalog, Fake in `tests/common/fake_catalog.rs`), `RowCache`, Textur-LRU, `lumen-thumb-io` |
| `desktop/app/lumen/src/library/` | N6-Bibliothek: Raster/Liste (virtualisiert, Roving-Fokus, Scroll-Anker), Kachel-Widgets, Filter-/Quellen-/Stapel-/Jobleiste, Kamera-Import-Dialog, Entfernen |
| `desktop/tools/bench/src/catalog.rs` | `lumen-bench catalog` (G1–G10), Gate-Grenzen in `gate.rs` |
| `desktop/crates/lumen-core/src/library/{loupe,compare}.rs` | N7: `LoupeState` (Blaettern, Listenaenderung, Auto-Weiter, Ansagen), `compare_pair` |
| `desktop/crates/lumen-core/src/editor/{view_window,defaults}.rs` | N7: Zoom-Kachelplan `zoom_tile_plan` (Deckel 12/6 MP), `default_edit_state`/`batch_base_without_edit(is_raw, …)` |
| `desktop/crates/lumen-core/src/{presets,batch}.rs` | N7: Default-Presets aus `schemas/default-presets.json`, `PresetBody`, Namensregeln; `batch_states` (Merge, Validierung ohne Klemmen) |
| `desktop/crates/lumen-gpu/src/{sharpness,sharpness_overlay,half}.rs` + `shaders/sharpness_overlay.wgsl` | N7: Schaerfemessung (CPU, lineares Y), Overlay-Pass `sharpness-overlay`, F16C-Upload unorm16 -> Half |
| `desktop/crates/lumen-catalog/src/{presets,batch,edits}.rs` + `migrations/002_presets.sql` | N7: Presets/Seeding/Tombstones, Batch-Transaktion + Rueckgaengig, Edits mit Revision |
| `desktop/app/lumen/src/loupe/` | N7: Lupe (`app.rs` Verdrahtung, `open.rs` Thread `lumen-loupe-open`, `prep.rs` `lumen-loupe-prep`/`-sharp`, `prefetch.rs`, `zoom.rs`, `sharpness.rs`, `ui.rs`), Vergleich (`compare.rs`, `compare_app.rs`) |
| `desktop/app/lumen/src/ui/{preset_dialog,step_checkboxes,batch_apply,suggestion,library_compare}.rs` + `src/app/batch.rs` | N7: Preset-Dialog, Schritt-Checkboxen, Batch-Dialog/Toast, Smart-Suggestion, Vergleichsansicht |
| `desktop/tools/bench/src/{loupe,catalog_batch}.rs` + `desktop/app/lumen/src/diag_loupe.rs` | N7: Lupen-Gates, `catalog-batch`-Gate, `LUMEN_DIAG=loupe` |
| `desktop/crates/lumen-catalog/migrations/` | Katalog-Migrationen (Desktop, `KNOWN_VERSION` 4): `001_init.sql` (N6) → `002_presets.sql` (N7) → `003_marketplace.sql` (N9) → `004_sharpness.sql` (N11: `images.sharp_*`, Urteil des Schaerfe-Checks) |
| `desktop/crates/lumen-sidecar/src/app_dirs.rs` + `desktop/app/lumen/src/storage.rs` | N11: `StorageRoots`/`resolve_roots` (Env > `[storage] dir` > Plattform), `start_mode` (`MustExist`/`AwaitFolder`), `FolderPurpose`, Ablehnungstexte |
| `desktop/crates/lumen-catalog/src/lumen_dir.rs` | N11: Zielpruefung des Lumen-Ordners (`check_target`, `check_move_target`) und Verschieben (`plan_move`, `copy_and_verify`, `finish_move`, `discard_move`, `delete_moved_parts_except`) |
| `desktop/app/lumen/src/{sharp_batch.rs,app/sharp.rs,ui/sharp_dialog.rs,library/sharpness_mark.rs}` + `desktop/crates/lumen-gpu/src/sharpness.rs` | N11: Schaerfe-Lauf `lumen-sharp-batch`, Rueckfrage, Rahmen/Symbol; `judge_file`, `verdict_stats`, `SHARP_MIN_BLOCKS` |
| `desktop/packaging/windows/lumen.nsi` + `desktop/scripts/nsis-test.sh` + `desktop/.win-test-install/oem/install.bat` | N10/N11: NSIS-Setup mit Installationsart, Regeln + Probe-Kompilat, VM-Installationstest |

## Desktop (Phase N)

Native App in `desktop/` (Cargo-Workspace, Rust 1.100.0 via `rust-toolchain.toml`, Versionen `=x.y.z`
gepinnt). Crates: `libraw-sys` (LibRaw 0.22.3 statisch, LGPL-2.1 oder CDDL), `lumen-raw` (Decode in Stufen,
`box_downscale`), `lumen-gpu` (wgpu 30, WGSL-Port aus `shaders.ts`), `lumen-core` (reine Editor- und
Bibliothekslogik, portiert aus dem frueheren Web-Code, kein I/O, kein GPU), `lumen-sidecar` (`.lumen`-Format,
atomares Schreiben, Ausweichordner, `app_dirs`), `lumen-catalog` (N6: SQLite-Katalog, Import, Kamera-Import,
Watcher, XMP, Vorschaubild-Cache; nie an `lumen-gpu`/egui), `lumen-export` (N8), `lumen-net` (N9: Marketplace-Client,
Login, Netz-Thread), `tools/bench` (`lumen-bench`, N6 zusaetzlich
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
  `--exclude tests-fixtures/raw-samples`** (und `--exclude desktop/.win-test/share`, seit N10
  `--exclude desktop/.win-test-install/share --exclude /dist`), sonst ersetzt
  `--delete` den Symlink durch die lokale Kopie. Ausserdem `--exclude .pindex --exclude .mcp.json
  --exclude .claude/settings.local.json`, sonst loescht `--delete` den pindex-Index von testbox.
  `~/work/lumen/tests-fixtures/raw-samples` auf testbox ist ein echtes Verzeichnis mit fremden Dateien
  (nicht loeschen) — fuer Laeufe `~/work/lumen-n9` nehmen (dort Symlink; N9–N11, aeltere Ordner `lumen-n3`/`-n6`).
  Nach rsync die geaenderten Dateien `touch`en: rsync behaelt mtimes, cargo baute sonst alte Objekte weiter (N11).
  Nie zwei Agenten zugleich im selben testbox-Ordner Code aendern und `make ci` laufen lassen: rsync/Testaenderungen
  des einen landen im Lauf des anderen (N11, falsches Rot moeglich).
  **`mm-zweit` rsynct selbst** (`--delete`, ohne `tests-fixtures/raw-samples`-Exclude) nach `~/work/<basename>`:
  danach ist der Korpus-Symlink dort ein toter Link auf den CachyTop-Pfad -> nie waehrend eines Laufs im
  selben Ordner starten, danach `ln -sfn /srv/tbdata/archive/work/lumen-raw-samples
  ~/work/<P>/tests-fixtures/raw-samples`. Aus einem Git-Worktree kann Mammouth kein `git diff` (`.git`
  zeigt auf CachyTop): Diff als ungetrackte Datei mitgeben und `mm-zweit ask` nutzen.
- **`lumen-core` (N1)**: ein Modul pro frueherem TS-Modul. **Seit N9 ist der Rust-Code die Wahrheit**: das
  TS-Orakel (`frontend/src/editor`, `frontend/scripts/vectors`, `pnpm vectors`) ist mit dem Web-Editor entfernt,
  die Referenzvektoren `desktop/crates/lumen-core/tests/fixtures/<modul>.json` sind eingefroren (nicht neu
  schreiben, nicht loeschen); neue Logik bekommt Rust-Tests statt Vektoren. Je Modul ein Rust-Test
  `tests/<modul>.rs`, `NaN`/`Infinity`/`-0` als Strings (`common::num`). Fixture-Budget 2 MiB als Test
  (`tests/fixture_budget.rs`, bleibt). JS-Zahlensemantik nur ueber `lumen_core::js` (`max`/`min`/`round`/
  `to_fixed`/`fmt_number`), nie `f64::max`. `profile_yaml.rust-out.json` per `LUMEN_BLESS=1 cargo test -p
  lumen-core --test profile_yaml`. Datenquellen per `include_str!` aus `schemas/` an der Repo-Wurzel:
  `edit-groups.json`, `adjustments.schema.json` (Schema-Sync-Test), `default-presets.json`,
  `lensfun-profiles.json`. Plan + Rulings:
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
  optional mit Default in lumen-core und Backend-Schema/Pydantic. `AdjustmentKey::ALL`/
  `ADJUSTMENTS` bleiben die 14 frueheren Web-Regler, `AdjustmentKey::DESKTOP` (2) / `EVERY` (16).
  Fehlendes Feld = Standard in `apply_adjustments`.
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
  `BLOB(32)`, `pending_deletes` = nach Rueckgaengig zu loeschende Batch-`.lumen`). Defaults aus `schemas/default-presets.json` (`include_str!` in `lumen_core::presets`,
  `default_presets() -> &'static DefaultPresets { version, presets }`, Ruling 14; der Server legt seit N9 keine
  Default-Presets mehr an, die Datei ist nur noch Desktop-Quelle). Seeding im Writer beim Oeffnen nur fuer neue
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
  Revision (`upsert_edit` -> `EditStored`/`EditConflict`; Katalog gewinnt, eigener Stand als Undo-Schritt). Die
  Batch-Vektoren `lumen-catalog/tests/fixtures/batch_vectors.json` stammen aus dem frueheren Server-Endpoint
  (mit N9 entfernt) und sind eingefroren.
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
- **Marketplace in der App (N9)**: Crate `lumen-net` (ohne egui/GPU/Katalog): Wire-Typen (`wire.rs`, camelCase, Fixtures
  `schemas/fixtures/marketplace/`), `ServerUrl` (nur `https://`, ausser `127.0.0.1`/`localhost`), Client `ureq` 3 mit rustls
  (Provider ring, ohne Post-Quanten-Schluesseltausch) und `rustls-platform-verifier` = **Wurzeln aus dem Betriebssystem**
  (Windows CryptoAPI; Linux System-Zertifikate ueber rustls-native-certs; gesetztes `SSL_CERT_FILE`/`SSL_CERT_DIR` ersetzt
  den System-Speicher ganz, dann gelten nur diese Zertifikate; keine eingebauten webpki-roots), Zeitlimits Verbinden 10 s / gesamt 30 s (Veroeffentlichen 120 s, `PUBLISH_TIMEOUT`), keine Weiterleitungen. **Threads**:
  `lumen-net` (einziger Netz-Thread, erst beim ersten Auftrag gestartet: `net_bridge::LazyNet`, kein Netz beim Start oder
  im Hintergrund), Kurzlaeufer `lumen-net-login` (Loopback-Empfaenger) und `lumen-net-browser`; App `lumen-mkt-img`
  (JPEG-Dekodieren der Marketplace-Vorschauen, Texturbudget 48 MiB, Ruling R11). Server-URL `settings.toml` `[net] server`
  (Standard `https://lumen.mr-development.de`), Env `LUMEN_SERVER_URL`. Konto-Aufrufe unter **`/api/v1/auth/me/*`**
  (Profil/Handle, eigene Presets), Marketplace unter `/api/v1/marketplace/*`, `GET /api/v1/meta` (`minClientVersion`
  wird beim Lesen geprueft, beim Veroeffentlichen nicht, Ruling R17).
  **Login**: PKCE S256 im System-Browser, Client `lumen-desktop`, Scope `openid offline_access`, Redirect exakt
  `http://127.0.0.1:<ephemerer Port>/callback` (Realm `redirectUris ["http://127.0.0.1/callback"]`, KC ignoriert den Port),
  Abbruch nach 5 min. **Keycloak muss unter `/auth` am selben Ursprung wie die API laufen** (Discovery
  `<server>/auth/realms/lumen/.well-known/...`, Token-/Widerrufs-Endpunkt muessen denselben Ursprung haben): Prod-nginx tut das;
  `deployment/docker-compose.dev.yml` (KC auf :18080 ohne `/auth`) taugt fuer den App-Login nicht, dafuer
  `deployment/docker-compose.e2e.yml`. Refresh-Token im OS-Schluesselbund (`keyring`, Dienst `lumen`, Eintrag je Server;
  Linux Secret Service ueber **libdbus**: `libdbus-1.so.3` ist Laufzeit-Abhaengigkeit des Linux-Pakets; Windows
  Credential Manager), ohne Schluesselbund nur im Speicher mit Hinweis „Anmeldung wird nicht gespeichert.“
  (`account-not-persistent`). Nie Token in Logs/`settings.toml`/Katalog: die App darf keinen Logger installieren, der
  `ureq`/`ureq_proto`/`rustls` unter WARN durchlaesst. Konto-Merkmal = hex SHA-256(Ursprung + Profil-ID).
  **UI**: Bereich Marketplace (`View::Marketplace`, `builtin.view.marketplace`, Liste/Detail/Herunterladen/Melden, eigene
  Presets mit Zurueckziehen), Befehle `builtin.account.login`/`logout`; bereichsinterne Aktionen ohne Taste laufen als
  `MktAction` ausserhalb des CommandBus (Ruling R12). Test-IDs `marketplace-*`, `account-*`, `preset-publish-*`,
  `marketplace-card-{id}`, `my-published-withdraw-{id}` (`ui/ids.rs`). **Veroeffentlichen** nur aus dem Preset-Dialog im
  Editor: Vorschaubild = offenes Editor-Bild mit Basis ohne Edit + Preset, gerendert auf `lumen-export`
  (`lumen_export::encode_preview_under`, Stufen 1600/85..1280/75 unter 1 MiB minus Preset-JSON, ohne EXIF), danach
  ggf. Handle, dann Multipart-POST; Erfolg merkt Server-ID/Datum/Konto am Preset (`set_preset_remote`). Abbrechen bis
  zum Senden; ein ungesendeter Auftrag wird bei jedem Schliessen verworfen. `preset-update-private` entfiel.
  **Katalog-Migration `003_marketplace.sql`** (`KNOWN_VERSION` 3): `presets.author`, `remote_published_at`,
  `downloaded_at`, `remote_account`, Unique `presets_remote_marketplace (remote_id) WHERE origin = 'marketplace'`;
  003 wurde vor der Veroeffentlichung in place geaendert (R16): Dev-Kataloge mit `user_version` 3 von vor `11ced26`
  loeschen. Neue `Catalog`-API `add_marketplace_preset` -> `MarketplacePresetAdded`, `set_preset_remote` -> `PresetChanged`.
  **Ende-zu-Ende**: `desktop/scripts/n9-e2e.sh` (Postgres, Keycloak unter `/auth`, nginx als Ursprung `127.0.0.1:18480`,
  alle Container `network_mode: host`, Backend aus `backend/.venv` auf 18482) + `lumen-net`-Test
  `--ignored e2e_echter_stack` (Login ueber das echte KC-Formular, Handle, Veroeffentlichen, eigene Presets, anonym
  Liste/Vorschau/Download, Zurueckziehen, Abmelden), ~20 s auf b550 warm, ~80 s auf testbox kalt, Gate `e2e` in
  `ci.sh`; `flock` auf `/tmp/lumen-n9-e2e.lock` (feste Ports/Projektname, zweiter Lauf wartet). **Testrechner b550** (`ssh b550`,
  `~/work/lumen-n9`, RTX 3080 NVIDIA, kein tb-run, kein sudo, Manuels Desktop: nichts laufen lassen): Entwicklungslaeufe
  und E2E; NVIDIA stuerzt beim Vulkan-Teardown nach bestandenen Tests ab (R14: Binary gruen, wenn alle Tests ok);
  Windows-VM, Gates und voller `ci.sh` bleiben auf testbox. Plan + Ledger `docs/superpowers/plans/2026-12-18-n9-marketplace.md`,
  `...-n9-ledger.md`, Spec `docs/superpowers/specs/2026-12-18-n9-marketplace-net-design.md`.
- **Paketierung (N10)**: `desktop/scripts/release.sh build [--skip-windows]` (testbox, tb-run, `LUMEN_LIBOMP_DIR`
  gesetzt) baut aus einem sauberen Commit auf `origin/main` (`RELEASE_ALLOW_BRANCH=1` baut trotzdem und schreibt
  `PARTIAL`, das `publish` ablehnt) nach `dist/release-<v>/`: `Lumen-<v>-x86_64.AppImage`, `lumen_<v>_amd64.deb`,
  `Lumen-<v>-setup.exe`, `releases.json` (geprueft von `frontend/scripts/check-releases.mjs` mit dem Parser der
  Download-Seite), `SHA256SUMS`, `PKGBUILD` (`lumen-bin`, aus `desktop/packaging/aur/PKGBUILD.in`), `COMMIT`.
  `release.sh publish <v>` nur mit Manuels Go je Version (Tag `v<v>` + Push, Pakete per `.part` und `mv -n`, nie
  ueberschreiben, `releases.json` zuletzt per `mv -f`, danach Abruf ueber `/downloads/`). Einzige Versionsquelle
  `version` in `desktop/app/lumen/Cargo.toml`. **Linux** (`release-linux.sh`): Container `ubuntu:22.04` (Digest in
  `desktop/packaging/linux/Dockerfile`, Image `lumen-release-linux:1.100.0`), Cargo-Ziel im Docker-Volume
  **`lumen-release-target`** (bleibt, nicht loeschen), glibc-Grenze 2.35 (Abbruch bei `GLIBC_2.36`+), `.deb` ohne
  Maintainer-Skripte, `Depends` = `dpkg-shlibdeps` + `libvulkan1` + `libxkbcommon0` (dlopen), AppImage mit gepinnter
  Typ-2-Laufzeit, buendelt nur `libgomp.so.1`. Pakete entstehen im Container unter `/work/pkg` und kommen erst nach
  allen Pruefungen per `mv -n` nach draussen. **Windows** (`release-windows.sh <out> [--vm-share <dir>]`):
  `cargo xwin` mit CFG nach `~/work/lumen-release-target-win`, NSIS `desktop/packaging/windows/lumen.nsi` (pro
  Benutzer, `%LOCALAPPDATA%\Programs\Lumen`, HKCU-Uninstall, Laufpruefung per Schreib-Oeffnen der exe, Uninstall
  fasst `%LOCALAPPDATA%\Lumen` nie an). **CRT-Ruling**: VC-Laufzeit app-lokal (`vcruntime140.dll`,
  `vcruntime140_1.dll`, `msvcp140.dll` aus conda `vc14_runtime` 14.52, SHA-256 gepinnt, Cache
  `~/work/lumen-release-cache`), nicht `+crt-static`: **crt-static + control-flow-guard stuerzt unter cargo-xwin
  mit `0xC0000409` ab** (ntdll Fail-Fast, auch Hallo-Welt). Gemeinsame Funktionen (`release_version`,
  `write_desktop_entry`, `write_licenses` mit `cargo about` 0.9.3, `win_*`) in `release-common.sh`; Tests
  `release-common-test.sh`, `release-test.sh` (Gate `ops`). Icons `desktop/packaging/icons/` (`make-icons.sh`,
  eingecheckt), Fenster-Icon + Windows-Ressource (`winresource`). **Installationstests**: Linux
  `desktop/scripts/n10-install-test.sh deb|appimage <datei-oder-url>` bzw. `pkgbuild <PKGBUILD> [lokales .deb]`
  (`N10_RAW_DIR=<Korpus>` = voller Katalog-Selbsttest, sonst nur `katalog_anlegen`; `N10_MAKEPKG_INSTALL=0` = nur
  `makepkg -f`); Windows Setup + `VERSION.txt` nach `desktop/.win-test-install/share/` (`release-windows.sh
  --vm-share`), dann `tb-win run lumen-n10-install ~/work/<P>/desktop/.win-test-install --until install-result.txt
  --timeout 30`. App-Seite N10: Onboarding-Dialog beim ersten Start (`[onboarding] done`, `builtin.help.onboarding`,
  nie in Diagnose/Selbsttest/Bench), Update-Hinweis Opt-in (`[update] check`, hoechstens alle 24 h, fruehestens 10 s
  nach Start, `GET <server>/downloads/releases.json`, Rust-Parser `lumen_net::releases` gegen
  `schemas/fixtures/releases/`), `builtin.help.check_update`. Plan + Ledger
  `docs/superpowers/plans/2026-12-20-n10-packaging.md`, `...-n10-ledger.md`, Spec
  `docs/superpowers/specs/2026-12-19-n10-packaging-design.md` (Nachtrag „Umsetzung“).
- **Workflow (N11)**: **Lumen-Ordner** = `data_dir` (`catalog.sqlite`, `catalog.lock`, `backups/`, `sidecars/`) +
  `cache_dir` = `<dir>/cache`; nicht darin `settings.toml`/Schluesselbund. Eine Aufloesung beim Start:
  `lumen_sidecar::app_dirs::storage_roots(setting) -> StorageRoots { data_dir, cache_dir, data_source, cache_source }`
  (je Wurzel Env > `settings.toml` `[storage] dir` (absolut) > Plattform, `RootSource`), danach
  `storage::start_mode(roots, eligible)`: Einstellung -> `OpenMode::MustExist` (fehlt der Ordner = Seite „Lumen-Ordner
  nicht erreichbar“ `catalog-missing` mit Erneut versuchen/Anderen Ordner/Beenden, **nichts wird angelegt**), Env ->
  `CreateIfMissing` (ausser Cache aus Einstellung auf fehlendem Ordner), Plattform ohne Katalog beim echten ersten Start
  -> `AwaitFolder` (Onboarding-Seite „Lumen-Ordner“ zuerst, Esc/Ueberspringen = Standardort). `data_dir` geht an
  IoWorker/Export erst nach `Opened`, wenn MustExist/AwaitFolder (Pre-Flight F1). `Catalog::open_with_mode`,
  `CatalogOpener`/`FakeCatalogOpener`, `AppDeps.volumes` (Fake-Volumes in Tests, nie `LUMEN_CARD_ROOTS`).
  Pruefung `lumen_catalog::lumen_dir::check_target`/`check_move_target` (InsideCurrent auch im Cache, Karte, Netz,
  nicht leer, fremder/neuerer Katalog, Schreibprobe `.lumen-probe-*`; Kurzlaeufer `lumen-dir-check`). **Verschieben**
  `builtin.file.move_lumen_folder` (aus bei Env-Wurzeln, ohne Katalog, unter Lupe): `work_in_flight()` vor dem Dialog und
  vor dem Kopieren, Platz = Groesse + 10 %, Thread `lumen-dir-move` (`plan_move`/`copy_and_verify` SHA-256 + erneutes
  Lesen + `integrity_check`/`finish_move`, Temp `.lumen-move-tmp`, Abbruch/Fehler -> `discard_move` + alter Katalog
  `MustExist`), dann `[storage] dir`/`moved_from`/`moved_from_cache` + Neustart (`LUMEN_RESTART_VIEW=library`, ohne
  `LUMEN_RESTARTS`); Hinweis „Alte Daten löschen“ auf `lumen-dir-clean` (`delete_moved_parts_except`, schont aktuelle
  Wurzeln). **Lupe/Vergleich** sind Bereiche (`CentralPanel`, AccessKit `Region`, kein Modal) unter `lumen-menu`/
  `lumen-view-tabs`; unter Lupe/Vergleich gilt die Positivliste `commands::MENU_UNDER_OVERLAY` (11 Befehle), Reiter
  Editor = Lupenbild (`loupe_edit`), Bibliothek/Marketplace schliessen per `LoupeReq::LeaveFor`. **Schaerfe pruefen**
  (`builtin.library.sharpness_check`, Thread `lumen-sharp-batch`, Port `SharpBatchPort`/`FakeSharp`): Kandidaten ueber
  `Catalog::sharpness_candidates`, Rueckfrage mit Dauer (`SHARP_EST_MS_PER_IMAGE` 1 500), ein Bild zugleich,
  `lumen_gpu::sharpness::judge_file` (open_read, voller Decode, `estimate_noise`, `measure_with_threads` 1600 px, trim),
  Thread-Deckel `background_workers()` (1 bei Interaktion), Pause bei Lupe/Vergleich/Export, Fehler zaehlen,
  `Catalog::set_sharpness` (nur `sharp_*`, nie XMP/Meta). Urteil `SharpnessVerdict` = groesster 4-Nachbar-Cluster
  von Bloecken >= `HEAT_HI` (5,0) >= `SHARP_MIN_BLOCKS` (4, **vorlaeufig**, nur Korpus kalibriert), sonst unscharf,
  ohne Struktur `unknown`; **Migration `004_sharpness.sql`** (`KNOWN_VERSION` 4, `images.sharp_verdict/_version/_size/
  _mtime_ns/_sha256/_at`), gueltig nur bei `SHARPNESS_VERDICT_VERSION` und gleichem Inhalts-Hash (beide da) bzw.
  Groesse+mtime (`sharp_valid_sql` = `sharpness_state`, Pre-Flight F12). Regel geaendert = Version erhoehen. Filter
  `[library.filter] sharpness` alle/scharf/unscharf/ungeprueft, Rahmen (2 x 2 px innen, ueber dem Label-Balken) +
  Haken/Kreuz `tile-{id}-sharpness`, Liste nur Symbol. Kalibrieren: `lumen-bench sharpness-calib ORDNER [--labels TSV]`
  (Schwelle `HEAT_LO..=HEAT_HI` x `min_blocks` 1..=32), Bericht `lumen-bench sharp-batch DATEI --runs 5` (in `ci.sh`,
  `BERICHT sharp_batch_ms_p50/p95 vmhwm_mb`, Ziel < 850 MB). **Installer**: eigene nsDialogs-Seite Installationsart
  (MultiUser.nsh geht nicht mit `RequestExecutionLevel user`), „Für alle“ = `$PROGRAMFILES64\Lumen` + HKLM
  (`SetRegView 64`, `SHCTX`), UAC per `ExecShellWait runas` auf sich selbst `/AllUsers /S [/Desktop] /D=`, „Lumen
  starten“ ueber explorer.exe; Schalter `/S` (behaelt Art der einzigen Installation, sonst nur fuer mich), `/AllUsers`,
  `/CurrentUser`, `/Desktop`, `/D=`; **Exit 0 ok, 2 Lumen laeuft, 3 andere Art nicht entfernt/nicht entfernbar, 4
  Adminrechte fehlen bei `/S`**; Artwechsel entfernt erst im Abschnitt Install, Exit-Code + Schluessel geprueft.
  Regeln `desktop/scripts/nsis-test.sh` (Gate `ops`, Probe-Kompilat `makensis -WX`). VM-Test
  `.win-test-install/oem/install.bat` Schritte 0 und 10–17 (`tb-win run lumen-n11-install … --timeout 40`); die golden-
  Platte hat UAC aus (`EnableLUA=0`), UAC nur von Hand. **`.bat`/`.cmd` unter `desktop/` nur CRLF** (`.gitattributes`,
  `win_check_crlf` in `build-windows.sh`/`release-windows.sh`/`release-test.sh`): mit LF springt `cmd.exe` Marken
  still nicht an. Plan + Ledger `docs/superpowers/plans/2026-12-20-n11-workflow.md`, `...-n11-ledger.md`, Spec
  `docs/superpowers/specs/2026-12-20-n11-workflow-design.md` (Nachtrag „Umsetzung“).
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
- **Goldens** = Look-Referenz aus dem frueheren WebGL-Renderer, seit N9 eingefroren (Generator `frontend/golden/`
  mit dem Web-Editor entfernt; nicht neu schreiben): `tests-fixtures/goldens/<fixture>/{source.rgb16,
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
- **Windows-Check**: Tests, die Pfade in `settings.toml` schreiben, muessen sie TOML-maskieren (`\` -> `\\`, Helfer
  `tests/common::toml_pfad`), sonst scheitern sie nur in der VM.
  rsync, dann auf testbox `LUMEN_LIBOMP_DIR=... desktop/scripts/build-windows.sh`
  (cargo-xwin, clang-cl; baut Testbinaries von lumen-raw, lumen-gpu, lumen-core, lumen-sidecar, App `lumen`
  + `lumen-bench` + `lumen.exe` (Selbsttest im echten Fenster, `oem/selftest.ps1`), kopiert
  ganzen Korpus laut Manifest, Goldens, lumen-core-Beilagen, insta-Snapshots nach `share/repo/`), dann
  `ssh testbox "tb-win run lumen ~/work/lumen/desktop/.win-test --until install-result.txt --timeout 100"`
  (N4: 84 Testbinaries, kittests auf WARP ~10 min; mit 30 min kam kein Ergebnis; N5: 91 Testbinaries,
  ~48 min gesamt, `install.bat` schreibt Zeiten je Binary nach `share/progress.log`; N6: 135 Testbinaries,
  `lumen-catalog`-Tests dynamisch aus `crates/lumen-catalog/tests/*.rs`, Katalog-Selbsttest mit
  `subst K: C:\lumen-card` als Karte und 10 000 Dateien in `C:\lumen-watch` fuer `watcher_start_ms`; N9: 185 Testbinaries inkl. `lumen-net`, VM ~80 min -> `--timeout 100`; N11: 196, ~67 min). `build-windows.sh`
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
  Target `x86_64-pc-windows-msvc`, N10: `nsis`, `desktop-file-utils`, `librsvg2-bin`, `python3-pil`, `cargo-about`
  0.9.3 (`--features cli`), User in `render`/`video` (sonst faellt wgpu still auf lavapipe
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

- **Entfernt in N9** (Gotchas dazu gestrichen): Web-Editor (WebGL/GLSL, Store, Canvas, Masken-Overlays,
  libraw-wasm, Face-Detection/Mediapipe, Histogramm, Autosave, Edit-Revisionen), Web-Bibliothek (H2 Lighttable,
  Einzeltasten, Filter-URL), Upload/Pre-Signed-POST/Garage-S3 und Kontingente fuer Bilder, Batch-Apply/Fork,
  JIT-Default-Presets, Onboarding-Tour, Feedback. Wissen dazu steht in den Specs/Plaenen der Phasen C–H und im
  Git-Verlauf; die Desktop-Gegenstuecke stehen im Abschnitt „Desktop“.
- **Prozessversion (H1)**: `adjustments.processVersion` 1|2|null, kein Slider.
  Lightroom-Semantik: Edit-State ohne Version = 1; Presets ohne Version bleiben `null` und lassen
  beim Anwenden die Version des Bildes unangetastet. PV1-Block ist per Snapshot eingefroren
  (`lumen-gpu/tests/snapshots/`).
- **`schemas/` an der Repo-Wurzel ist Single Source** (seit N9) fuer Gruppen, Adjustments-Schema,
  Default-Presets, Lensfun-Profile und den Marketplace-Wire-Vertrag. Weder Backend- noch Web-Image brauchen
  diese Dateien zur Laufzeit (Backend fuehrt nur Konstanten mit Sync-Test); der Web-Build kopiert nur
  `frontend/`, die Root-`.dockerignore` schliesst `backend`, `infra`, `schemas` aus. Neue Laufzeit-Abhaengigkeit
  auf `schemas/` = Dockerfile und Build-Context bewusst anpassen.
- **`pnpm exec` braucht `cwd=frontend/`**: aus dem Repo-Root kommt
  `ERR_PNPM_RECURSIVE_EXEC_NO_PACKAGE`. `cd frontend && pnpm exec ...`.
- **localStorage in vitest ist flaky**: Module-Level-Variable als
  primaere Wahrheit + localStorage als Sync-Backup. `setItem` in `beforeEach` greift nicht
  zuverlaessig im naechsten Test.
- **`@typescript-eslint/unbound-method` mit `vi.fn()`**: wenn ein Mock
  ueber Spread an einen ApiClient-Method-Slot gebunden wird, lint
  meckert. Fix: in der FakeApi-Interface die jeweilige Method als
  `: Mock` typisieren statt von ApiClient erben.
- **Bildschirmfoto*.png im Repo-Root** ist gitignored — bei `git add -A`
  trotzdem aufpassen, dass keine versehentlichen Screenshots reinrutschen.
- **Keycloak-Realm**: `registrationEmailAsUsername=true` macht aus
  Username automatisch die Email. `directAccessGrantsEnabled=true` ist
  für Tests an, sollte vor Public-Launch aus.
- **Pydantic EmailStr und Test-User**: `EmailStr` lehnt special-use-TLDs
  (`.local`, `.test`, `.invalid`) ab. Wenn Legacy-Test-User mit
  `@test.local` in der DB stehen, bricht Output-Validation. Fix: `str`
  statt `EmailStr` in Out-Schemas (z.B. `AdminUserOut.email`);
  Validation am Token-Decode reicht.
- **Keycloak-Realm-Roles im access_token**: `realm_access.roles` und
  `resource_access.<client>.roles` stehen im **Access-Token**, nicht im
  ID-Token. `auth.user.profile` (oidc-context) ist der ID-Token —
  Frontend-Role-Checks muessen `auth.user.access_token` decoden (siehe
  `useIsAdmin.ts`). Backend dekodiert ohnehin den access_token, also
  kein Drift.
- **react-hooks/set-state-in-effect**: ESLint blockt `setState` im
  `useEffect`-Body. Ersatz: lazy `useState(() => init())`, `useMemo`
  fuer derived state, oder Parent-Unmount via `{open && <X/>}` statt
  `open`-Prop.
- **JSX + deutsche „..."-Quotes**: ASCII-`"` als Closing-Quote
  terminiert JS-Strings. In JSX-Text geht's, in JS-String-Literalen
  nutze U+201C (`"`) oder ASCII-single-quotes als Workaround.
- **Netztrennung Prod**: nur `lumen-web` im `caddy-proxy`-Netz; nginx
  (`frontend/nginx.conf`) proxied `/api`, `/auth` intern und liefert `/downloads/` aus
  `/srv/lumen/releases` (nur lesend); `/lumen-images` = 404 seit N9.
  Caddy-Block routet alles an `lumen-web:8080`, Pfad-Policies bleiben im Caddy.
  Neue Services NICHT ins `caddy-proxy`-Netz haengen.
- **Keycloak >= 26.x Audience-Mapper**: `included.client.audience` wirkt nur
  fuer EXISTIERENDE Clients. Es gibt keinen Client `lumen-api` -> Mapper
  muss `included.custom.audience: lumen-api` nutzen, sonst fehlt `aud` und
  jeder API-Call ist 401. `deploy.sh` migriert den Live-Mapper.
- **Marketplace-Vorschau = serverseitiges JPEG in Postgres** (`app/previews.py`, N9): die App laedt beim
  Veroeffentlichen ein JPEG hoch, der Server kodiert es im Subprozess neu (max 1600 px, ohne Metadaten) und
  speichert nur das Ergebnis in `preset_previews`. Test-Fixtures brauchen echte, dekodierbare JPEGs
  (`backend/tests/images.py`).
- **Kontingent**: `MAX_USER_PRESETS` (500) zaehlt `public` + `hidden`.
- **Download-Zaehlung ohne IP**: `client_hash = SHA-256(IP ‖ Tagessalz)`, Salz in Redis
  (`lumen:dl-salt:<JJJJ-MM-TT>`, `SET NX`, TTL 26 h), ohne Redis im Prozessspeicher, nie in Postgres.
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
- **Preview-Builds** gedrosselt: max 2 parallel pro Prozess.
- **Web-Container unprivilegiert**: `nginx-unprivileged` auf Port 8080.
- **Sicherheits-Audit 2026-11** (`docs/security/2026-11-28-security-audit.md`, Umsetzung + Prod-Runbook
  `docs/security/2026-11-29-security-fixes-runbook.md`):
  - **Bild-Dekodierung nur im Subprozess** (`backend/app/image_decode.py`, aufgerufen aus `previews.py`):
    leere Umgebung, RLIMIT_AS 768 MB, CPU 20 s, NPROC 0, eigene
    Prozessgruppe (killpg vor dem Reap), stdout max 16 MB / stderr 4 KB. Protokoll: erstes stdout-Byte
    = Netz-Isolationsstatus, dann JPEGs mit Laenge. Fake-Worker in Tests muessen das Statusbyte
    schreiben. Vorfilter: JPEG nur SOF0/1/2 und nur APPn/DQT/DHT/DAC/DRI/COM vor SOF; TIFF nur
    none/LZW/Deflate/PackBits, max 64 IFDs / 4096 Eintraege, kein BigTIFF; MPO ueber eigenen MP-Index.
    `_isolate_network()` nie im pytest-Prozess aufrufen (netns bricht testcontainers).
  - **DELETE /me** braucht frische Anmeldung (`auth_time` ≤ `REAUTH_MAX_AGE_SECONDS`, sonst 401
    `reauth_required`); das Frontend loggt neu ein und prueft sub + Einmal-Nonce vor dem Loeschen.
    Backend-Tests holen Tokens per Auth-Code-Flow (`tests/kc_browser_login.py`), nicht per ROPC.
  - **DB-Rollen**: `lumen_migrator` besitzt das Schema (Alembic in `deploy.sh`), `lumen_app` nur DML.
  - **Janitor** laeuft per Cron (`deploy.sh` installiert idempotent, `deployment/janitor.sh` mit flock,
    Timeout, Alarm ueber `ALERT_CMD`). Ops-Tests: `bash deployment/tests/run.sh`.
  - **Matomo** liegt gepinnt unter `frontend/public/vendor/`, nicht auf App-Routen (`analytics/trackedPaths.ts`).
  - **ci.sh-Gates** zusaetzlich: `audit` (pip-audit, `pnpm audit --prod`; Ausnahmen in
    `backend/pip-audit-ignore.txt` bzw. `pnpm.auditConfig`), `shellcheck` (Docker-Image
    `koalaman/shellcheck:v0.10.0`), `nginx` (`frontend/scripts/nginx-smoke.sh`), `ops`.
- **Worktree-Build**: `pnpm build` prerendert und braucht die KC-Variablen —
  in frischen Worktrees fehlt die ignorierte `frontend/.env.local` (`cp
  .env.example .env.local`), sonst bricht `prerender` mit „Run-Time-Config
  'KEYCLOAK_AUTHORITY' fehlt" ab. `backend/.venv` fehlt dort ebenfalls.
- **Port 5173 belegt** (anderes Dev-Projekt): Vite weicht auf 5174 aus —
  KC-Client-Redirects und Backend-`CORS_ORIGIN` kennen nur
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
- **Repo ist öffentlich** (`phash/lumen-light`, Manuel 2026-12-20): es ist das Quellcode-Angebot der AGPL fuer die
  ausgelieferten Pakete (Tag `v<version>` je Release). Keine Geheimnisse committen.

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

### Janitor-Cron (Production)

`python -m scripts.janitor` raeumt abgelaufene Meldungen, alte `preset_downloads`-Zeilen und wiederholt ausstehende Keycloak-Loeschungen. `deploy.sh` installiert den Cron (alle 5 min). Stdout = einzeilige JSON-Statistik fuer Cron-Logging.

## Production-Cluster

VPS auf IONOS (siehe globales CLAUDE.md, MRD-Cluster-ID). Caddy-Network
`caddy-proxy` ist extern. `deployment/docker-compose.prod.yml` baut
backend + web und betreibt db, redis und Keycloak dazu. Garage gibt es seit N9 nicht mehr.

CI: `ci.sh` im Repo-Root (Desktop-, Frontend- und Backend-Gates) ueber `tb-ci` auf testbox;
GitHub Actions sind abgeschaltet. E2E laeuft als Gate `e2e` (`desktop/scripts/n9-e2e.sh`) in `ci.sh`;
die Playwright-E2E des Webs nicht.

## Aktueller Stand

- **Phase N (Desktop, Rust)**: je Meilenstein Status, Branch und offene Entscheidungen; Messwerte und Verlauf stehen
  im jeweiligen Ledger `docs/superpowers/plans/<datum>-n<x>-ledger.md`, Technik im Abschnitt „Desktop“ oben.
  - **N11** Workflow: Installer „Nur für mich“/„Für alle“ (UAC nur dafuer, Exit 0/2/3/4), Lumen-Ordner `[storage] dir`
    (Start ohne Ordner, Seite „nicht erreichbar“, Onboarding-Seite, Verschieben mit Pruefsummen + Neustart), Lupe/
    Vergleich unter der Menueleiste (`MENU_UNDER_OVERLAY`), Schaerfe pruefen (`lumen-sharp-batch`, Migration 004, Filter,
    Rahmen/Symbol): Umsetzung fertig 2026-12-21 (Plan Tasks 1–14), Branch `feat/n11`, nicht gepusht.
    Voller `ci.sh` 2026-12-21 gruen (Lauf 2; Lauf 1 rot nur am bekannten Zeit-Test `sidecar_sync::eigenes_schreiben_kein_abgleich`), Windows-VM
    `GESAMT FAILED=0` (196 Testbinaries, Lauf 3), Installer-VM `GESAMT FAILED=0`; Bericht `sharp_batch` p50 1 476 ms, p95 1 507 ms, VmHWM 417 MB (`ci.sh` Lauf 2).
    Ledger `2026-12-20-n11-ledger.md`.
    Offen bei Manuel: Handabnahme Windows (UAC „Für alle“ und abgelehnte UAC, Deinstallation „für alle“ als
    Standardbenutzer, „Lumen starten“ nicht erhoeht, auch nach UAC eines anderen Admin-Kontos, Exit 4/3 ohne Rechte,
    Lumen-Ordner auf `D:` waehlen und verschieben); Kalibrierung mit 20–40 eigenen markierten Bildern oder Bestaetigung
    des Korpus (`SHARP_MIN_BLOCKS` 4 vorlaeufig); Review der erfundenen UI-Texte; Job-Hinweis unter der Lupe; zwei
    Zeit-Flakes `catalog_threads`, `thumb_render` (WARP) annehmen oder beheben. `sidecar_sync::
    eigenes_schreiben_kein_abgleich` war ein Produktfehler (2026-12-22 behoben): Phase 2 (`store_meta`, auch der parallele
    `lumen-import-resume`) wertete eine eben selbst geschriebene `.lumen` als Fremdaenderung, jetzt `apply_import`.
    Weiter selten rot (2 von 1 492 auf b550): `import::abbruch_und_fortsetzen`, vermutlich derselbe parallele Resume.
  - **N10** Paketierung (AppImage, `.deb`, NSIS-Setup, PKGBUILD `lumen-bin`, `release.sh build|publish`), Onboarding,
    Update-Hinweis (Opt-in), Fenster-Icon, Download-Seite mit `.deb`: Umsetzung fertig 2026-12-20 (Plan Tasks 1–13),
    gemergt (#94), Publish offen. Release-Lauf auf testbox gruen (PARTIAL, Branch),
    `n10-install-test.sh` deb/appimage (testbox) und appimage/pkgbuild (CachyTop, `makepkg -f`) gruen, Windows-VM
    `GESAMT FAILED=0`, `build-windows.sh` nach Umbau gruen (190 Testbinaries), voller `ci.sh` 2026-12-20 rot nur bei
    `sharpness_ms` 205,75 (Ursache nicht belegt; beim Start war ein fremder Slot aktiv), Wiederholung auf ruhiger
    testbox gruen (145,95, Marge klein).
    Ledger `2026-12-20-n10-ledger.md`.
    Offen bei Manuel: Maintainer-Adresse `lumen@mr-development.de`; CRT app-lokal statt crt-static bestaetigen;
    Mitliefern der conda-vcruntime samt Lizenz; kein Beleg ohne System-vcruntime (VM hat eine); apt-Reste auf testbox
    (`xdg-utils` + ~47 Recommends); PKGBUILD-Installation per pacman; Publish 0.1.0 (Task 14) nur mit Go.
  - **N9** Marketplace in der App (`lumen-net`, Login/Schluesselbund, Bereich Marketplace, Veroeffentlichen, Katalog-
    Migration 003) + Server-Umbau (nur Marketplace und App-Download, Migration `017_desktop_split`, Web ohne Editor/
    Bibliothek/Upload/Garage/Feedback, `schemas/` an der Repo-Wurzel): Umsetzung fertig 2026-12-19 (Plan Tasks 0–15),
    gemergt (#93) und deployt 2026-12-19. E2E (`n9-e2e.sh`) gruen, Windows-VM `GESAMT FAILED=0` (185 Testbinaries), voller `ci.sh` 2026-12-19 gruen bis auf Katalog-Gate unter fremder Last, Wiederholung auf ruhiger testbox gruen. Ledger
    `2026-12-18-n9-ledger.md`.
    Offen bei Manuel: ring ohne Post-Quanten-Schluesseltausch; serde_json-Pin 1.0.157/curve25519-dalek 5.1.0 (advisories);
    Runbook-Schritt Redis-Volume entfernen; `minClientVersion` clientseitig nicht erzwungen (R17); Dev-Kataloge
    `user_version` 3 vor `11ced26` loeschen (R16); Abnahme.
  - **N7** Lupe, Vergleich, 1:1-Zoom, Schaerfe-Overlay, Tasten mit Scope, lokale Presets + 20 Defaults, YAML,
    Batch-Apply mit Rueckgaengig: Umsetzung fertig 2026-12-16 (Plan Tasks 0–18), Branch `feat/desktop-n7`, nicht
    gepusht. Voller `ci.sh` 2026-12-16 gruen (Wiederholung auf ruhiger testbox), Windows-VM `GESAMT FAILED=0`;
    Mehragenten-Abschluss-Review statt Mammouth. Ledger `2026-12-05-n7-ledger.md`.
    Offen bei Manuel: Abnahme (Task 19); Reference-Gate (N7-Gates + `catalog-batch`, nicht gelaufen: CachyTop ohne
    freien Speicher); `sharpness_tile_ms` 53–66 ms gegen Spec < 30 (nur Bericht); Marge `prefetch_render_ms` nur
    ~5 ms (intel_pstate) und `edit_p95` ohne Marge (8,72–8,85 gegen 8,8); Heat-Skala eng; JPEG-Blockkanten im
    Kanten-Overlay.
  - **N8** Export (`lumen-export`, Kachel-Render, Dialog Strg+E, Stapel-Thread): Umsetzung fertig 2026-12-12, Branch
    `feat/desktop-n8`; `ci.sh` gruen bis auf Backend-Gate (kaputte testbox-venv, einzeln gruen), Windows-VM
    `GESAMT FAILED=0`. Ledger `2026-12-12-n8-ledger.md`.
    Offen bei Manuel: Reference-`export_ms` (hart < 3 000 ms, ungemessen); 0,1 %-WARP-Toleranz bestaetigen;
    Kartenwurzeln nur aus dem Katalog; Nutzerordner „Export“ ausgeschlossen (E17); Abnahme (Plan Task 11 Schritt 4).
  - **N6** Katalog (`lumen-catalog`, Referenz-/Kamera-Import, Watcher, XMP, Vorschaubild-Cache, Bibliothek):
    Umsetzung fertig und gemergt 2026-12-11 (Tasks 1–23). `ci.sh` gruen in 1 von 3 gueltigen Laeufen (Leistungs-Gates
    reissen bei fremder Last), Windows-VM `GESAMT FAILED=0`, Reference-GPU-Gate gruen. Ledger
    `2026-12-05-n6-ledger.md`.
    Offen bei Manuel: Je-Gate-Lesart der Katalog-Serie (Builder-Ruling 14, Skript wertet Serie `5a03f94` als ganze
    rot); gueltige Katalog-Serie (letzte UNGUELTIG, fremder Slot); Reference-Katalog-Gate (G3/G3b/G6); echte
    XMP-Dateien; Abnahme (Task 24).
  - **N5** Detail (Lichterrettung, Schaerfen, lokaler Kontrast, Starlet-Entrauschen, Panel „Detail“): fertig
    2026-12-05, gemergt 2026-12-11 (#83), testbox-Gates gruen. Ledger `2026-12-04-n5-ledger.md`.
    Offen bei Manuel: Handabnahme (Plan Task 13).
  - **N4** Geometrie und Masken: fertig 2026-12-03, Branch `feat/desktop-n4`, `ci.sh` + Reference-Gate gruen
    (`edit_p95` Marge klein). Ledger `2026-12-01-n4-ledger.md`. KI-Masken = eigener Meilenstein nach N9.
    Offen bei Manuel: Handabnahme (Plan Task 20 Schritt 3).
  - **N3** Editor-UI (`desktop/app/lumen`, `lumen-sidecar`): fertig 2026-12-01, Branch `feat/desktop-n3`, `ci.sh` +
    Reference-Gate gruen. Ledger `2026-11-30-n3-ledger.md`.
    Offen bei Manuel: Handabnahme (Plan Task 23 Schritt 3); F9 im entsperrten eframe-Fenster (bisher nur gesperrte
    Sitzung).
  - **N2** `lumen-raw` + `lumen-gpu`: fertig 2026-11-29, testbox-Gate gruen nach F10-Fix (`HslLut`); F8 von Manuel
    angenommen (Reference-Grenze 1 250 ms), F9 -> N3. Ledger `2026-11-29-n2-ledger.md`.
  - **N1** `lumen-core`: fertig 2026-11-29, Referenzvektoren gruen. Ledger `2026-11-29-n1-ledger.md`.
  - **N0** Spike: fertig (S1 gruen mit offenem Handtest, S2/S4/S5 gruen, S3 gelb: voller Decode Z6III 1,76 s > 1,5 s),
    Branch `feat/desktop-native`. Offen bei Manuel: Go/No-Go.
- **Phase H**: H1 Prozessversion 2, H1b 16-bit-RAW/Half-Float-Textur und H2 Lighttable komplett (H2a Vorschaubilder, H2b Raster/Sterne/Labels/Filter, H2c Lupe/Vergleich/Einzeltasten, H2d Zoom 1:1/Listen-Tasten/„Ohne Label"/Filter in der URL).
- **Phase E komplett**: HSL (E1), Tonkurve (E2), Sharpening + Noise (E3), Face-Detection (E4, opt-in), Auto-Straighten (E5).
- **Phase F1 komplett**: Preset-Marketplace mit Backend (Migration 005, 7 Endpunkte, Auto-Hide), Frontend (Marketplace-Page, Detail-Modal, PresetDialog-Publish-Toggle, Account-Profil + veroeffentlichte Presets).
- **Phase G komplett**: G1 Highlight-Recovery, G2 Local-Contrast/Clarity, G3 TCA-Korrektur (RawTherapee-inspiriert). G4 (Lensfun-DB-Stuetzstellen-Interpolation) bleibt Backlog.
- **Phase D durch**: D1 (EditorToolbar/Banners/OverlayCanvas), D2 (LocalAdjBuffers), D4 (Wireformat camelCase), D6 (Component-Tests).
- **Reviews abgeschlossen**: Security/DSGVO/Code/UI-UX. Critical + High + Medium-Items umgesetzt.
- **Tests**: backend pytest + frontend vitest + Playwright (admin/marketplace/login). Lint + tsc + build im CI.
- **Admin (MVP)**: `/admin` mit Users + Meldungen (Feedback mit N9 entfernt). Realm `admin`-Rolle muss in KC einem User zugewiesen werden, damit der Backend-`current_admin`-Dep durchlaesst.
- **Post-Review-Hardening + C1/C2**: Reviews-Findings (HIGH→LOW) umgesetzt — Rate-Limiting (default 600/min via SlowAPIMiddleware + `sub`-Key), Async-I/O im Threadpool, JIT-Race-Handling, Magic-Byte-Content-Type-Check, `EmailStr`→`str`, JPEG-Pflicht für Public-Previews, CI-E2E-Cron + Coverage. **C1**: Multi-Device-Resume (Migration 008 `image_edits`, `GET`/`PUT /images/:id/edit`, Library-„Im Editor öffnen", debounced Autosave). **C2**: Full-Res-Export (offscreen-Render des Originals, `Canvas.exportFullResCanvas`).

## Offene Backlog-Items (vor public-Launch nochmal pruefen)

Bereits erledigt (frueher hier als offen gelistet — Stand jetzt korrekt):

- **Janitor-Cron** ✓ — `app/janitor.py` + `scripts/janitor.py`, Cron per `deploy.sh`.
- **DELETE /me Keycloak-Account** ✓ — Service-Account-Pfad in `app/keycloak_admin.py` (Client-Credentials-Grant), aktiv sobald `KEYCLOAK_ADMIN_CLIENT_ID/SECRET` gesetzt sind. Best-effort, KC-Ausfall blockiert App-Cleanup nicht.
- **E2E-Test fuer Marketplace** ✓ — `frontend/e2e/marketplace.spec.ts`.

Genuin offen:

- **G4 Lensfun-DB-Stuetzstellen-Interpolation** — Backlog, kein Launch-Blocker.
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
