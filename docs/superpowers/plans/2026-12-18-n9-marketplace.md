# N9 Marketplace in der App, Server nur Marketplace und Download – Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Den Server auf Marketplace und App-Download verkleinern. Die Desktop-App bekommt einen Marketplace-Bereich:
anonym lesen und herunterladen, optional anmelden, veröffentlichen, zurückziehen und melden.

**Architecture:** Zuerst ein Vertrags-Task mit Wire-Format und JSON-Beispielen in `schemas/fixtures/marketplace/`.
Danach folgt der Server-Strang:
- Migration 017 und Rückbau,
- neue Marketplace-API,
- Keycloak,
- Infra,
- Web.

Dann der Desktop-Strang:
- Crate `lumen-net` (ureq/rustls, Thread `lumen-net`),
- Katalog-Migration 003,
- App-UI über `NetPort`/`FakeNet`.

Beide Stränge prüfen gegen dieselben Fixtures.

**Tech Stack:**
- Backend: FastAPI, SQLAlchemy 2, Alembic, Pydantic 2, slowapi und Redis.
- Web: React 19, Vite.
- Auth: Keycloak 26.8.
- Desktop: Rust 1.100, `ureq` mit `rustls` (Provider `ring`), `keyring`, egui 0.37, SQLite (rusqlite).

**Spec:** `docs/superpowers/specs/2026-12-18-n9-marketplace-net-design.md` (verbindlich; bei Widerspruch gilt die Spec).
Hintergrund steht in `docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md` (DS). Wo DS der Spec
widerspricht, gilt die Spec.

## Global Constraints

**Ablauf, Tests und Git**
- Branch `feat/n9-marketplace`.
- Tests nur auf testbox über `tb-run`. Vorher rsync mit `--exclude node_modules --exclude target --exclude .venv --exclude dist --exclude __pycache__ --exclude tests-fixtures/raw-samples --exclude desktop/.win-test/share --exclude .pindex --exclude .mcp.json --exclude .claude/settings.local.json`.
- Zielordner auf testbox ist `~/work/lumen-n9`. Dort `tests-fixtures/raw-samples` als Symlink auf `/srv/tbdata/archive/work/lumen-raw-samples` anlegen. NTFS-Teil der USB-Platte nie anfassen.
- Testbox-Env für Rust: `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`.
- Nie `git add -A`. Dateien einzeln adden. Commit-Trailer laut Session.
- Kein Push, kein Merge, kein Prod-Deploy ohne Manuels Go.
- Gate-Grenzen nie lockern.
- Nach testbox-Läufen aufräumen (`target/incremental`, eigene Prozesse und Container).

**Wireformat und Texte**
- Wireformat camelCase (Pydantic `CAMEL_BASE_CONFIG`/`CAMEL_OUT_CONFIG`).
- UI-Texte mit echten Umlauten. Kommentare und Testnamen ohne Umlaute, Testnamen deutsch.

**Server**
- Body-Limit global 1 MiB bleibt (`backend/app/config.py:71`).
- Migration heißt `017_desktop_split`, `down_revision` `016_review_2026_11_r3`. Sie ist nicht umkehrbar: `downgrade()` wirft `NotImplementedError`.
- `presetSchemaVersion` = 1, `apiVersion` = 1, `minClientVersion` = `"0.1.0"`.
- Rate-Limits:
  - Download 60/min je IP
  - Vorschau 300/min je IP
  - Veröffentlichen 10/h je Konto
  - Melden wie heute
  - Liste und Detail wie heute (120/min)
- Kontingent `MAX_USER_PRESETS` 500 zählt `public` + `hidden`.
- Status nur `public` | `hidden` | `withdrawn`. `withdrawn` ist endgültig.
- Download-Zählung: `client_hash = SHA-256(IP ‖ Tagessalz)`, 32 Byte.
  - Der Salt liegt in Redis: 32 Zufallsbytes je UTC-Tag, Schlüssel `lumen:dl-salt:<JJJJ-MM-TT>`, `SET NX`, TTL 26 h.
  - Ohne Redis liegt der Salt im Prozessspeicher. Nie in Postgres.
- Vorschau-Upload: nur JPEG.
  - Dekodieren und Neu-Kodieren nur über den Subprozess `backend/app/image_decode.py`.
  - Höchstens 1600 px lange Kante, keine Metadaten.

**App**
- Kein Netz beim Start oder im Hintergrund. Netz nur auf Nutzeraktion im Marketplace oder Preset-Dialog.
- Kein Token im Klartext auf der Platte oder in Logs. Ohne Schlüsselbund bleibt der Token nur im Speicher, mit dem Hinweis „Anmeldung wird nicht gespeichert.“
- Server-URL aus `settings.toml` `[net] server`, Standard `https://lumen.mr-development.de`, Override per Env `LUMEN_SERVER_URL`.
  - Nur `https://`, außer Host `127.0.0.1` oder `localhost`.
- Zeitlimits `lumen-net`: Verbinden 10 s, gesamt 30 s.
- Login-Abbruch nach 5 Minuten ohne Callback.

**Desktop-Projektregeln**
- Jede neue `Catalog`-Methode oder `CatalogEvent`-Variante erweitert im selben Commit `desktop/app/lumen/src/catalog_bridge.rs` und `desktop/app/lumen/tests/common/fake_catalog.rs`.
- Desktop-Abhängigkeiten `=x.y.z` gepinnt. Neue Lizenzen nur als enge `[[licenses.exceptions]]` in `desktop/deny.toml`.
- `make deny` prüft zusätzlich `advisories`.
- Alle App-Aktionen als `builtin.*`-Befehl über den `CommandBus`.
- Texte in `strings.rs` (Test `strings_only.rs`), Test-IDs in `ui/ids.rs` (Test `ui_ids.rs`).

## Review Focus

1. Ein Preset mit genau 1 MiB Gesamt-Request bzw. einem riesigen JPEG: Die App muss vorher verkleinern, der Server antwortet mit 413 statt 500. Test in Task 3 und Task 14.
2. Server nicht erreichbar oder Timeout, während der Marketplace offen ist: Die App zeigt „Marketplace nicht erreichbar.“, Bibliothek und Editor laufen weiter, kein Hänger in `logic()`. Test in Task 9 und Task 12.
3. Zweiter Login-Callback, falscher `state` oder Callback nach dem Timeout: Wird abgelehnt, kein Token wird gespeichert, der Loopback-Port ist danach frei. Test in Task 10.
4. Zwei Refreshes gleichzeitig bei Token-Rotation, etwa beim Klick auf Veröffentlichen während die Liste lädt: Genau ein Refresh, kein Abmelden. Test in Task 10.
5. Herunterladen, wenn ein lokales Preset gleichen Namens oder dieselbe `remote_id` existiert, auch parallel doppelt geklickt: Kein zweites Preset, Name „<Name> (2)“, eine Transaktion. Test in Task 11.

---

### Task 0: Vertrag – Wire-Format und Fixtures

