# N9: Marketplace in der App, Server nur noch Marketplace und Download

Stand 2026-12-18, Brainstorming mit Manuel. Ersetzt für N9 die Abschnitte „lumen-net“ und „Server-Umbau“ in
`docs/superpowers/specs/2026-11-27-desktop-native-rust-design.md` (DS), wo sie sich widersprechen. Recherche:
fünf Bestandsberichte und eine Synthese (Konflikte W1–W17, im Text zitiert, wo sie eine Entscheidung tragen).

## Absicht

Die Desktop-App ist das Produkt. Der Server soll danach nur noch zwei Dinge tun:

1. einen **Preset-Marketplace** betreiben, den Web und App ohne Konto lesen und aus dem man ohne Konto herunterladen kann,
2. die **App zum Download** anbieten.

Alles andere fällt weg (Manuel 2026-12-18: „Marketplace und App-Download, Rest weg“). Der Web-Editor, die
Web-Bibliothek und die Bildablage verschwinden, damit der Server klein, billig im Betrieb und ohne Fotos oder
Bearbeitungen von Nutzern ist.

Prod-Stand (nur gelesen, 2026-12-18): `users` 0, `images` 0, `image_edits` 0, Presets privat/öffentlich 0, `feedbacks`
0, Alembic-Head `016_review_2026_11_r3`. Der destruktive Umbau verliert also keine Daten; Export-Fristen, Kopierskripte
für Vorschauen und Nutzerinformation entfallen.

## Entscheidungen von Manuel

| # | Frage | Entscheidung |
|---|---|---|
| M1 | Was bleibt auf dem Server | Marketplace und App-Download. Weg: Web-Editor, Web-Bibliothek, Upload, Garage, private Presets, Batch-Apply, Fork, Onboarding, Feedback (auch aus der App), Update-Check/`latest.json`. |
| M2 | Wer veröffentlicht | Jeder mit Konto (Keycloak, Registrierung offen). Meldungen, Auto-Hide, Sperren und Admin-Moderation bleiben. |
| M3 | Wo laufen Konto-Dinge | Im Web: Login, „Meine Presets“ (zurückziehen), Konto löschen, Datenexport, Melden, Admin (Nutzer, Meldungen). |
| M4 | Login in der App | Die App braucht für sich keinen Login. Für den Marketplace kann man sich optional anmelden. |
| M5 | Was in der App ein Konto braucht | Ansehen und Herunterladen: nein. Veröffentlichen, eigene Presets zurückziehen, Melden: ja. Konto löschen und Admin nur im Web. |
| M6 | Wie lange die App angemeldet bleibt | Lang, etwa 30 Tage: `offline_access` nur für den Client `lumen-desktop`, Token im OS-Schlüsselbund. |
| M7 | Vorschläge 1–8 aus dem Gespräch | Angenommen (siehe „Verhalten“, Punkte sind dort als „M7.n“ markiert). |
| M8 | Bauweise | Variante A: bestehendes Backend und Web verkleinern. |

## Ziele

- App: Marketplace-Bereich mit Liste, Detail, Vorschau, Download ohne Konto; optionaler Login; Veröffentlichen aus der
  App mit lokal gerendertem Vorschaubild; eigene veröffentlichte Presets zurückziehen; Melden.
- Server: Marketplace-API (lesen, herunterladen, veröffentlichen, zurückziehen, melden), Vorschaubilder in Postgres,
  Download-Zähler ohne personenbezogene Speicherung, `GET /api/v1/meta`, Download-Seite für die App.
- Web: Marketplace lesen, Download-Seite, Konto (Login, Meine Presets, Konto löschen, Export), Melden, Admin.
- Rückbau von allem, was M1 streicht, in Backend, Frontend, Infra und CI.

## Nicht-Ziele

- Kein Update-Check, kein `latest.json`, kein Selbst-Update (M1).
- Kein Feedback, weder im Web noch in der App (M1). Die Tabelle `feedbacks` und der Admin-Tab „Feedback“ fallen weg.
- Kein Veröffentlichen im Web. Das Web hat keinen Editor mehr, also auch keinen Weg zu einem Vorschaubild.
- Kein Bearbeiten veröffentlichter Presets (M7.3). Neue Fassung = zurückziehen und neu veröffentlichen.
- Keine Übernahme alter Web-Edits oder Server-Bilder in die App (DS:124; W7 erledigt sich, Prod ist leer).
- Keine Paketierung, kein Installer, keine Release-Builds: das ist N10. N9 baut nur die Seite und den Ablageort.
- Keine Plugin-Felder an Presets (`plugins`/`requiresPlugins`, PS:124-129): kommen mit N11b über eine neue
  `schemaVersion`.