**Files:**
- Create: `schemas/preset-wire.json`, `schemas/fixtures/marketplace/{meta,list,detail,download,publish-request,error-schema-too-new,error-name-taken}.json`, `schemas/fixtures/marketplace/README.md`

**Interfaces:**
- Produces:
  - `schemas/preset-wire.json` = `{ "presetSchemaVersion": 1, "apiVersion": 1, "minClientVersion": "0.1.0" }`
  - Fixtures mit genau den Feldern aus Spec „Wire-Format Preset“:
    - `id`, `name`, `genre`, `description`
    - `author.displayName`
    - `publishedAt`, `downloads`, `schemaVersion`, `groups`, `previewUrl`
    - `body` nur in `download.json`
  - `list.json` = `{ "items": [...], "nextCursor": "..."|null }`
  - `publish-request.json` = Inhalt des Multipart-Teils `preset`: `name`, `genre`, `description`, `schemaVersion`, `groups`, `body`
  - Fehler-Fixtures = `{ "detail": { "code": "schema_too_new", "message": "Der Server kennt dieses Preset-Format noch nicht." } }` bzw. `name_taken` mit „Du hast schon ein Preset mit diesem Namen.“

- [ ] **Step 1:** Fixtures anlegen. `body` in `download.json` ist ein gültiger N7-`PresetBody`: alle 16 `AdjustmentKey::EVERY`-Felder, eine Linear-Maske, `geometry: null`. Werte aus einem Default-Preset in `backend/schemas/default-presets.json` übernehmen.
- [ ] **Step 2:** `README.md` erklärt kurz: Beide Seiten prüfen gegen diese Dateien (pytest in Task 2/3, Rust in Task 9). Änderungen nur gemeinsam.
- [ ] **Step 3:** Commit `docs(schemas): N9 Marketplace-Vertrag und Fixtures`.

### Task 1: Backend – Migration 017, Modelle, Rückbau

**Files:**
- Create: `backend/alembic/versions/017_desktop_split.py`, `backend/tests/test_migration_017.py`
- Modify: `backend/app/models.py`, `backend/app/main.py`, `backend/app/auth.py`, `backend/app/routers/auth.py`, `backend/app/routers/admin.py`, `backend/app/routers/marketplace.py`, `backend/app/janitor.py`, `backend/scripts/janitor.py`, `backend/app/config.py`, `backend/app/previews.py`, `backend/app/schemas.py`, `backend/tests/conftest.py`
- Delete:
  - `backend/app/routers/{images,presets,feedback}.py`, `backend/app/{storage,s3_presign,profile_groups}.py`
  - `backend/scripts/{backfill_previews,backfill_thumbnails,s3_archive}.py`
  - `backend/tests/test_batch_vectors.py` und alle Tests nur für entfernte Routen, Garage oder Feedback
  - `backend/scripts/garage_init.py`, sobald niemand ihn mehr nutzt (Dev-Compose fällt in Task 5)

**Interfaces:**
- Produces (Modell `Preset`):
  - `status: str` mit Check `status IN ('public','hidden','withdrawn')`, Default `'public'`
  - `body: dict` (JSONB, NOT NULL), `schema_version: int` (NOT NULL, Default 1)
  - `groups: list[str]` (`ARRAY(Text)`, NOT NULL, Default `{}`), `download_count: int` (Default 0)
  - `published_at` NOT NULL, `genre`/`description` wie heute
  - partieller Unique-Index `uq_presets_user_name_active` auf `(user_id, name) WHERE status <> 'withdrawn'`
  - Index `ix_presets_marketplace` auf `(status, published_at DESC)`
- Produces (neue Modelle):
  - `PresetPreview(preset_id PK/FK CASCADE, jpeg LargeBinary, sha256 LargeBinary(32), width int, height int, created_at)`
  - `PresetDownload(preset_id FK CASCADE, client_hash LargeBinary(32), day Date, PK alle drei)`
- Entfernt: `Image`, `ImageEdit`, `StoragePurge`, `PresetApply`, `Feedback`, Relation `User.images`, Bild-Kontingent-Settings, `garage_*`-Settings.

- [ ] **Step 1: Migrationstest schreiben.** Test `test_migration_017_loescht_alles_ausser_nutzern`:
  - Alembic bis `016_review_2026_11_r3` fahren.
  - Einfügen: 1 Nutzer mit `publish_blocked_until`, 1 privates und 1 öffentliches Preset, 1 Bild mit Edit, 1 Feedback, 1 `preset_reports`-Zeile.
  - Dann `upgrade 017_desktop_split`.
  - Prüfen:
    - Tabellen `images`, `image_edits`, `storage_purges`, `preset_applies`, `feedbacks` existieren nicht.
    - `SELECT count(*) FROM presets` = 0.
    - Nutzer und `publish_blocked_until` sind erhalten.
    - Spalten `status`, `body`, `schema_version`, `groups`, `download_count` existieren.
    - `visibility`, `preview_image_id`, `preview_key`, `apply_count`, `adjustments` existieren nicht.
  - Zweiter Test `test_migration_017_downgrade_wirft`.
- [ ] **Step 2:** Lauf auf testbox. Erwartet FAIL (Revision fehlt).
- [ ] **Step 3:** Migration `017_desktop_split` und Modelle wie in Interfaces schreiben. `users`-Spalten nur entfernen, wenn sie ausschließlich Bildern dienen; das Modell prüfen und die Entscheidung als Kommentar in die Migration schreiben.
- [ ] **Step 4: Rückbau.**
  - Router aus `main.py` austragen.
  - JIT-Default-Presets aus `auth.py` entfernen (`_DEFAULT_PRESETS` und die Anlage in `_get_or_create_user`).
  - `test_default_presets_sync.py` entfernen. Die JSON bleibt Quelle des Desktops.
  - `DELETE /me` ohne Storage-Purge. `/me/export` ohne Bilder und Edits.
  - Admin ohne Feedback und Bild-Zähler.
  - `marketplace.py` ohne Apply und Fork.
  - `previews.py` ohne Bild-Thumbnails und ohne `sync_preset_preview` aus Originalen. Die Funktion bleibt nur für `render_preview(jpeg_bytes) -> (jpeg, w, h)` über `_run_decoder`, Signatur für Task 3.
  - Janitor nur `retention` (Meldungen, Download-Zeilen älter als 2 Tage, siehe Task 2) und `keycloak`.
  - Garage aus `conftest.py`.
- [ ] **Step 5:** Ganze Backend-Suite auf testbox (`cd backend && .venv/bin/pytest -q`). Erwartet PASS. Marketplace-Tests, die Apply, Fork oder `visibility` nutzen, auf `status` und `body` umstellen oder entfernen; neue Tests folgen in Task 2/3.
- [ ] **Step 6:** Commit `refactor(backend): Migration 017, Rueckbau Bilder/Feedback/Garage`.

### Task 2: Backend – Marketplace lesen, Vorschau, Download, Meta

**Files:**
- Create: `backend/app/downloads.py`, `backend/tests/test_marketplace_read.py`, `backend/tests/test_downloads.py`, `backend/tests/test_meta.py`, `backend/tests/test_wire_fixtures.py`
- Modify: `backend/app/routers/marketplace.py`, `backend/app/schemas.py`, `backend/app/main.py`

**Interfaces:**
- Consumes: Modelle aus Task 1; Fixtures aus Task 0.
- Produces (Pydantic):
  - `AuthorOut(display_name)`
  - `MarketplacePresetOut` mit den Fixture-Feldern ohne `body`
  - `MarketplaceListOut(items, next_cursor)`
  - `MarketplaceDownloadOut(MarketplacePresetOut + body)`
  - `MetaOut(api_version, preset_schema_version, min_client_version)`
- Produces (Logik):
  - `downloads.client_hash(ip: str, day: date) -> bytes`
  - `downloads.record(session, preset_id, ip, today) -> bool` (True = neu gezählt)
  - `downloads.daily_salt(day) -> bytes`
- `display_name` = `users.handle`, sonst `"Anonym"`. `previewUrl` = `/api/v1/marketplace/presets/{id}/preview.jpg?v=<sha256 hex[0..16]>`.

- [ ] **Step 1: Tests schreiben.**
  - `test_liste_nur_public` (hidden/withdrawn fehlen)
  - `test_sort_popular_nach_downloads_dann_neu`
  - `test_detail_hidden_404`
  - `test_vorschau_cache_header`: `Cache-Control == "public, max-age=31536000, immutable"`, `ETag` = SHA-256-Hex
  - `test_download_liefert_body_und_zaehlt`
  - `test_download_gleiche_ip_gleicher_tag_zaehlt_einmal`
  - `test_download_anderer_tag_zaehlt_neu` (Tag per Parameter bzw. Zeit-Fixture)
  - `test_salt_nie_in_postgres`: kein Bytea-Wert aus `daily_salt` in irgendeiner Tabelle
  - `test_download_withdrawn_404`
  - `test_meta_werte`: gleich `schemas/preset-wire.json`
  - `test_wire_fixtures_schluessel`: Schlüssel von Liste, Detail und Download gleich den Fixture-Schlüsseln, rekursiv für `author`
  - `test_janitor_loescht_download_zeilen_aelter_2_tage`
- [ ] **Step 2:** Auf testbox laufen lassen. FAIL erwartet.
- [ ] **Step 3:** Implementieren.
  - Routen `GET /api/v1/meta` (eigener Router oder in `main.py`) sowie `GET /presets/{id}/preview.jpg` und `GET /presets/{id}/download` mit Limits laut Global Constraints.
  - Zählen: `INSERT … ON CONFLICT DO NOTHING RETURNING`, bei Treffer `download_count = download_count + 1` in derselben Transaktion.
  - Salt: `SET NX EX 93600` auf der Redis-URI aus `LUMEN_RATELIMIT_STORAGE`, sonst Modul-Dict.
- [ ] **Step 4:** Tests PASS, ganze Suite PASS.
- [ ] **Step 5:** Commit `feat(backend): Marketplace-Download, Vorschau aus Postgres, Meta`.

### Task 3: Backend – Veröffentlichen, Zurückziehen, Melden, Konto, Admin

**Files:**
- Create: `backend/tests/test_marketplace_publish.py`, `backend/tests/test_marketplace_moderation.py`
- Modify: `backend/app/routers/marketplace.py`, `backend/app/moderation.py`, `backend/app/routers/auth.py`, `backend/app/routers/admin.py`, `backend/app/schemas.py`

**Interfaces:**
- Consumes: `previews.render_preview` (Task 1), Modelle (Task 1), Fixtures (Task 0).
- Produces:
  - `POST /api/v1/marketplace/presets`: Multipart mit Teil `preset` (JSON) und Teil `preview` (JPEG). 201 + `MarketplacePresetOut`.
  - `DELETE /api/v1/marketplace/presets/{id}`: 204.
  - `PublishIn(name 1..80, genre: PresetGenre, description 10..wie heute, schema_version: int, groups: list[str], body: PresetBodyIn)` mit `extra="forbid"`.
  - Konstante `KNOWN_GROUP_KEYS = ("tone","color","hsl","curve","detail","masks","crop","lens")`.

- [ ] **Step 1: Tests schreiben.**
  - `test_publish_ok_201_und_detail`
  - `test_publish_ohne_handle_422`: `code "handle_required"`, Text „Lege zuerst einen Namen für den Marketplace fest.“
  - `test_publish_nicht_jpeg_415`
  - `test_publish_ueber_1mib_413`
  - `test_publish_schema_too_new_422`: Antwort gleich Fixture `error-schema-too-new.json`
  - `test_publish_unbekannte_gruppe_422`
  - `test_publish_name_doppelt_409`: Fixture `error-name-taken.json`
  - `test_publish_name_nach_withdraw_frei`
  - `test_publish_gesperrt_403`
  - `test_publish_rate_10_pro_stunde`
  - `test_vorschau_neu_kodiert_ohne_exif_max_1600`
  - `test_withdraw_nur_autor`
  - `test_withdraw_hidden_setzt_sperre` (wie heute beim Löschen eines auto-versteckten Presets: `publish_block_floor`)
  - `test_withdraw_endgueltig_admin_kann_nicht_freigeben`
  - `test_auto_hide_bei_3_meldungen_hidden`
  - `test_admin_freigeben_public`
  - `test_published_presets_public_und_hidden`
  - `test_export_ohne_bilder`
  - `test_delete_me_loescht_presets_vorschauen_downloads`
  - `test_groups_konstante_gleich_edit_groups_json`: liest `schemas/edit-groups.json`, solange die Datei noch in `backend/schemas/` liegt, den alten Pfad; Task 8 stellt um.
- [ ] **Step 2:** FAIL erwartet.
- [ ] **Step 3:** Implementieren.
  - Fehler als `{"detail": {"code", "message"}}`.
  - Kontingent laut Global Constraints. Vorschau über `render_preview`, Zeile `preset_previews` in derselben Transaktion.
  - Zurückziehen eines `hidden`-Presets ruft die bestehende Sperr-Logik aus `moderation.py`.
  - Admin-Aktionen auf `status` umstellen. Withdrawn-Meldungen gelten als erledigt. Admin-Stats: Nutzer, Presets je Status, Downloads gesamt und heute (Test `test_admin_stats_downloads`).
  - `PATCH /me/profile` bleibt unverändert, die App nutzt ihn für den Handle.
- [ ] **Step 4:** Tests PASS, ganze Suite PASS.
- [ ] **Step 5:** Commit `feat(backend): Veroeffentlichen und Zurueckziehen aus der App, Moderation auf status`.

### Task 4: Keycloak – Client `lumen-desktop` und Offline-Regel

**Files:**
- Modify: `infra/keycloak/lumen-realm.json`, `infra/keycloak/lumen-realm.prod.json`, `deployment/deploy.sh`, `deployment/lib/ops.sh`, `deployment/tests/test-kc-realm.sh`