- Kein Prod-Deploy ohne Manuels ausdrückliches Go. N9 liefert ein Runbook, deployt aber nicht selbst.

## Anti-Ziele (wäre ein Fehlschlag, auch wenn es technisch läuft)

- Die App funkt beim Start oder im Hintergrund nach Hause. Netz nur, wenn der Nutzer den Marketplace öffnet, sich
  anmeldet, herunterlädt, veröffentlicht, zurückzieht oder meldet.
- Ein Token liegt im Klartext auf der Platte (auch nicht in `settings.toml` oder Logs).
- Die App funktioniert ohne Server oder ohne Netz schlechter als heute (Bibliothek, Editor, Presets, Export).
- Eine Roh-IP oder ein rückrechenbarer IP-Hash landet in Postgres.
- Die Web-Oberfläche lockert die bestehende Härtung (ROPC, CSP, Realm-Härtung für `lumen-frontend`).

## Ansätze (Bauweise, M8)

- **A. Bestehendes Backend und Web verkleinern (gewählt).** FastAPI und React bleiben; Auth, Meldungen, Auto-Hide,
  Sperren, Admin, „Konto löschen“ mit frischer Anmeldung, Rate-Limit, Deploy und Sicherheits-Härtung bleiben wie
  getestet. Weg kommt, was M1 streicht; neu kommen Download, Vorschaubild in Postgres, Meta, Veröffentlichen aus der App,
  Download-Seite. Grund: fast alles Verbleibende existiert und ist gehärtet; Prod ist leer, der destruktive Umbau kostet
  nichts.
- **B. Neuer schlanker Server daneben.** Sauberer Code, aber Auth, Moderation, Löschablauf, Rate-Limit, Deploy und
  Härtung müssten neu entstehen. Viel teurer, neue Fehler in geprüften Teilen. Verworfen.
- **C. Wie A, Web ohne React (Jinja).** Weniger JavaScript, aber Web-Login, Admin und „Konto löschen“ neu. Verworfen,
  solange das React-Gerüst fertig ist.

Netz-Stack der App (meine Wahl, M7.8): **`ureq` (blockierend) mit `rustls`** auf eigenem Thread statt `reqwest` aus DS:368.
Grund: die App ist durchgehend thread-basiert mit `poll()` aus `logic()` und hat keine Async-Runtime (W11); `reqwest`
brächte tokio und hyper.

## Verhalten

### Marketplace lesen (Web und App, ohne Konto)

- Liste: Filter Genre, Sortierung `new` (Veröffentlichung absteigend) und `popular` (Download-Zähler absteigend, bei
  Gleichstand `new`), Cursor-Paginierung wie heute (`MAX_CURSOR_OFFSET` 10 000). Nur Status `public`.
- Detail: Name, Genre, Beschreibung, Autor (Anzeigename wie heute), Veröffentlichungsdatum, Download-Zähler,
  Vorschaubild, welche Gruppen das Preset setzt (aus `edit-groups.json`).
- Vorschaubild über eine stabile öffentliche URL mit langem Cache (siehe Server).
- **M7.6**: Presets mit Status `hidden` oder `withdrawn` erscheinen weder in Liste, Detail noch Download (404).
  Bereits heruntergeladene Kopien in der App bleiben unverändert.

### Herunterladen (Web und App, ohne Konto)

- `GET /api/v1/marketplace/presets/{id}/download` liefert den Preset-Inhalt (Wire-Format unten).
- Web: Knopf „Als YAML herunterladen“ (gleiches `lumenProfile: 1`-Format wie der App-Import). Damit braucht das Web
  keinen Editor und der Nutzer kann die Datei in der App importieren.
- App: Knopf „Herunterladen“ legt das Preset im lokalen Katalog an, `origin = 'marketplace'`, `remote_id` = Server-ID,
  dazu Genre, Beschreibung, Autor, Zeitpunkt.
- **M7.4**: Dieselbe `remote_id` noch einmal herunterladen legt kein zweites Preset an; die App sagt „Schon in deinen
  Presets.“ und wählt es aus. Gleicher Name, aber andere Herkunft: Name wird „<Name> (2)“, „(3)“ … (erste freie Zahl).
- **M7.5**: Gezählt wird höchstens einmal pro Preset, Client-Hash und UTC-Tag (siehe `preset_downloads`).
- `schemaVersion` des Downloads größer als die eigene: die App legt das Preset als `Newer` an (N7-Body-Zustand, nicht
  anwendbar, Hinweis „Mit einer neueren Lumen-Version erstellt.“). Kein stilles Verwerfen von Feldern.

### Konto in der App (optional, M4–M6)