**Interfaces:**
- Produces: Client `lumen-desktop`
  - `publicClient: true`, `standardFlowEnabled: true`, `directAccessGrantsEnabled: false`
  - `attributes."pkce.code.challenge.method": "S256"`
  - Audience-Mapper `included.custom.audience: lumen-api`
  - `optionalClientScopes` enthält `offline_access`
  - `redirectUris`: die von Keycloak 26.8 akzeptierte Loopback-Form, siehe Step 1
- Produces: `lumen-frontend` ohne `offline_access` in `optionalClientScopes`.
- Produces (Realm): `offline_access` in `default-roles-lumen`, `offlineSessionIdleTimeout` 2592000, `offlineSessionMaxLifespanEnabled` true, `offlineSessionMaxLifespan` 7776000.

- [ ] **Step 1: Loopback-Form bestimmen.**
  - Testskript `deployment/tests/test-kc-loopback.sh`: Keycloak 26.8 per Docker mit Dev-Realm starten.
  - Authorize-Request mit `redirect_uri=http://127.0.0.1:<zufallsport>/callback` stellen.
  - Kandidaten: `http://127.0.0.1/callback` (RFC 8252 §7.3), dann `http://127.0.0.1:*/callback`.
  - Erwartet: kein `invalid_redirect_uri`.
  - Passt keine Form: feste Liste `http://127.0.0.1:53682/callback`, `…:53683/…`, `…:53684/…`. Ergebnis ins Ledger.
- [ ] **Step 2: Tests in `test-kc-realm.sh` erweitern.**
  - `lumen-desktop` existiert und hat kein ROPC.
  - `lumen-frontend` bekommt bei `scope=openid offline_access` kein Offline-Token, `lumen-desktop` schon (Token-Typ `Offline`).
  - FAIL erwartet.
- [ ] **Step 3: Realm-JSONs und `deploy.sh` anpassen.**
  - `lumen-desktop` create-or-update nach dem Muster `lumen-admin` (`deploy.sh:329-356`).
  - Zeile 320 (`remove-roles … offline_access`) wird zu: Rolle in Default-Rollen sicherstellen, Scope von `lumen-frontend` entfernen, beides nachlesen und bei Abweichung abbrechen.
  - `kc_assert_no_ropc` bleibt.
- [ ] **Step 4:** `bash deployment/tests/run.sh` auf testbox. PASS erwartet.
- [ ] **Step 5:** Commit `feat(keycloak): Client lumen-desktop mit Offline-Token, Web ohne`.

### Task 5: Infra – Garage weg, Releases-Ordner

**Files:**
- Modify: `deployment/docker-compose.prod.yml`, `deployment/docker-compose.dev.yml`, `infra/caddy/lumen.caddyfile`, `infra/caddy/security_headers.snippet.caddy`, `infra/caddy/check-live-headers.sh`, `frontend/nginx.conf`, `frontend/tests/caddy-config.test.ts`, `deployment/backup.sh`, `deployment/deploy.sh`, `deployment/.env.example`, `deployment/tests/*` (betroffene), `infra/deployment-runbook.md`
- Delete: `infra/garage/` (falls nur Lumen-Garage)
- Create: `deployment/runbook-n9.md`

**Interfaces:**
- Produces:
  - Mount `/srv/lumen/releases:/srv/releases:ro` in `lumen-web`.
  - nginx `location /downloads/ { alias /srv/releases/; }`. `releases.json` mit `Cache-Control: no-cache`, andere Dateien mit `public, max-age=31536000, immutable`.
  - Ohne Ordner antwortet nginx mit 404, nicht mit Fehlerstart: Compose `bind.create_host_path` bzw. Runbook-Schritt `mkdir`.

- [ ] **Step 1: Tests anpassen.**
  - `caddy-config.test.ts` erwartet die CSP ohne `'wasm-unsafe-eval'`, ohne `worker-src blob:`, ohne `media-src blob:`, ohne S3-Pfad. `script-src 'self'`.
  - `nginx-smoke.sh` prüft `/downloads/releases.json` (404 ohne Datei, 200 mit Testdatei) und dass `/lumen-images/` 404 liefert.
  - FAIL erwartet.
- [ ] **Step 2: Garage entfernen.** Garage-Services, Volumes, Env, `depends_on` und Init aus beiden Compose-Dateien; Caddy `@s3`; nginx `/lumen-images` und `$lumen_s3`; Backup-Klasse `bucket`; `deploy.sh`-Schritte Garage-Key, MinIO-Migration, Backfills. Neuen Mount und `location` einbauen.
- [ ] **Step 3: Runbook `deployment/runbook-n9.md` schreiben.** Schritte:
  1. Backup DB.
  2. Deploy.
  3. Migration 017 läuft im Deploy.
  4. `mkdir -p /srv/lumen/releases`.
  5. Keycloak-Regeln nachlesen.
  6. Garage-Container stoppen.
  7. Volumes erst nach Manuels Freigabe löschen.
  8. `check-live-headers.sh`.
- [ ] **Step 4:** `ci.sh`-Teile `shellcheck`, `nginx`, `ops` und Frontend-Test `caddy-config` auf testbox. PASS erwartet.
- [ ] **Step 5:** Commit `chore(infra): Garage entfernt, Releases-Ordner fuer Download-Seite`.

### Task 6: Web – Rückbau Editor, Marketplace/Account/Admin auf neue API

**Files:**
- Delete:
  - `frontend/src/{editor,library,onboarding}/`
  - `frontend/src/pages/{Editor,Library,BatchApplyModal}.tsx`, `frontend/src/components/FeedbackDialog.tsx`
  - Service-Worker samt Registrierung
  - Tests und E2E-Specs nur für Entferntes
  - `frontend/src/editor/__shims__/`
  - Abhängigkeiten nur für den Editor: libraw-wasm, TF.js, mediapipe, Consent für Gesichtserkennung
- Create:
  - `frontend/src/marketplace/profileYaml.ts`: Serialisierung `lumenProfile: 1`, aus `src/editor/profileYaml.ts` übernommen, nur `serializeProfileYaml`
  - `frontend/src/marketplace/downloadYaml.ts`
- Modify: `frontend/src/App.tsx`, `frontend/src/components/Header.tsx`, `frontend/src/pages/{Marketplace,Account,Admin,Landing,Login}.tsx`, `frontend/src/auth/{Callback,RequireAdmin}.tsx`, `frontend/src/api/client.ts`, `frontend/package.json`, `frontend/vite.config.ts`, `frontend/e2e/*` (betroffene)

**Interfaces:**
- Consumes: API aus Task 2/3, Fixtures aus Task 0.
- Produces:
  - `client.ts`: `listMarketplace`, `getMarketplacePreset`, `downloadMarketplacePreset(id) -> MarketplaceDownload`, `withdrawPreset(id)`, `reportPreset`, `getPublishedPresets`
  - Typen camelCase gleich den Fixtures
  - Route `/download` (Seite folgt in Task 7, hier nur Platzhalter-Route)

- [ ] **Step 1: Tests schreiben bzw. anpassen.**
  - `marketplace.test.tsx`:
    - „YAML-Download erzeugt lumenProfile 1 mit Name und Body“: Ergebnis gleich `serializeProfileYaml` des Fixture-Bodys, Dateiname `<Name>.yaml`.
    - „Melden nur angemeldet sichtbar“.
    - „kein Apply/Fork-Knopf“.
  - `account.test.tsx`: „Zurueckziehen entfernt Preset aus Liste“.
  - `admin.test.tsx`: „kein Feedback-Tab“.
  - `routes.test.tsx`: „/editor und /library leiten auf /marketplace“; alle 8 alten `/editor`-Ziele (Synthese §2) führen nicht mehr auf `/editor`.
- [ ] **Step 2:** FAIL erwartet.
- [ ] **Step 3:** Umsetzen. Header ohne Editor, Bibliothek und Feedback; dafür Marketplace, Download und Konto.
- [ ] **Step 4:** Auf testbox `cd frontend && pnpm lint && pnpm exec tsc -b --noEmit && pnpm test && pnpm build`. Alles grün. `pnpm audit --prod` grün.
- [ ] **Step 5:** Commit `refactor(web): Editor/Bibliothek/Feedback entfernt, Marketplace auf neue API`.

### Task 7: Web – Landing, Download-Seite, Datenschutz

**Files:**
- Create: `frontend/src/pages/Download.tsx`, `frontend/src/download/releases.ts`, Tests `frontend/tests/download.test.tsx`
- Modify: `frontend/src/pages/{Landing,Datenschutz}.tsx`, `frontend/src/i18n/content.ts`, `frontend/index.html`/Manifest, Prerender-Liste

**Interfaces:**
- Produces: `releases.json`-Format (Spec überlässt es dem Builder, dieses ist bindend für N10):
  ```json
  { "version": "0.1.0", "date": "2026-12-18", "files": [
    { "platform": "linux", "kind": "appimage", "name": "Lumen-0.1.0-x86_64.AppImage", "size": 0, "sha256": "hex" },
    { "platform": "windows", "kind": "nsis", "name": "Lumen-0.1.0-setup.exe", "size": 0, "sha256": "hex" } ] }
  ```
- `parseReleases(json: unknown): Releases | null`: ungültig ergibt `null`.
- Ablage (Final-Review N9): `releases.json` und alle Installer flach in `/srv/lumen/releases/`, kein
  Versionsordner; `name` = reiner Dateiname mit Version als eigenem Segment, `sha256` 64 Hex
  kleingeschrieben, `kind` `[a-z0-9-]{1,32}`; ein ungültiger Eintrag verwirft die ganze Datei. Regeln im
  Kopfkommentar von `releases.ts` und in arc42 `desktop/07`.

- [ ] **Step 1: Tests schreiben.**
  - „ohne releases.json zeigt Noch keine Version verfügbar.“ (404 und leere Datei)
  - „zeigt Version, Dateiname, Größe, SHA-256 je Plattform“
  - „Windows-Hinweis SmartScreen sichtbar“
  - „ungültiges JSON zeigt Noch keine Version verfügbar.“
  - Landing: „kein Text RAW im Browser“, „Links zu /download und /marketplace“
- [ ] **Step 2:** FAIL erwartet.
- [ ] **Step 3:** Seiten bauen.
  - `fetch('/downloads/releases.json')`.
  - Datenschutz-Abschnitte:
    - anonymer Download mit Tageshash
    - App-Login über Keycloak
    - öffentliche Vorschaubilder
    - keine Fotos auf dem Server
    - Feedback-Abschnitt weg
  - SEO-Texte und Manifest auf Desktop-App umschreiben.
- [ ] **Step 4:** Frontend-Gates wie Task 6, Step 4. Grün erwartet.
- [ ] **Step 5:** Commit `feat(web): Download-Seite, neue Startseite, Datenschutz N9`.

### Task 8: Schemas an die Wurzel, TS-Orakel einfrieren, CI

**Files:**
- Move (`git mv`):
  - `backend/schemas/{edit-groups.json,adjustments.schema.json,default-presets.json}` nach `schemas/`
  - `infra/lensfun/profiles.json` nach `schemas/lensfun-profiles.json`
- Modify:
  - alle `include_str!`-Pfade in `desktop/crates/lumen-core/src/**` (`presets.rs`, `profile_groups`-Modul, `lens_profile.rs`, Schema-Sync-Test)
  - Backend-Tests, die die Dateien lesen
  - `.dockerignore`, `frontend/Dockerfile` (Ausnahme und `COPY` für `edit-groups.json` entfernen)
  - `ci.sh` (Schritte `pnpm vectors` bei Zeile ~99 und `web-testids.sh` bei Zeile ~48 entfernen)
  - `CLAUDE.md`, `docs/06-roadmap.md` (N9-Zeile: Migration 017, Inhalt laut Spec)
- Delete: `frontend/scripts/vectors/`, `frontend/vitest.vectors.config.ts`, `frontend/golden/`, `scripts/web-testids.sh` (o. ä.), zugehörige `package.json`-Skripte

**Interfaces:**
- Produces: Pfade `schemas/*.json` für alle späteren Tasks. Vektor-Fixtures in `desktop/crates/lumen-core/tests/fixtures/` und Goldens in `tests-fixtures/goldens/` bleiben unverändert.

- [ ] **Step 1:** `git mv` und Pfade nachziehen. `grep -rn "backend/schemas\|infra/lensfun" --include=*.rs --include=*.py --include=*.ts --include=Dockerfile --include=*.sh .` ergibt nur Treffer in Doku-Historie (Specs und Pläne älterer Meilensteine).
- [ ] **Step 2:** Desktop auf testbox mit `make -C desktop ci`. Backend `pytest -q`, Frontend-Gates. Alles grün. `lumen-core`-Vektortests laufen weiter gegen die eingefrorenen Fixtures.
- [ ] **Step 3:** `CLAUDE.md` anpassen:
  - Abschnitt `lumen-core`: Orakel eingefroren, Rust ist die Wahrheit.
  - Schlüssel-Dateien-Tabelle: entfernte Web-Dateien raus, `schemas/` rein.
  - Gotchas zu Editor, WebGL, Garage, Feedback und Onboarding streichen bzw. als „entfernt in N9“ zusammenfassen.
- [ ] **Step 4:** Commit `refactor: schemas an Repo-Wurzel, TS-Orakel eingefroren, CI ohne Vektoren`.

### Task 9: `lumen-net` – Crate, Wire-Typen, anonyme Aufrufe

**Files:**
- Create:
  - `desktop/crates/lumen-net/{Cargo.toml,src/lib.rs,src/wire.rs,src/client.rs,src/worker.rs,src/error.rs}`
  - `desktop/crates/lumen-net/tests/{wire_fixtures.rs,client_local.rs,common/testserver.rs}`