- Anmelden: OAuth2 Authorization Code + PKCE S256 über den System-Browser, Redirect auf Loopback
  `http://127.0.0.1:<port>/callback` (RFC 8252). Der Loopback-Server bindet nur an `127.0.0.1`, prüft `state`, nimmt
  genau einen Callback an, antwortet mit einer kurzen Seite „Anmeldung abgeschlossen, du kannst zur App zurück.“ und
  schließt sich. Abbruch nach 5 Minuten ohne Callback.
- Scope `openid offline_access`. Der Offline-Refresh-Token liegt im OS-Schlüsselbund (`keyring`: Linux Secret Service,
  Windows Credential Manager), Eintrag je Server-URL. Access-Token nur im Speicher.
- **M7.1**: Gibt es keinen Schlüsselbund (z. B. Linux ohne Secret Service), hält die App den Token nur im Speicher und
  zeigt „Anmeldung wird nicht gespeichert.“ Nie Klartext auf der Platte.
- **M7.2**: Abmelden widerruft den Token bei Keycloak (Revocation-Endpunkt) und löscht den Schlüsselbund-Eintrag.
  Scheitert der Widerruf (offline), wird trotzdem lokal gelöscht und das gemeldet.
- Refresh-Token-Rotation (`refreshTokenMaxReuse: 0`): genau ein Refresh gleichzeitig, serialisiert im Thread
  `lumen-net`. Ein abgelehnter Refresh = abgemeldet, Hinweis „Bitte erneut anmelden.“.
- Die App zeigt den Anzeigenamen des Kontos und „Abmelden“ im Marketplace-Bereich.

### Veröffentlichen aus der App (mit Konto)

- Im Preset-Dialog bei eigenen Presets (`origin` `own` oder `yaml`, Body-Zustand `Ok`): „Im Marketplace
  veröffentlichen…“. Nicht angemeldet: der Knopf startet die Anmeldung.
- Formular: Name (vorbelegt), Genre (Pflicht, Liste wie heute), Beschreibung (Pflicht, mindestens 10 Zeichen, wie
  heute `PresetIn._check_public_required_fields`), Autorenname (Handle, siehe unten), Hinweis „Das
  Vorschaubild wird öffentlich. Achte darauf, wer darauf zu sehen ist.“ mit Pflicht-Haken.
- Vorschaubild: das aktive Bild (Editor offen: dieses; sonst das fokussierte Bild der Bibliothek), entwickelt mit
  **Basis ohne Edit + Preset mit allen Gruppen** (`batch_base_without_edit` + `batch_states`, wie Batch-Apply auf ein
  unbearbeitetes Bild), gerendert über `ExportRenderer`, lange Kante 1600 px, sRGB-JPEG ohne EXIF/XMP/ICC-Metadaten
  außer sRGB-Tag. Ohne aktives Bild: Knopf aus, Hinweis „Wähle ein Bild für die Vorschau.“
- Größe: Gesamt-Request ≤ 1 MiB (globales Body-Limit bleibt). Die App kodiert mit Qualität 85, dann 75, dann 65; passt
  es immer noch nicht, lange Kante 1280 px mit 75. Danach Fehler „Vorschaubild zu groß.“ (praktisch nie).
- Autorenname (meine Wahl): Veröffentlichen braucht einen Handle (`users.handle`). Fehlt er, zeigt das Formular ein
  Feld „Name im Marketplace“ und setzt ihn über `PATCH /api/v1/auth/me/profile` (gleiche Regeln wie das Web-Profil). Nie
  E-Mail oder `preferred_username` (ist wegen `registrationEmailAsUsername` die E-Mail) als Autor oder in der
  Konto-Leiste; ohne Handle zeigt die Konto-Leiste „Angemeldet“.
- `groups`: die App schickt mit, welche Gruppen das Preset setzt (aus `lumen-core`, wie der Preset-Dialog sie heute
  ableitet). Der Server prüft nur, dass jeder Wert ein bekannter Gruppenschlüssel ist (Konstante im Backend, ein
  pytest gleicht sie mit `schemas/edit-groups.json` ab) und speichert sie in `presets.groups text[]`. So braucht das
  Backend-Image die JSON nicht (meine Wahl).
- Server antwortet mit der neuen ID; die App speichert `remote_id` am lokalen Preset (Herkunft bleibt `own`) und zeigt
  „Veröffentlicht“.
- **M7.3**: Veröffentlichte Presets sind unveränderlich. Ändert der Nutzer das lokale Preset später, bleibt die
  veröffentlichte Fassung; der Dialog zeigt „Veröffentlichte Fassung weicht ab“ nicht (YAGNI) — nur „Veröffentlicht am …“.
- Fehlertexte vom Server (Sperre, Kontingent, Rate-Limit, Name doppelt) werden 1:1 auf Deutsch angezeigt.