- Modify: `desktop/Cargo.toml` (Member, `[workspace.dependencies]` `ureq`, `rustls` mit `ring`, Wurzelzertifikate), `desktop/deny.toml`, `desktop/Makefile` (`cargo deny check licenses bans advisories`)

**Interfaces:**
- Consumes: Fixtures `schemas/fixtures/marketplace/*.json`, `schemas/preset-wire.json` (per `include_str!` in Tests).
- Produces:
  - `wire::{Meta, Author, PresetSummary, PresetPage, PresetDownload, PublishRequest, ApiError}`: serde camelCase. `PresetDownload.body: serde_json::Value`, weil der Katalog die Version selbst prüft.
  - `ServerUrl::parse(&str) -> Result<ServerUrl, NetError>` mit der https-Regel aus Global Constraints.
  - `NetRequest`: `Meta`, `List { genre: Option<String>, sort: Sort, cursor: Option<String> }`, `Detail(Uuid)`, `Preview { id, url }`, `Download(Uuid)`, plus die Konto-Varianten aus Task 10.
  - `NetEvent`: `Meta(Result<Meta,NetError>)`, `Page`, `Detail`, `Preview { id, jpeg: Vec<u8> }`, `Downloaded(Result<PresetDownload,NetError>)` usw., jeweils mit `request_id: u64`.
  - `NetError`:
    - `Offline` mit „Marketplace nicht erreichbar.“
    - `Timeout` mit gleichem Text
    - `Server { code, message }`
    - `TooOld` mit „Bitte Lumen aktualisieren.“
    - `Invalid(String)`
  - `Net::spawn(server: ServerUrl) -> Net` startet Thread `lumen-net`. `Net::send(NetRequest) -> u64`, `Net::poll() -> Vec<NetEvent>`, `Net::cancel_all()`.
  - `client_version() -> semver::Version` aus `CARGO_PKG_VERSION` der App, injiziert per `Net::spawn`-Parameter.

- [ ] **Step 1: Tests schreiben.**
  - `wire_fixtures`: jede Fixture deserialisiert, Roundtrip-Schlüssel gleich.
  - `client_local` gegen `testserver` (std `TcpListener`-Thread, liefert Fixtures):
    - `liste_und_download`
    - `server_aus_offline_fehler`: Port geschlossen ergibt `Offline`
    - `zeitlimit`: Server antwortet nicht, Ergebnis `Timeout`, Testzeit mit Testhaken `__set_timeouts(connect, total)` auf 200 ms/500 ms
    - `fehler_json_wird_server_fehler`
    - `meta_min_version_zu_hoch_too_old`
    - `nur_https_ausser_loopback`
    - `cancel_all_liefert_keine_events_mehr`
- [ ] **Step 2:** FAIL erwartet (Crate fehlt).
- [ ] **Step 3:** Implementieren.
  - TLS: `rustls` mit `ring`, Wurzelzertifikate per `rustls-platform-verifier` oder `rustls-native-certs` (Builder wählt; begründen im Ledger).
  - `cargo deny check` grün. Neue Lizenzen nur als enge Ausnahme.
- [ ] **Step 4:** Auf testbox `cargo test -p lumen-net` und `make -C desktop deny`. PASS.
- [ ] **Step 5:** Commit `feat(desktop): Crate lumen-net mit anonymem Marketplace-Zugriff`.

### Task 10: `lumen-net` – Login (PKCE/Loopback), Schlüsselbund, Konto-Aufrufe

**Files:**
- Create: `desktop/crates/lumen-net/src/{auth.rs,pkce.rs,loopback.rs,token_store.rs,browser.rs}`, Tests `desktop/crates/lumen-net/tests/{auth_flow.rs,token_store.rs}`
- Modify: `desktop/crates/lumen-net/src/{lib.rs,worker.rs,wire.rs}`, `desktop/Cargo.toml` (`keyring` gepinnt, Features für Linux Secret Service sync und Windows nativ)

**Interfaces:**
- Produces:
  - `trait TokenStore { fn load(&self) -> Option<String>; fn save(&self, refresh: &str) -> Result<(), StoreError>; fn clear(&self); fn persistent(&self) -> bool; }`
  - Implementierungen `KeyringStore::new(server: &ServerUrl)` (Dienst `"lumen"`, Konto = Server-URL) und `MemoryStore`. `KeyringStore::open_or_memory(server) -> Box<dyn TokenStore>`.
  - `trait BrowserOpener { fn open(&self, url: &str) -> io::Result<()>; }` mit `SystemBrowser` (Linux `xdg-open`, Windows `ShellExecuteW`) und in Tests `FollowRedirect`, das den Authorize-Redirect selbst an den Loopback schickt.
  - `NetRequest`: `Login`, `Logout`, `Profile`, `SetHandle(String)`, `Publish { preset: PublishRequest, preview_jpeg: Vec<u8> }`, `Withdraw(Uuid)`, `Report { id, reason }`, `MyPublished`.
  - `NetEvent`: `LoginState(AccountState)` mit `AccountState { LoggedOut, LoggingIn, LoggedIn { display_name: Option<String>, persistent: bool } }`, `Published(Result<PresetSummary,NetError>)` usw.
  - Keycloak-Endpunkte aus `<server>/auth/realms/lumen/.well-known/openid-configuration`. Client-ID `lumen-desktop`, Scope `openid offline_access`.

- [ ] **Step 1: Tests schreiben** (Testserver spielt Keycloak und API).
  - `login_erfolgreich_speichert_refresh`
  - `falscher_state_abgelehnt_nichts_gespeichert`
  - `zweiter_callback_abgelehnt`
  - `timeout_5_min_gibt_port_frei` (Testhaken `__set_login_timeout`)
  - `loopback_bindet_nur_127_0_0_1`
  - `pkce_s256_challenge_korrekt` (RFC-7636-Anhang-B-Vektor)
  - `zwei_aufrufe_gleichzeitig_ein_refresh`: Testserver zählt Refreshes, 2 Publish-ähnliche Aufrufe mit abgelaufenem Access-Token ergeben 1
  - `refresh_abgelehnt_abgemeldet_hinweis`
  - `logout_widerruft_und_loescht`
  - `logout_offline_loescht_lokal_und_meldet`
  - `ohne_schluesselbund_memory_store_nicht_persistent`
  - `token_nie_in_debug_ausgabe`: `format!("{:?}")` von Zustand und Fehlern enthält das Token nicht
  - `publish_multipart_teile_preset_und_preview`
- [ ] **Step 2:** FAIL erwartet.
- [ ] **Step 3:** Implementieren.
  - Refresh serialisiert im Worker.
  - Loopback-Port laut Task-4-Ledger-Ergebnis: ephemer oder feste Liste 53682–53684.
  - Antwortseite: „Anmeldung abgeschlossen, du kannst zur App zurück.“
- [ ] **Step 4:** `cargo test -p lumen-net` und `make -C desktop deny` auf testbox. PASS.
- [ ] **Step 5:** Commit `feat(desktop): Login per PKCE/Loopback, Schluesselbund, Konto-Aufrufe in lumen-net`.

### Task 11: Katalog – Migration 003, Marketplace-Presets

**Files:**
- Create: `desktop/crates/lumen-catalog/migrations/003_marketplace.sql`, Tests `desktop/crates/lumen-catalog/tests/presets_marketplace.rs`
- Modify: `desktop/crates/lumen-catalog/src/{db.rs,presets.rs,catalog.rs,writer.rs}`, `desktop/app/lumen/src/catalog_bridge.rs`, `desktop/app/lumen/tests/common/fake_catalog.rs`, Schema-Snapshot

**Interfaces:**
- Produces:
  - `KNOWN_VERSION` 3. Spalten `author TEXT`, `remote_published_at INTEGER`, `downloaded_at INTEGER`. Unique-Index `presets_remote_marketplace` auf `remote_id WHERE origin = 'marketplace'`.
  - `PresetRow` mit `remote: Option<RemoteInfo { id: String, genre: Option<String>, description: Option<String>, author: Option<String>, published_at_ms: Option<i64>, downloaded_at_ms: Option<i64> }>`.
  - `Catalog::add_marketplace_preset(dl: MarketplacePreset) -> request id`. Ergebnis `CatalogEvent::MarketplacePresetAdded { result: Result<AddOutcome, String> }` mit `AddOutcome { Added { id, name }, AlreadyPresent { id } }`.
  - `MarketplacePreset { remote_id, name, genre, description, author, published_at_ms, schema_version: u32, body: serde_json::Value }`.
  - `Catalog::set_preset_remote(id: PresetId, remote_id: Option<String>)` mit Ereignis `PresetsChanged` (bestehend).
  - `schema_version > BODY_VERSION` wird als `Newer` gespeichert (bestehende Body-Zustände).

- [ ] **Step 1: Tests schreiben.**
  - `migration_2_nach_3_mit_sicherung`
  - `marketplace_neu_angelegt_mit_herkunft`
  - `gleiche_remote_id_zweimal_already_present`
  - `gleiche_remote_id_parallel_zwei_auftraege_ein_preset` (zwei Aufträge direkt hintereinander an den Writer)
  - `name_belegt_wird_name_2_dann_3`
  - `schema_version_2_als_newer`
  - `eigenes_preset_remote_id_setzen_und_loeschen`
  - Schema-Snapshot neu (`INSTA_UPDATE=always` einmal, Diff prüfen)
- [ ] **Step 2:** FAIL erwartet.
- [ ] **Step 3:** Implementieren. Ein `BEGIN IMMEDIATE` je Anlage. Name-Suffix `" (n)"`, n = 2, 3, … erstes freies. Bridge und Fake im selben Commit.
- [ ] **Step 4:** `cargo test -p lumen-catalog` und `cargo test -p lumen --test library_catalog` auf testbox. PASS.
- [ ] **Step 5:** Commit `feat(catalog): Migration 003, Presets aus dem Marketplace`.

### Task 12: App – NetPort, Einstellungen, Marketplace-Bereich (lesen, herunterladen)

**Files:**
- Create:
  - `desktop/app/lumen/src/net_bridge.rs` (`NetPort`, echte Implementierung über `lumen_net::Net`)
  - `desktop/app/lumen/src/marketplace/{mod.rs,state.rs,ui.rs,previews.rs}`
  - `desktop/app/lumen/tests/common/fake_net.rs`, `desktop/app/lumen/tests/marketplace_ui.rs`
- Modify: `desktop/app/lumen/src/{lib.rs,app.rs,settings.rs,strings.rs,commands.rs}`, `desktop/app/lumen/src/ui/{ids.rs,menubar.rs,toolbar.rs}`, `desktop/crates/lumen-core/src/editor/keys.rs` (falls Taste), `desktop/app/lumen/tests/ui_chrome.rs`

**Interfaces:**
- Consumes: `lumen_net` (Task 9), `Catalog::add_marketplace_preset` (Task 11).
- Produces:
  - `trait NetPort { fn send(&mut self, r: NetRequest) -> u64; fn poll(&mut self) -> Vec<NetEvent>; fn cancel_all(&mut self); }`. Netz-Thread startet erst beim ersten `send` (kein Netz beim Start).
  - `Settings.net.server: String`, Default `https://lumen.mr-development.de`.
  - Bereich `View::Marketplace`, Befehl `builtin.view.marketplace`, Test-IDs:
    - `marketplace-open`
    - `marketplace-grid`
    - `marketplace-card-{id}`
    - `marketplace-detail`
    - `marketplace-download`
    - `marketplace-sort-new` / `marketplace-sort-popular`
    - `marketplace-genre`
    - `marketplace-more`
    - `marketplace-error` mit `marketplace-retry`
    - `marketplace-too-old`
- Texte:
  - „Marketplace nicht erreichbar.“, „Erneut versuchen“
  - „Schon in deinen Presets.“
  - „Bitte Lumen aktualisieren.“
  - „Mit einer neueren Lumen-Version erstellt.“

- [ ] **Step 1: kittests gegen `FakeNet` und `FakeCatalog` schreiben.**
  - `start_sendet_keine_netzanfrage`
  - `marketplace_oeffnen_fragt_meta_dann_liste`
  - `offline_zeigt_fehler_und_retry_bibliothek_bleibt_bedienbar`
  - `herunterladen_legt_preset_an_und_meldet`
  - `zweites_herunterladen_schon_vorhanden`
  - `too_old_lesen_ja_veroeffentlichen_aus`
  - `sortierung_und_genre_senden_parameter`
  - `nachladen_mit_cursor`
  - `ui_chrome`: `editor-marketplace-link`-Verbot durch Test „Marketplace ist eigener Bereich“ ersetzen.
- [ ] **Step 2:** FAIL erwartet.
- [ ] **Step 3:** Implementieren.
  - Vorschaubilder dekodieren auf `lumen-thumb-io`-Muster (eigener kleiner Thread `lumen-mkt-img`), Texturen über bestehendes Budget.
  - Arbeit nur in `logic()`, `ui()` zeichnet nur.
- [ ] **Step 4:** `cargo test -p lumen` (betroffene Tests plus `strings_only`, `ui_ids`) auf testbox. PASS.
- [ ] **Step 5:** Commit `feat(app): Marketplace-Bereich mit Download`.

### Task 13: App – Konto-Leiste, Meine Presets, Melden

**Files:**
- Create: `desktop/app/lumen/src/marketplace/account.rs`, `desktop/app/lumen/tests/marketplace_account.rs`
- Modify: `desktop/app/lumen/src/marketplace/{state.rs,ui.rs}`, `strings.rs`, `ui/ids.rs`, `commands.rs`

**Interfaces:**
- Consumes: `NetRequest::{Login,Logout,Profile,MyPublished,Withdraw,Report}`, `AccountState` (Task 10), `Catalog::set_preset_remote` (Task 11).
- Produces:
  - Test-IDs `account-login`, `account-logout`, `account-name`, `account-not-persistent`, `my-published-list`, `my-published-withdraw-{id}`, `marketplace-report` mit Dialog `marketplace-report-reason`/`marketplace-report-send`.
  - Befehle `builtin.account.login`, `builtin.account.logout`.