### Zurückziehen (App und Web, mit Konto)

- App: Marketplace-Bereich „Meine veröffentlichten Presets“ (aus `GET /api/v1/auth/me/published-presets`) mit
  „Zurückziehen“. Web: dieselbe Liste unter „Konto“.
- Zurückziehen geht aus `public` und aus `hidden` (meine Wahl). Aus `hidden` greift dieselbe Sperr-Logik wie heute
  beim Löschen eines auto-versteckten Presets (`pin_publish_block`, `publish_block_floor`, `moderation.py`), damit
  „versteckt → zurückziehen → neu veröffentlichen“ keine Meldungen umgeht. `withdrawn` ist endgültig: der Admin kann es
  nicht wieder freigeben; offene Meldungen dazu gelten als erledigt.
- Zurückziehen setzt `status = 'withdrawn'`. Das Preset verschwindet aus Liste/Detail/Download; der Name wird für das
  Konto wieder frei. Die lokale `remote_id` am eigenen Preset wird gelöscht.
- Lokales Preset löschen, das veröffentlicht ist (N7-Test-ID `preset-delete-public-warning-*`): Hinweis „Die
  veröffentlichte Fassung bleibt im Marketplace. Zum Entfernen dort zurückziehen.“ Löschen zieht nicht automatisch
  zurück.

### Melden (App und Web, mit Konto)

- Wie heute: Grund aus fester Liste, Kontoalter ≥ `REPORT_MIN_ACCOUNT_AGE_HOURS`, eine Meldung pro Konto und Preset,
  Auto-Hide bei 3 Meldungen setzt `status = 'hidden'` (statt heute `visibility = 'private'`, W5). Sperr-Logik aus 012/016
  (`publish_blocked_until`, `publish_block_floor`) unverändert, angewandt auf `hidden`.
- Admin (Web, Tab „Meldungen“): wieder freigeben (`public`), dauerhaft verstecken (`hidden` bleibt), Autor sperren —
  wie heute, nur auf `status` umgestellt.

### Download-Seite (Web, ohne Konto)

- Route `/download`, verlinkt aus Kopf und Startseite. Zeigt je Plattform (Linux, Windows) die aktuelle Version,
  Dateiname, Größe, SHA-256 und den Hinweis zu SmartScreen (Windows unsigniert, DS:405).
- Quelle: `releases.json` im Ablageort (Format unten). Fehlt die Datei oder ist sie leer: „Noch keine Version
  verfügbar.“ — Zustand nach N9, bis N10 die ersten Builds ablegt.
- Ablageort: Host-Ordner `/srv/lumen/releases/` read-only in den `lumen-web`-Container gemountet und von dessen nginx
  unter `/downloads/` ausgeliefert (meine Wahl; die Cluster-Caddy-Datei bleibt unberührt, `lumen-web` ist schon der
  einzige Dienst im `caddy-proxy`-Netz). Dateinamen enthalten die Version, `Cache-Control` lang; `releases.json` kurz.

### Startseite und übrige Web-Seiten

- Landing neu: was Lumen ist (Desktop-RAW-Entwickler für Linux und Windows), Links zu Download und Marketplace. Keine
  „RAW im Browser“-Texte mehr (SEO-Texte, Manifest, Titel).
- Bleiben: Login, Register, Callback, Datenschutz (angepasst: anonymer Download mit Tageshash, App-Login, Vorschaubilder
  öffentlich, keine Fotos mehr auf dem Server), Impressum, 404, Matomo wie heute.

## Server

### Wire-Format Preset (geteilt mit der App)

```json
{
  "id": "uuid",
  "name": "string, 1..80",
  "genre": "string|null",
  "description": "string|null",
  "author": { "displayName": "string" },
  "publishedAt": "RFC 3339",
  "downloads": 0,
  "schemaVersion": 1,
  "groups": ["tone", "color"],
  "previewUrl": "/api/v1/marketplace/presets/{id}/preview.jpg?v=<sha256[0..16]>",
  "body": { "adjustments": {}, "masks": [], "geometry": null }
}
```

- `body` hat genau die Form von `lumen_core::presets::PresetBody` (Felder wie die heutigen Spalten `adjustments`,
  `masks`, `geometry`). Liste und Detail liefern **kein** `body`; nur der Download.
- `schemaVersion` 1 = heutiger Stand inkl. N5-Felder. Gemeinsame Konstante `presetSchemaVersion` in
  `schemas/preset-wire.json` (siehe Schemas) und `GET /api/v1/meta`.
- Server nimmt beim Veröffentlichen nur `schemaVersion` ≤ seiner eigenen an (sonst 422 `schema_too_new`, Text „Der
  Server kennt dieses Preset-Format noch nicht.“). Validierung für Version 1 über die bestehenden Pydantic-Modelle
  (`extra="forbid"`).
- camelCase wie das bestehende Wireformat.

### Endpunkte (Präfix `/api/v1`)

| Methode | Pfad | Konto | Inhalt |
|---|---|---|---|
| GET | `/meta` | nein | `{ "apiVersion": 1, "presetSchemaVersion": 1, "minClientVersion": "0.1.0" }` |
| GET | `/marketplace/presets` | nein | Liste (ohne `body`), Filter/Sortierung/Cursor wie heute |
| GET | `/marketplace/presets/{id}` | nein | Detail (ohne `body`) |
| GET | `/marketplace/presets/{id}/preview.jpg` | nein | JPEG aus `preset_previews`, `Cache-Control: public, max-age=31536000, immutable`, `ETag` = SHA-256 |
| GET | `/marketplace/presets/{id}/download` | nein | Preset mit `body`, zählt Download |
| POST | `/marketplace/presets` | ja | Multipart: Teil `preset` (JSON: `name`, `genre`, `description`, `schemaVersion`, `groups`, `body`; Beispiel `schemas/fixtures/marketplace/publish-request.json`), Teil `preview` (JPEG). 201 + Detail |
| DELETE | `/marketplace/presets/{id}` | ja, Autor | Zurückziehen (`withdrawn`), 204 |
| POST | `/marketplace/presets/{id}/report` | ja | wie heute |
| GET | `/auth/me`, `/auth/me/profile` (auch PATCH), `/auth/me/published-presets`, `/auth/me/export` | ja | wie heute, ohne Bild-/Edit-Anteile; `published-presets` nur `public`+`hidden` |
| DELETE | `/auth/me` | ja, frische Anmeldung | wie heute, ohne Storage-Purge |
| — | Admin-Routen | Admin | Nutzer, Meldungen, Stats (ohne Bilder/Feedback; dazu Downloads gesamt/heute, Presets je Status) |

- `minClientVersion`: App unterhalb → Marketplace zeigt „Bitte Lumen aktualisieren.“ mit Link zur Download-Seite,
  Lesen bleibt möglich, Veröffentlichen gesperrt. Die App fragt `/meta` nur beim Öffnen des Marketplace-Bereichs.
- Rate-Limits (slowapi, Redis wie heute): Download 60/min je IP, Vorschau 300/min je IP, Liste/Detail Standard,
  Veröffentlichen 10/h je Konto, Melden wie heute. Kontingent `MAX_USER_PRESETS` (500) zählt `public`+`hidden`.
- Veröffentlichen: Name eindeutig je Konto unter `public`+`hidden` (409 „Du hast schon ein Preset mit diesem
  Namen.“). Gesperrtes Konto: 403 wie heute.
- Vorschau beim Veröffentlichen: nur JPEG (Magic Bytes), Dekodieren und Neu-Kodieren ausschließlich über den
  Subprozess `image_decode.py` (Audit 2026-11, gleiche Limits), max. 1600 px lange Kante, ohne Metadaten. Neu ist nur
  die Quelle (Upload statt eigenes Original).
- Body-Limit global 1 MiB bleibt (W6 durch App-Seite gelöst).

### Download-Zählung

- `preset_downloads(preset_id, client_hash, day)`, Primärschlüssel über alle drei. `client_hash` = SHA-256(IP ‖
  Tagessalz), 32 Byte. Einfügen mit `ON CONFLICT DO NOTHING`; nur bei echtem Einfügen `presets.download_count + 1`
  in derselben Transaktion.
- Tagessalz: 32 Zufallsbytes je UTC-Tag in Redis (`SET NX` mit TTL 26 h), nie in Postgres, nie auf Platte
  geschrieben durch Lumen. Ohne Redis (Dev/Tests, `memory://`): Salt im Prozessspeicher. 4 Uvicorn-Worker teilen den
  Salt über Redis.
- Zeilen älter als 2 Tage löscht der Janitor (Zähler bleibt in `download_count`).

### Migration `017_desktop_split`

W1: die Roadmap sagt 015, das ist vergeben; Head ist 016, also 017. Nicht umkehrbar (`downgrade` wirft).

- Löschen: Tabellen `images`, `image_edits`, `storage_purges`, `preset_applies`, `feedbacks`.
- `presets`: **alle** Zeilen löschen (meine Wahl: öffentliche Vorschauen liegen in Garage und lassen sich in Alembic
  nicht kopieren; Prod ist leer). Damit bleibt `previewUrl` im Wire-Format nie `null`. Der Migrationstest mit Daten aus
  016 prüft genau das: danach keine Presets, keine Bilder, Nutzer und Sperrspalten erhalten; `visibility` → `status` (`public`/`hidden`/`withdrawn`, Check-Constraint);
  `adjustments`/`masks`/`geometry` → eine Spalte `body` JSONB plus `schema_version` int (1);
  `preview_image_id`, `preview_key`, `apply_count` weg; `download_count` int und `groups text[]` dazu. Unique `(user_id, name)` wird ein
  partieller Unique-Index `WHERE status <> 'withdrawn'`.