- Texte:
  - „Anmelden“, „Abmelden“, „Angemeldet“ (ohne Handle)
  - „Anmeldung wird nicht gespeichert.“
  - „Bitte erneut anmelden.“
  - „Zurückziehen“
  - „Melden“

- [ ] **Step 1: Tests schreiben.**
  - `login_zeigt_name_oder_angemeldet_nie_email`: Fake-Profil ohne Handle, Token-Claim mit E-Mail wird nirgends angezeigt
  - `ohne_schluesselbund_hinweis`
  - `zurueckziehen_entfernt_aus_liste_und_loescht_remote_id`
  - `melden_nur_angemeldet`
  - `refresh_abgelehnt_zeigt_bitte_erneut_anmelden`
- [ ] **Step 2–4:** FAIL, implementieren, PASS (wie Task 12).
- [ ] **Step 5:** Commit `feat(app): Konto, eigene veroeffentlichte Presets, Melden`.

### Task 14: App – Veröffentlichen aus dem Preset-Dialog

**Files:**
- Create: `desktop/app/lumen/src/marketplace/publish.rs` (Formular und Ablauf), `desktop/app/lumen/src/marketplace/preview_render.rs` (Vorschau rendern und kodieren), Tests `desktop/app/lumen/tests/marketplace_publish.rs`, `desktop/crates/lumen-export/tests/preview_size.rs`
- Modify: `desktop/app/lumen/src/ui/preset_dialog.rs`, `export_worker.rs` (falls der Render dort hängt), `strings.rs`, `ui/ids.rs`

**Interfaces:**
- Consumes:
  - `ExportRenderer` (`lumen_gpu::export`) über den Export-Thread
  - `lumen_core::batch::batch_states` + `editor::defaults::batch_base_without_edit`
  - `lumen_export::{resize_to, encode}`
  - `NetRequest::{SetHandle, Publish}`
- Produces:
  - `fn encode_preview_under(rgba: &RgbaImage, limit: usize) -> Result<Vec<u8>, PreviewTooBig>` in `lumen-export`, Stufen exakt Q85 → Q75 → Q65 (1600 px) → 1280 px Q75.
  - `limit` = 1 MiB minus Größe des Teils `preset` minus 4 KiB Multipart-Reserve.
  - Test-IDs:
    - `preset-publish-open`
    - `preset-publish-genre`
    - `preset-publish-description`
    - `preset-publish-handle`
    - `preset-publish-consent`
    - `preset-publish-send`
    - `preset-publish-no-image`
    - `preset-published-at`
    - `preset-delete-public-warning-{id}`
  - `preset-update-private`: in N9 gegenstandslos (M7.3). Aus der ID-Liste streichen und im Ledger festhalten.
- Texte:
  - „Im Marketplace veröffentlichen…“
  - „Name im Marketplace“
  - „Das Vorschaubild wird öffentlich. Achte darauf, wer darauf zu sehen ist.“
  - „Wähle ein Bild für die Vorschau.“
  - „Vorschaubild zu groß.“
  - „Veröffentlicht am …“
  - „Die veröffentlichte Fassung bleibt im Marketplace. Zum Entfernen dort zurückziehen.“

- [ ] **Step 1: Tests schreiben.**
  - `preview_size`: synthetisches Rauschbild 6000×4000 ergibt ≤ `limit` und lange Kante ≤ 1600, ohne EXIF/XMP.
  - `preview_size`: Extrembild, das auch mit 1280 Q75 zu groß ist, ergibt `PreviewTooBig`.
  - kittests:
    - `knopf_aus_ohne_bild`
    - `nicht_angemeldet_startet_login`
    - `ohne_handle_feld_pflicht_und_set_handle_vor_publish`
    - `haken_pflicht`
    - `genre_und_beschreibung_pflicht_min_10`
    - `erfolg_setzt_remote_id_und_zeigt_datum`
    - `server_fehler_text_1zu1`
    - `damaged_oder_marketplace_preset_kein_publish`
    - `loeschen_veroeffentlicht_warnt`
  - `groups` im Request = Gruppen, die das Preset setzt (gleiche Ableitung wie der N7-Dialog).
- [ ] **Step 2:** FAIL erwartet.
- [ ] **Step 3:** Implementieren.
  - Vorschau-Render ohne Begleitdatei und ohne Katalogschreiben.
  - Quelle: offenes Editor-Bild, sonst fokussiertes Bibliotheksbild (voller Decode über den Export-Pfad).
- [ ] **Step 4:** Tests PASS auf testbox (GPU-Tests mit geteiltem Gerät `gpu_fuer_test`).
- [ ] **Step 5:** Commit `feat(app): Presets aus der App veroeffentlichen`.

### Task 15: Abschluss – Windows, Ende-zu-Ende, voller CI-Lauf, Doku

**Files:**
- Modify: `desktop/scripts/build-windows.sh` (`PFLICHT_TESTS` um `lumen-net`-Binaries und neue App-Tests), `desktop/.win-test/oem/install.bat` (falls Liste dort), `CLAUDE.md` (Desktop-Abschnitt N9, Aktueller Stand), `docs/arc42/desktop/*` (Kontext/Bausteine: `lumen-net`), `docs/06-roadmap.md`
- Create: `desktop/scripts/n9-e2e.sh`, `docs/superpowers/plans/2026-12-18-n9-ledger.md` (Messwerte und Ergebnisse)

- [ ] **Step 1: Ende-zu-Ende-Skript `n9-e2e.sh` (nur testbox).**
  - Backend und Keycloak per Dev-Compose und Migration hochfahren.
  - Testnutzer mit Handle anlegen.
  - `lumen-net`-Integrationstest `--ignored e2e_echter_stack` mit `LUMEN_SERVER_URL=http://127.0.0.1:<port>`:
    - Login über `FollowRedirect` mit Keycloak-Formular-Post
    - veröffentlichen
    - anonym listen und herunterladen
    - zurückziehen
    - abmelden
  - Danach `docker compose down` (ohne `-v`).
  - Laufzeit ins Ledger. Liegt sie unter 3 min: in `ci.sh` aufnehmen, sonst manuell.
- [ ] **Step 2:** Windows-Build und VM über `tb-win`. Ergebnis `GESAMT FAILED=0` erwartet.
- [ ] **Step 3: Voller `ci.sh` auf testbox.**
  - `ssh testbox "tb-run 'lumen:ci-n9 (cachytop)' -- bash -lc 'cd ~/work/lumen-n9 && CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 ./ci.sh'"`
  - Grün erwartet. Rote Leistungs-Gates nach der Messregel einmal wiederholen, nie lockern.
- [ ] **Step 4:** Doku nachziehen. Aufräumen auf testbox (`target/incremental`, Container), `df -h ~` ins Ledger.
- [ ] **Step 5:** Commit `docs: N9 Abschluss, Ledger, Windows/E2E`.