- Neu: `preset_previews(preset_id PK/FK cascade, jpeg bytea, sha256 bytea(32), width int, height int, created_at)`,
  `preset_downloads` wie oben (FK cascade).
- `users`: Spalten, die nur Bildern/Kontingenten dienen, entfernen (Builder prüft das Modell).
- Bleiben: `users`, `preset_reports`, `keycloak_deletions`, `account_tombstones`, Sperrspalten.

### Rückbau Backend

`routers/images.py`, `routers/feedback.py`, privates CRUD und Batch-Apply in `routers/presets.py` (Datei fällt weg),
Fork/Apply in `marketplace.py`, `storage.py`, `s3_presign.py`, Bild-Vorschauen in `previews.py` (Preset-Vorschau aus
Upload bleibt), S3-Teile des Janitors, `profile_groups.py`/`merge_edit_state` (nur noch Batch), JIT-Default-Presets in
`auth.py` (Server legt keine Presets mehr an), Bildanteile in `/me/export`, Admin-Stats und `DELETE /me`,
Kontingente für Bilder, `test_batch_vectors.py` samt Fixture-Pflicht (der Desktop-Batch ist seit N7 lokal; das
Drift-Gate verliert seinen Gegenpart). Garage aus pytest-conftest (testcontainers).

### Keycloak

- Neuer Client `lumen-desktop` in Dev- und Prod-Realm: public, Standard-Flow, PKCE S256 Pflicht, keine
  Direct-Access-Grants (`kc_assert_no_ropc` bleibt grün), Redirect `http://127.0.0.1/*` bzw. die Form, die Keycloak
  26.8 für Loopback mit beliebigem Port akzeptiert (Builder prüft per Test; Rückfall feste Portliste 53682–53684),
  Audience-Mapper `included.custom.audience: lumen-api`, optionaler Client-Scope `offline_access`.
- **M6 ohne die Web-Härtung zu lockern**: `offline_access` kommt als Rolle zurück in `default-roles-lumen` (sonst
  bekommt niemand Offline-Tokens), aber `lumen-frontend` verliert den optionalen Client-Scope `offline_access`; nur
  `lumen-desktop` hat ihn. Realm: `offlineSessionIdleTimeout` 30 Tage, `offlineSessionMaxLifespanEnabled` an,
  `offlineSessionMaxLifespan` 90 Tage. `deploy.sh` legt `lumen-desktop` create-or-update an (Muster `lumen-admin`),
  ersetzt Zeile 320 durch die Scope-Regel und prüft beides nach dem Setzen (wie die Flags von `lumen-admin`).
  `deployment/tests/test-kc-realm.sh` prüft: `lumen-frontend` kann kein `offline_access` anfordern, `lumen-desktop` schon.
- Backend prüft weiter nur `aud` = `lumen-api` (kein `azp`); Tokens beider Clients sind gleichwertig.

### Infra-Rückbau

Garage aus Prod- und Dev-Compose, Caddy-Matcher `@s3`, nginx `/lumen-images`, CSP (`'wasm-unsafe-eval'` und S3-Origin
weg; CSP-Test und `check-live-headers.sh` gemeinsam), Backup-Klasse `bucket`, S3-Schritte in `deploy.sh`
(Backfills, MinIO-Migration), Janitor-S3-Schritte. Neu: Mount `/srv/lumen/releases` read-only in `lumen-web`, nginx
`location /downloads/`. Das Löschen der Prod-Garage-Volumes ist ein Schritt im Runbook für Manuel, nicht Teil des Codes.

## Web (Frontend)

- Bleiben/neu: Landing (neu), Marketplace (Liste, Detail-Modal, YAML-Download, Melden), Download (neu), Account (Profil,
  Meine Presets mit Zurückziehen, Export, Konto löschen), Admin (Nutzer, Meldungen), Login/Register/Callback,
  Datenschutz, Impressum, NotFound.
- Weg: `src/editor/`, `src/library/`, `src/onboarding/`, Seiten Editor, Library, BatchApplyModal, MarketplaceIntro
  (falls nur Editor-Einstieg), FeedbackDialog, Consent/Face-Detection, Service-Worker, Abhängigkeiten nur für den Editor
  (libraw-wasm, TF.js, mediapipe-Shim, yaml nur falls nicht für den YAML-Download gebraucht).
- Die 8 hart verdrahteten `/editor`-Ziele zeigen auf `/marketplace` bzw. `/` (Synthese §2).
- YAML-Download im Web: serialisiert mit dem bestehenden Format `lumenProfile: 1` (Logik aus `profileYaml.ts`
  übernehmen, bevor `src/editor/` fällt).

## App (`desktop/`)

### Crate `lumen-net`

- Ohne egui, ohne GPU, ohne Katalog. Abhängigkeiten: `ureq` (rustls, Provider `ring`), Wurzelzertifikate aus dem
  Betriebssystem (`rustls-platform-verifier` oder `rustls-native-certs`; nicht `webpki-roots` wegen CDLA-Lizenz, W12),
  `keyring` (Linux Secret Service, Windows Credential Manager), `serde`, `sha2`/`base64` für PKCE, Browser öffnen über
  `open` oder eigenes `xdg-open`/`ShellExecuteW`. Jede neue Lizenz in `desktop/deny.toml` nur als enge Ausnahme;
  `make deny` bekommt zusätzlich `advisories` (Lieferkette TLS/HTTP).
- Thread `lumen-net` (einziger Netz-Thread, Aufträge per Kanal, Antworten als Ereignisse, App liest per `poll()` aus
  `logic()`), Kurzläufer `lumen-net-login` für den Loopback-Server. Zeitlimits: Verbinden 10 s, gesamt 30 s (Veröffentlichen 120 s, Final-Review), Abbruch
  beim Schließen des Bereichs.
- Server-URL: `settings.toml` `[net] server` (Standard `https://lumen.mr-development.de`), Umgebungsvariable
  `LUMEN_SERVER_URL` für Tests. Nur `https`, außer `http://127.0.0.1`/`localhost` (Tests).
- Port `NetPort` für die App, Attrappe `FakeNet` für kittests (Muster `CatalogPort`/`FakeCatalog`).
- Serde-Typen für das Wire-Format mit festen JSON-Beispielen (siehe Schemas) als Vertragstest.

### Katalog

- Migration `003_marketplace.sql` (`KNOWN_VERSION` 3): Spalten aus 002 (`remote_id`, `genre`, `description`) werden
  benutzt; neu `author`, `remote_published_at`, `downloaded_at`; Unique-Index auf `remote_id` für `origin =
  'marketplace'`; eigene veröffentlichte Presets tragen `remote_id` bei `origin = 'own'|'yaml'`.
- `PresetRow`, `create`, `list` lesen/schreiben die Spalten. Neue Writer-Methoden für „aus Marketplace anlegen“
  (Dublettenregel M7.4 in einer Transaktion) und „`remote_id` setzen/löschen“. Projektregel: jede neue
  `Catalog`-Methode bzw. `CatalogEvent`-Variante erweitert im selben Commit `catalog_bridge.rs` und
  `tests/common/fake_catalog.rs`.

### UI

- Hauptbereich **Marketplace** neben Bibliothek und Editor (DS:389). Liste als Raster mit Vorschaubildern (Texturen
  über bestehende LRU), Filter Genre, Sortierung Neu/Beliebt, Nachladen am Ende, Detail mit großem Vorschaubild und
  „Herunterladen“, „Melden“ (angemeldet). Konto-Leiste: „Anmelden“ bzw. Anzeigename + „Abmelden“, Hinweis bei
  fehlendem Schlüsselbund. Abschnitt „Meine veröffentlichten Presets“ mit „Zurückziehen“.
- Offline/Fehler: „Marketplace nicht erreichbar.“ mit „Erneut versuchen“; die übrige App bleibt unberührt.
- Preset-Dialog: „Im Marketplace veröffentlichen…“ (siehe Verhalten), Marketplace-Herkunft sichtbar (Autor, Datum).
  Vertagte N7-Test-IDs (`preset-delete-public-warning-*`, `preset-update-private`) werden umgesetzt oder, wo durch M7.3
  gegenstandslos, aus der ID-Liste gestrichen (Builder entscheidet je ID, im Ledger).
- Alle Aktionen als `builtin.*`-Befehle über den `CommandBus`, Texte in `strings.rs`, Test-IDs in `ui/ids.rs`
  (Desktop-IDs, keine Web-Entsprechung mehr nötig, siehe Orakel).
- Der Test, der `editor-marketplace-link` verbietet (`app/lumen/tests/ui_chrome.rs`), wird an den neuen Bereich angepasst.

## Schemas und Orakel (M7.8)

- `backend/schemas/{edit-groups.json, adjustments.schema.json, default-presets.json}` und `infra/lensfun/profiles.json`
  ziehen nach `schemas/` an der Repo-Wurzel (DS:186-188). `include_str!`-Pfade in `lumen-core` und die Sync-Tests
  folgen. Das Backend braucht nach dem Rückbau keine dieser Dateien mehr zur Laufzeit (nur Tests lesen sie aus dem Repo);
  Frontend-Dockerfile und `.dockerignore`-Ausnahme entfallen, wenn das Web sie nicht mehr importiert. Braucht die
  Marketplace-Detailansicht `edit-groups.json` (Gruppen anzeigen), liefert der Server `groups` fertig im Wire-Format.
- Neu `schemas/preset-wire.json` (Konstante `presetSchemaVersion`) und `schemas/fixtures/marketplace/*.json` (Liste,
  Detail, Download, Meta, Fehler). pytest prüft Server-Antworten gegen diese Beispiele, Rust-Tests deserialisieren sie.
- **TS-Orakel einfrieren**: Vektoren in `lumen-core/tests/fixtures/` und Goldens in `tests-fixtures/goldens/` bleiben
  als Dateien; `frontend/scripts/vectors/`, `frontend/golden/` und die Gates `pnpm vectors` (`ci.sh:99`) und
  `web-testids.sh` (`ci.sh:48`) fallen weg. Ab N9 ist Rust die Wahrheit; neue Logik bekommt Rust-Tests statt Vektoren.
  `lumen-core` behält `tests/fixture_budget.rs`.
- Projekt-CLAUDE.md und Roadmap nachziehen (Orakel, `schemas/`, Migration 017 statt 015, N9-Zeile).

## Tests und Gates

- Backend: pytest für jeden neuen und geänderten Endpunkt, Migration 017 auf einer DB mit Daten aus 016 (private und
  öffentliche Presets, Bilder, Feedback) und leer; Download-Zählung (zweimal gleiche IP am Tag = 1, anderer Tag = 2,
  Salt nie in Postgres); Auto-Hide → `hidden`; Zurückziehen gibt den Namen frei; Upload: Nicht-JPEG 415, zu groß 413,
  `schema_too_new` 422; ROPC-Prüfung und Offline-Scope-Prüfung in `deployment/tests`.
- Desktop: Vertragstests gegen die Fixtures; `lumen-net` gegen einen lokalen Testserver (Thread mit kleinem HTTP-Server
  im Test, keine echte Keycloak-Instanz nötig) für Liste, Download, Fehler, Zeitlimit, PKCE-Callback mit falschem
  `state`, zweitem Callback, Abbruch; Schlüsselbund hinter einem Trait mit Attrappe; Katalog-Migration 003 + Dublettenregel;
  kittests der UI gegen `FakeNet`; Windows-VM-Lauf wie bisher (neue Testbinaries in `PFLICHT_TESTS`).
- Ein Ende-zu-Ende-Test (App-Crate gegen echtes Backend in testcontainers inkl. Keycloak-Login per Loopback mit einem
  Browser-Ersatz, der den Redirect folgt) läuft auf testbox als eigener Schritt; Builder entscheidet, ob in `ci.sh`
  oder als manuelles Skript, abhängig von der Laufzeit.
- `ci.sh`: Frontend-Gates ohne Vektoren/Testid-Abgleich, Backend ohne Garage, Desktop mit `make deny` inkl. Advisories.
  Bestehende Leistungs-Gates unverändert, nicht lockern.

## Lieferung

- Branch `feat/n9-marketplace`, ein PR. Zwei Stränge parallel nach einem ersten Schritt, der Wire-Format, Fixtures,
  `schemas/`-Umzug und Meta festlegt: (1) Server + Web + Infra, (2) `lumen-net` + Katalog + App-UI. Die Fixtures sind
  die Naht.
- Runbook `docs/security/` oder `deployment/` für den Prod-Schritt: Backup, Deploy, Migration 017, Keycloak-Client und
  Scope-Regel, Releases-Ordner anlegen, Garage stoppen, Volumes erst nach Manuels Freigabe löschen.

## Dem Builder überlassen

- Paket- und Modulschnitt in `lumen-net`, Namen der Ereignisse, genaue Raster-Gestaltung des Marketplace-Bereichs.
- Wahl zwischen `rustls-platform-verifier` und `rustls-native-certs`, sofern Lizenz und Windows-Build passen.
- Ob `keyring` direkt oder hinter eigenem Trait mit eigener Windows-Implementierung (falls `keyring` Lizenz/Größe stört).
- Loopback-Port-Form gegen Keycloak 26.8 (prüfen, Rückfall feste Portliste).
- Format von `releases.json`, solange es Version, Plattform, Dateiname, Größe, SHA-256 und Datum trägt.
- Ob der Ende-zu-Ende-Test in `ci.sh` läuft.
