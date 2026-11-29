# Sicherheits-Audit Lumen (2026-11-28)

## Zusammenfassung

Die Sicherheit von Lumen ist insgesamt solide. Die Zugriffskontrolle ist durchgängig umgesetzt. 120 dynamische Angriffsversuche zwischen zwei Benutzerkonten haben keinen Zugriff auf fremde Bilder, Presets oder Bearbeitungsstände ergeben. Admin-Funktionen sind korrekt abgeschottet. JWT-Prüfung, Pre-Signed-Upload, CSP, TLS und Netztrennung sind sauber gebaut.

Die ernsten Lücken liegen woanders: in einer veralteten Bildbibliothek (Pillow 12.2.0), im **Betrieb** (Janitor läuft nicht, es gibt kein Offsite-Backup) und in zwei Geschäftslogik-Lücken (Moderation, Speicherkontingent).

Bestätigte Befunde, nach Zusammenführung von Dubletten:

| Schwere | Anzahl |
|---|---|
| Kritisch | 0 |
| Hoch | 1 |
| Mittel | 5 |
| Niedrig | 3 |

Dazu kommen 33 niedrige oder informative Hinweise, die nicht gegengeprüft wurden.

**Die 3 wichtigsten Maßnahmen:**
1. **Pillow auf ≥ 13.0.0 anheben** und neu deployen. Ein präpariertes JPEG bringt einen API-Worker reproduzierbar zum Absturz (Heap-Korruption).
2. **Janitor-Cron einrichten** (alle 5 min). Ohne ihn laufen keine Aufbewahrungsfristen ab, Lösch-Nacharbeiten werden nicht wiederholt und hängende Uploads werden nicht aufgeräumt.
3. **Offsite-Backup einrichten** (`BACKUP_REMOTE`, möglichst unveränderlich) und die Passphrase offline sichern. Heute liegen Daten, Backups und Schlüssel auf demselben Server, und die Datenschutzerklärung behauptet etwas anderes.

## Umfang und Methode

| Bereich | Vorgehen |
|---|---|
| **Extern (Black-Box, Prod)** | Gegen `https://lumen.mr-development.de` ohne Konto, mit wenigen Requests (insgesamt unter 150). Geprüft: TLS, Security-Header, CSP, CORS, Methoden, versteckte Pfade, Schema-Offenlegung, S3-Zugriff, unauthentifizierte API-Routen, JWT-Fälschungen, Keycloak-Endpunkte (Discovery, PKCE, redirect_uri, ROPC, Admin-Konsole). |
| **Dynamisch (Testbox)** | Eigener Dev-Stack (`lumen-audit`: Postgres 16, Keycloak 26.8.1, Garage v1.3.1, Rate-Limit an) über `tb-run`. 2 Läufe mit 120 Prüfungen: IDOR/BOLA, Mass Assignment, Admin-Rechte, Marketplace, Upload-Policy, Pagination, DELETE /me, Auto-Hide. Danach vollständig aufgeräumt (`down -v` nur für `lumen-audit`, keine Reste). |
| **Intern (White-Box)** | Code-Review von backend/app, frontend/src, deployment/, infra/ und desktop/ (FFI, Plugin-Manifest). Abhängigkeits-Audits: `pip-audit`, `pnpm audit --prod`, `cargo audit`. SOF3-Absturz lokal reproduziert. |
| **Daten** | Speicherung, Löschpfade, Backups, Aufbewahrung, DB-Rollen. Read-only-Blick auf den Prod-Host: Crontab, Dateirechte, `git status`, Backup-Log, Docker-Volumes. |

**Nicht geprüft:**
- Authentifizierte Tests gegen Prod, weil laut Auftrag kein Konto angelegt werden durfte. Der IDOR-Nachweis stammt daher aus dem Dev-Stack.
- Root-Crontab und Root-Timer (sudo braucht ein Passwort).
- Live-Grants der Prod-DB per psql.
- Owner-Flag des Garage-Keys (bräuchte das Admin-Token).
- Die Matomo-Instanz selbst.
- Das globale `/opt/caddyserver/Caddyfile` über die beobachteten Header hinaus.
- Keycloak-CVE-Stand und Login-Theme-Templates.
- Dynamische Client-Registrierung per POST (hätte auf Prod Objekte anlegen können).
- Portscan und andere Hosts.
- Race Conditions, Rate-Limit-Ausschöpfung und Lasttests, die bewusst unterlassen wurden.
- Ein SAST-Lauf mit bandit (nicht installiert, ersatzweise manuelle Suche).
- Transitive Python-Abhängigkeiten.
- LibRaw-Upstream-Advisories.

## 1 Externe Prüfung

| OWASP Top 10 2021 | Ergebnis | Befunde |
|---|---|---|
| A01 Broken Access Control | **Gut**. Alle 32 nicht öffentlichen Routen liefern unauthentifiziert 401. Im Dev-Stack: IDOR in allen Varianten 404 ohne Existenz-Orakel, Admin-Routen für Nicht-Admins 403. | (B-3 Moderations-Umgehung ist Geschäftslogik, siehe A04) |
| A02 Cryptographic Failures | **Gut**. Nur TLS 1.2/1.3, HSTS-Preload, vollständige Let's-Encrypt-Kette, HTTP→HTTPS per 308. | Hinweis: Pre-Signed-URLs im Access-Log (Abschnitt 5) |
| A03 Injection | **Gut**. Kein Raw-SQL mit Nutzereingaben, LIKE-Escaping, Sortierung per Whitelist, keine XSS-Senken im Frontend, strikte script-src. | Hinweis: `style-src 'unsafe-inline'` |
| A04 Insecure Design | **Teilweise** | B-3 Moderations-Umgehung, B-4 Kontingent-Umgehung, B-5 Janitor fehlt |
| A05 Security Misconfiguration | **Überwiegend gut**. /docs und /openapi.json gesperrt, KC-Admin und Master-Realm 404, keine Source-Maps, .git/.env 404. | B-6 Backup nur lokal. Hinweise: Header-Drift, nginx-Version, Port-Leak im Redirect |
| A06 Vulnerable and Outdated Components | **Mangelhaft** | B-1 Pillow 12.2.0 (67 bekannte Schwachstellen). `pnpm audit --prod` und `cargo audit` ohne Treffer. |
| A07 Identification and Authentication Failures | **Gut**. PKCE S256 erzwungen, ROPC und Implicit Flow für lumen-frontend aus, exakte redirect_uri, RS256-Whitelist, alg=none/HS256 abgewiesen. | B-8 admin-cli ROPC. Hinweise: keine Refresh-Token-Rotation, Lockout mit failureFactor=3, offene Registrierung ohne Bot-Schutz |
| A08 Software and Data Integrity Failures | **Teilweise** | B-2 Matomo-Script ohne SRI. Hinweis: Base-Images nicht per Digest gepinnt |
| A09 Security Logging and Monitoring Failures | **Teilweise**. Keine Tokens in Logs. | Hinweise: Backup-Fehler alarmieren niemanden, Pre-Signed-URLs im Log |
| A10 SSRF | **Gut**. Keine nutzergesteuerten URLs, httpx und boto3 rufen nur konfigurierte Ziele auf. | – |

Weitere geprüfte Punkte ohne Befund:
- **CORS:** Fremde Origins inklusive `null` und Suffix-Tricks bekommen kein ACAO.
- **Keycloak:** Der Token-POST mit fremder Origin wird mit 403 abgewiesen.
- **S3:** Bucket-Listing und anonymes GET liefern 403, PUT/DELETE 405.
- **HTTP-Methoden:** TRACE, TRACK, PUT und DELETE auf `/` liefern 405.
- **Cookies:** App und API setzen keine Cookies, daher gibt es keine CSRF-Fläche auf /api.
- **Marketplace:** Er gibt keine E-Mails, User-IDs oder Original-URLs aus.

## 2 Interne Prüfung

**Backend/API:**
- Jede Route hat die passende Auth-Abhängigkeit.
- Alle Bild- und Preset-Abfragen filtern auf `user_id`, zusätzlich prüft `_ensure_owns_key` das Präfix.
- Alle Eingangsschemas nutzen `extra="forbid"`. Mass Assignment wurde dynamisch mit 422 abgewiesen.
- NaN und Infinity werden abgelehnt, Längen- und Pagination-Grenzen sind gesetzt.
- Body-Limit von 1 MiB.
- Schutz gegen Decompression-Bombs: 100 MP, eigene Pixelprüfung, eingeschränkte Formate, Semaphore.
- Kontingente und Zähler sind per `FOR UPDATE` bzw. `ON CONFLICT` race-fest.
- Der JWKS-Cache ist gedrosselt und fällt fail-closed zurück.
- Der Rate-Limit-Key ist der verifizierte `sub`.
- Clients bekommen keine Stacktraces.

**Upload:**
- Der Pre-Signed POST bindet Key, Content-Type und Größe und schreibt nur in `staging/`.
- `confirm` kopiert serverseitig und prüft Größe und Magic-Bytes am finalen Objekt (TOCTOU-sicher).
- Ein JPEG-Polyglot wird angenommen, ist aber durch Attachment-Disposition, Sandbox-CSP und nosniff nicht ausnutzbar.

**Frontend:**
- Kein `dangerouslySetInnerHTML`, `innerHTML` oder `eval`.
- Keine Open Redirects.
- Der YAML-Import ist begrenzt und wird serverseitig validiert.
- Der Service-Worker cached nichts unter /api, /auth oder bei signierten URLs und wird beim Logout und beim Löschen des Kontos geleert.
- localStorage enthält nur UI-Präferenzen.

**Infrastruktur:**
- In Prod sind keine Ports veröffentlicht. Nur `lumen-web` hängt im caddy-proxy-Netz.
- Alle Container laufen mit `cap_drop ALL`, `no-new-privileges`, Limits und als Nicht-Root.
- `.env` hat Modus 600 und wird ohne Shell-Auswertung geparst.
- Passwörter laufen über env bzw. `\getenv`, nie über argv.
- In der Git-History liegen keine Prod-Secrets.

**Desktop:**
- Der LibRaw-FFI-Wrapper ist sauber: Lifetimes, NonNull, einmaliges Drop, geprüfte Rückgabecodes, Längenprüfung vor dem Slicing.
- Das Plugin-Manifest als Sicherheitsgrenze ist streng: Pfadregeln, Hash-Format, Bidi- und Confusable-Filter, kein `unsafe`.

**Wesentliche interne Befunde:** B-1 (Pillow) und B-4 (Kontingent). Die übrigen internen Punkte sind niedrige Hinweise (Abschnitt 5): Vertrauen in X-Forwarded-For, kein read-only-Rootfs, keine Re-Authentifizierung für DELETE /me, Lücken in `.dockerignore`, Base-Images nicht gepinnt.

## 3 Datensicherheit

### 3.1 Speicherung: Werden die Daten sicher gespeichert?

**Teilweise.**

Was gut ist:
- Der Garage-Bucket ist privat. Unsignierte Zugriffe liefern 403. Der Prod-Key hat keine Owner-Rechte, und das Admin-Token liegt nicht im API-Container.
- Objekt-Keys sind `<user_uuid>/…/<uuid4>` und damit nicht erratbar.
- Signierte GETs gelten 900 s. Originale werden nur als Attachment ausgeliefert. Der Marketplace signiert nur das metadatenfreie Vorschaubild.
- Die Postgres-Rollen sind keine Superuser, und die Datenbanken sind gegeneinander abgeschottet.
- Backups sind mit AES256 verschlüsselt (Modus 600, umask 077) und laufen täglich.

Was fehlt:
- Es gibt **keine Kopie außerhalb des Servers** (B-6). Die Backup-Passphrase liegt neben den Backups. Garage läuft mit `replication_factor = 1`.
- Die Pillow-Lücke (B-1) betrifft genau den Prozess, der die DB-, S3- und Keycloak-Admin-Zugangsdaten hält.
- Hinweise ohne Gegenprüfung:
  - Die Laufzeit-Rolle `lumen_app` besitzt das Schema.
  - Die alten MinIO-Daten liegen unverschlüsselt herum.
  - Eine alte `.env.bak` mit Secrets ist nicht gitignored.
  - Lumen teilt sich einen OS-User mit anderen Projekten, der in den Gruppen docker und sudo ist.

### 3.2 Löschen und Integrität: Wird nichts gelöscht, was nicht gelöscht werden soll?

**Weitgehend ja, aber mit Lücken in beide Richtungen.**

Die Löschlogik der App selbst ist präzise:
- DELETE /me löscht nur das eigene UUID-Präfix. `delete_prefix` verweigert leere Präfixe.
- Die FK-Kaskaden passen zum Zweck: Feedback und Meldungen werden anonymisiert statt gelöscht.
- Forks teilen keine S3-Objekte.
- Der Janitor löscht nur `pending`/`failed`-Zeilen und nutzt dafür `SKIP LOCKED`.
- deploy.sh löscht keine Volumes.
- Im Dev-Stack waren die Daten von Konto B nach allen Angriffen von A und nach dem Löschen von A unverändert.

Risiken für **ungewollten Verlust**:
- Kein Offsite-Backup (B-6).
- Die Backup-Retention löscht bei dauerhaft fehlschlagendem Bucket-Export auch das letzte gute Bildarchiv (B-9).
- Ein Keycloak-Lösch-Retry kann ein wieder angemeldetes, aktives Konto löschen (B-7).
- Das irreversible DELETE /me verlangt keine erneute Anmeldung (Hinweis).
- Edit-State gilt nach dem Prinzip „last write wins" (Hinweis).

Was **nicht gelöscht wird, obwohl es gelöscht werden soll**:
- Der Janitor läuft nicht (B-5). Damit greifen die Aufbewahrungsfristen nicht, die die Datenschutzerklärung zusagt, und Lösch-Nacharbeiten werden nicht wiederholt.
- Alte MinIO-Kopien und Race-Derivate gelöschter Bilder bleiben liegen (Hinweise).

### 3.3 Zugriff nur für Berechtigte: Wird nur autorisierter Zugriff zugelassen?

**Ja, für die Daten anderer Nutzer.**

Alle IDOR/BOLA-Versuche (Bilder, Presets, Edit-State, Thumbnails, Confirm, Batch-Operationen, Marketplace auf private Presets, Austausch von S3-Keys und Signaturen) wurden mit 404 bzw. 403 abgewiesen. Gefälschte Tokens und Tokens aus dem Master-Realm wurden abgewiesen. Gesperrte Nutzer erhalten 403, dürfen aber weiterhin exportieren und löschen (DSGVO Art. 15 und 17).

Einschränkungen:
- Ein **gesperrter Creator kann seine bereits öffentlichen Presets weiter ändern** (B-3). Er kommt damit nicht an fremde Daten, umgeht aber die Moderation.
- Das **Matomo-Script** erweitert die Vertrauensgrenze (B-2): Wer Matomo übernimmt, liest die Tokens aller angemeldeten Nutzer.
- **admin-cli** akzeptiert in Prod noch ROPC (B-8). Diese Tokens erreichen die Lumen-API aber nicht.

## 4 Befunde

### B-1 Pillow 12.2.0: bekannte Speicherfehler, Heap-Korruption durch Lossless-JPEG reproduziert

- **Schwere:** Hoch
- **Kategorie:** OWASP A06:2021, API4:2023 / API8:2023, ASVS V14.2.1 / V12.1
- **Ort:**
  - `backend/requirements.txt:14` (`Pillow==12.2.0`)
  - `backend/app/previews.py:125-136` (`PILImage.open` + `src.draft`)
  - `previews.py:161` `render_preview`, `:171` `_build_preview`, `:232` `build_thumbnails_from_storage`
  - Formate: `previews.py:199/203`
- **Nachweis:**
  - `pip-audit -r backend/requirements.txt` meldet 67 bekannte Schwachstellen, alle in Pillow und alle in 12.3.0/13.0.0 behoben. Relevant sind:
    - PYSEC-2026-4332: Scanline-Überlauf bei draft-Skalierung eines SOF3-JPEG mit libjpeg-turbo 3.x. Eingebunden ist libjpeg_turbo 3.1.4.1.
    - CVE-2026-112395 und CVE-2026-112404: TIFF-Heap-OOB.
    - PYSEC-2026-4342: PNG-eXIf-DoS.
    - CVE-2026-128066: EXIF-Speicher-DoS.
  - Lokale Reproduktion: Ein 4000×3300-Bild, mit `cjpeg -lossless 1` erzeugt (4,9 MB, Header `FF D8 FF`), besteht die Magic-Byte-Prüfung. `render_preview(data)` beendet den Prozess dann mit **Exit 139 (SIGSEGV)**. Die Härtung in `_decode_clean` greift nicht, weil der Absturz darunter in libjpeg-turbo passiert.
- **Angriffspfad:** Bild als `image/jpeg` hochladen und bestätigen, dann `POST`/`PUT /api/v1/presets` mit `visibility=public` und `previewImageId=<Bild>` aufrufen. Das läuft über `sync_preset_preview` zu `_build_preview`. Dieselben Dateien dekodieren auch `scripts.backfill_thumbnails` und `backfill_previews`, die `deploy.sh:248/256` aufruft. Die Backfill-Pfade akzeptieren zusätzlich PNG und TIFF.
  - Hinweis: Laut der detaillierten Analyse erreicht `PUT /images/{id}/thumbnail` die draft-Skalierung nicht. Sie setzt erst ab ≥ 3200 px je Seite ein, das Upload-Limit liegt bei 2048² px. Der Pfad bleibt aber für andere Decoder-Advisories relevant.
- **Auswirkung:**
  - Jeder registrierte Nutzer kann API-Worker gezielt zum Absturz bringen (gedrosselt auf 10 Builds/min). Wiederholt ist das ein DoS über alle 4 Worker.
  - Die Heap-Korruption sitzt in einem Prozess, der DB-, S3- und Keycloak-Service-Account-Secrets hält. Im schlimmsten Fall ist Codeausführung denkbar (nicht bewiesen).
  - Die Backfill-Skripte beim Deploy stürzen an der gespeicherten Datei ab.
  - Der TIFF-OOB-Read könnte im Backfill Heap-Inhalte, also Bilddaten anderer Nutzer, in ein Thumbnail kopieren.
- **Behebung:**
  - `Pillow>=13.0.0` pinnen (mit Hash), Preview- und Thumbnail-Tests laufen lassen, Image neu bauen und deployen.
  - `pip-audit` und `pnpm audit --prod` in `ci.sh` aufnehmen.
  - Defense-in-Depth:
    - JPEGs ablehnen, deren SOF-Marker nicht SOF0/1/2 ist (Marker `FFC3`).
    - Dekodieren in einem kurzlebigen Subprozess mit Speicher-rlimit.
    - Optional TIFF aus `THUMB_BACKFILL_FORMATS` entfernen.

### B-2 Matomo-Script von fremdem Origin ohne SRI im angemeldeten App-Origin

- **Schwere:** Mittel. Die zweite Gegenprüfung hält Niedrig für vertretbar, weil die Matomo-Instanz Manuel selbst gehört und auf demselben VPS läuft.
- **Kategorie:** OWASP A08:2021 / A05:2021, ASVS V14.2.3 (SRI), V3.5
- **Ort:**
  - `infra/caddy/lumen.caddyfile:96/105` (`script-src … https://musikersuche.org/matomo/matomo.js`, Kommentar Z. 90-94 „Keine SRI möglich")
  - `frontend/public/analytics.js:22-29`, geladen aus `frontend/index.html:62`
  - `frontend/src/auth/config.ts:20` (Tokens in sessionStorage)
- **Nachweis:** Der Live-Header auf `/` lautet `script-src 'self' 'wasm-unsafe-eval' https://musikersuche.org/matomo/matomo.js`. analytics.js fügt `<script src=//musikersuche.org/matomo/matomo.js>` ohne `integrity` ein, mit protokollrelativer URL. connect-src und img-src erlauben `matomo.php` und `storage.googleapis.com` als Ausleitungswege.
- **Auswirkung:** Wer die Matomo-PHP-Anwendung, ihren Webroot oder einen Matomo-Superuser kompromittiert, führt beliebiges JS in `lumen.mr-development.de` aus. Dieses JS kann Access- und Refresh-Token aller angemeldeten Nutzer lesen, Bilder laden und löschen und DELETE /me auslösen, bei Admins auch Admin-Funktionen. Die strikte CSP wird damit auf die Sicherheit einer zweiten Anwendung ausgeweitet.
- **Behebung:** Eine der folgenden Varianten:
  - Eine gepinnte Kopie von `matomo.js` unter `/assets` selbst ausliefern (`'self'`, optional SRI).
  - Server-Side-Tracking über die Matomo-HTTP-API.
  - Den Tracker nur auf öffentlichen Seiten ohne Token laden, nicht auf /editor, /library, /account oder /admin.

### B-3 Publish-Sperre greift nicht für bereits öffentliche Presets

- **Schwere:** Mittel
- **Kategorie:** OWASP A04:2021, API6:2023, ASVS V11.1
- **Ort:** `backend/app/routers/presets.py:273` (`update_preset`) und `:277` (`regenerate`)
- **Nachweis:** Dynamischer Test im Dev-Stack:
  1. B hat zwei öffentliche Presets, P1 und P2. Drei Meldungen führen zum Auto-Hide von P1 (404 im Marketplace), und `block_publishing()` sperrt B.
  2. Ein neues Veröffentlichen von P1 wird korrekt mit 409 abgewiesen.
  3. `PUT /api/v1/presets/{P2}` mit neuem Namen, neuer Beschreibung und anderem `previewImageId` liefert aber **200**. Der Marketplace zeigt danach „P2 NEU" mit neuem Text und neu gerendertem Vorschaubild.
  - Ursache: `_ensure_may_publish` läuft nur beim Übergang `visibility == "public" and not was_public`.
- **Auswirkung:** Ein wegen Missbrauchs gesperrter Creator kontrolliert weiterhin Name, Text und Vorschaubild aller anderen öffentlichen Presets, die auch anonyme Besucher sehen. Der beanstandete Inhalt lässt sich sofort umziehen, und für jedes weitere Preset braucht es wieder 3 neue Meldungen. Fremde Daten sind nicht betroffen.
- **Behebung:** `_ensure_may_publish` immer prüfen, wenn das Ergebnis öffentlich ist. Alternativ während der Sperre nur das Zurückziehen auf `private` erlauben. Dazu ein Regressionstest: Auto-Hide P1, dann PUT auf P2 mit Änderung muss 403 liefern.

### B-4 Speicherkontingent umgehbar durch Wiederverwendung der Upload-Policy

- **Schwere:** Mittel
- **Kategorie:** API4:2023, OWASP A04:2021, ASVS V12.1.1
- **Ort:**
  - `backend/app/storage.py:104-122` (content-length-range 1…angekündigte Größe, 900 s gültig)
  - `backend/app/routers/images.py:206-229` (Kontingent nur über `images.size_bytes`), `:354` (Größe wird auf die echte Größe überschrieben), `:364` (Staging wird gelöscht), `:319/:345` (`_discard_pending`)
  - `backend/app/janitor.py:86-90, 200-242`
- **Nachweis:** `confirm_upload` vergleicht die tatsächliche Größe nicht mit der angekündigten. Ein winziges JPEG wird bestätigt, die Reservierung (bis 200 MB) wird freigegeben und das Staging-Objekt gelöscht. Die Policy bleibt aber gültig, sodass ein erneuter POST mit 200 MB auf denselben Staging-Key durchgeht. Dieses Objekt gehört zu keiner DB-Zeile und zählt nicht zum Kontingent. Gelöscht wird es erst nach `pending_ttl` (900 + 900 s), also bis zu rund 35 min später. Nach einem 413/415-Reject funktioniert das genauso. An der Edge gibt es keine Bremse: Caddy setzt kein Body-Limit für /lumen-images, nginx erlaubt 210 MB, und eine Garage-Bucket-Quota ist nicht konfiguriert.
- **Auswirkung:** Ein Konto kann zeitweise weit mehr als 10 GiB auf die gemeinsame VPS-Platte legen (je Init bis 200 MB, 30 Inits/min, maximal 50 gleichzeitig offen, praktisch durch den Uplink begrenzt). Das kann die Platte füllen und damit einen DoS für alle Projekte auf dem Host auslösen. Ein Konto ist dafür nötig.
- **Behebung:**
  - In `confirm` deutliche Unterschreitung der angekündigten Größe ablehnen, oder das Minimum der content-length-range nahe an die angekündigte Größe setzen.
  - Upload-Policies auf etwa 5 min verkürzen.
  - Nach confirm oder reject späte Staging-Objekte sofort löschen.
  - Zusätzlich eine harte Garage-Bucket-Quota setzen.

### B-5 Janitor läuft in Prod nicht

- **Schwere:** Mittel
- **Kategorie:** OWASP A04:2021, API4:2023, ASVS V8.3.1/8.3.2/8.3.8, DSGVO Art. 5(1)(e), Art. 17
- **Ort:**
  - `backend/scripts/janitor.py:1-14`, `backend/app/janitor.py:101-470`
  - `backend/app/main.py:38-42` (kein Scheduler)
  - `deployment/deploy.sh`, `docker-compose.prod.yml` und `infra/deployment-runbook.md` erwähnen den Janitor nicht
  - `backend/app/routers/auth.py:155-166`
- **Nachweis:**
  - Die Prod-Crontab enthält als einzigen Lumen-Eintrag `45 2 * * * … deployment/backup.sh`.
  - In `/etc/cron.d` und in den User-Timern gibt es nichts zum Janitor.
  - `docker top lumen-api` zeigt nur uvicorn.
  - Im Repo stehen nur Empfehlungen (`docs/06-roadmap.md:146`, CLAUDE.md).
  - Aktuell hat sich nichts angestaut: `storage_purges` und `keycloak_deletions` sind leer, ausstehende Bilder gibt es nicht.
  - Die Root-Crontab war nicht einsehbar.
- **Auswirkung:**
  - Die Aufbewahrungsfristen aus der Datenschutzerklärung werden nicht eingehalten. Feedback (365/730 Tage), `preset_applies` und alte Meldungen bleiben für immer.
  - Die Nachläufe von DELETE /me entfallen: die zweite Präfix-Löschung für späte Staging-Uploads und die Wiederholung fehlgeschlagener Keycloak-Löschungen.
  - Bilder im Zustand `failed` und abgebrochene `pending`-Uploads werden nie entfernt. Abgebrochene Uploads zählen gegen das Limit von 50 offenen Uploads und das 10-GiB-Kontingent, was den betroffenen Nutzer mit 429 aussperren kann.
  - Heute ist der Schaden latent, er wächst mit der Nutzung.
- **Behebung:** Einen Cron-Eintrag wie `*/5 * * * * cd /opt/lumen && docker exec lumen-api python -m scripts.janitor >> /opt/lumen/janitor.log 2>&1` anlegen, alternativ einen systemd-Timer oder einen Compose-Sidecar. deploy.sh soll den Eintrag idempotent installieren bzw. prüfen. Alarm bei Exit ≠ 0 und bei `givenUp > 0`. Den Runbook-Abschnitt ergänzen.

### B-6 Backups nur auf dem Prod-Host, Passphrase daneben, Datenschutzerklärung falsch

- **Schwere:** Mittel
- **Kategorie:** ASVS V8.1 / V14.2, OWASP A05:2021, DSGVO Art. 32(1)(b,c), Art. 13
- **Ort:**
  - `deployment/backup.sh:116-127`
  - `infra/garage/garage.prod.toml:7` (`replication_factor = 1`)
  - `infra/deployment-runbook.md:335-338`
  - `frontend/src/pages/Datenschutz.tsx:222-229`
  - Prod: `/opt/lumen/deployment/.env`, `/opt/lumen/backups`
- **Nachweis:**
  - In der Prod-`.env` ist `BACKUP_REMOTE` leer.
  - `/opt/lumen/backup.log` (Lauf 20261128-024502) meldet `WARN: BACKUP_REMOTE leer — Backup liegt nur auf diesem Host`. Das Skript endet trotzdem erfolgreich.
  - Die Passphrase liegt in `/opt/lumen/deployment/.backup-passphrase` (600), unter demselben User wie `/opt/lumen/backups` (700).
  - Datenschutz.tsx:225 verspricht eine Löschung „auf dem externen Backup-Speicher nach 30 Tagen". Diesen Speicher gibt es nicht.
- **Auswirkung:** Geht der VPS verloren (Plattendefekt, Provider-Vorfall, Ransomware, Fehlbedienung, Kompromittierung), sind Live-DB, Keycloak-DB, alle RAW-Originale und alle Backups gleichzeitig weg. Die Verschlüsselung schützt auf dem Host nicht, weil der Schlüssel daneben liegt. Sie wird erst bei Offsite-Kopien wirksam. Die Transparenzangabe gegenüber den Nutzern ist sachlich falsch.
- **Behebung:**
  - `BACKUP_REMOTE` auf einen getrennten Host oder Anbieter setzen, möglichst append-only bzw. unveränderlich (restic/borg append-only oder S3 Object Lock), mit 30-Tage-Retention am Ziel.
  - Die Passphrase offline sichern (Passwortmanager). Langfristig auf asymmetrische gpg-Verschlüsselung umstellen, ohne privaten Schlüssel auf dem VPS.
  - Einen dokumentierten Restore-Test machen und regelmäßig wiederholen.
  - Den Text der Datenschutzerklärung bis dahin korrigieren.
  - Bei der WARN-Meldung alarmieren.

### B-7 Keycloak-Lösch-Retry löscht ein wieder angemeldetes, aktives Konto

- **Schwere:** Niedrig
- **Kategorie:** OWASP A04:2021, API5:2023, ASVS V8.3
- **Ort:**
  - `backend/app/routers/auth.py:147-153` (Merge in `KeycloakDeletion`)
  - `backend/app/auth.py:468-520` (`_reject_if_tombstoned`, `_get_or_create_user`)
  - `backend/app/janitor.py:402-470`
- **Nachweis:** Schlägt bei DELETE /me die Keycloak-Löschung fehl, bleibt der Eintrag in `keycloak_deletions` stehen. Ein Token mit `iat > deleted_at` darf laut Code neu provisionieren, der Eintrag wird dabei aber nicht entfernt. Der Janitor versucht es weiter (bis 50 Versuche, Backoff bis 24 h).
- **Auswirkung:** Der Nutzer löscht sein Konto, meldet sich wieder an und lädt neue Fotos hoch. Später löscht der Janitor sein Keycloak-Konto. Er ist dann ausgesperrt, und seine neuen Daten sind verwaist: nicht mehr exportierbar und nicht mehr löschbar. Voraussetzung ist ein dauerhafter Fehler der Admin-API bei funktionierendem Login, etwa ein rotiertes Secret oder fehlende manage-users-Rechte. Die Daten sind durch einen Admin wiederherstellbar.
- **Behebung:** Den `keycloak_deletions`-Eintrag beim Neu-Provisionieren löschen, oder das Neu-Provisionieren verweigern, solange der Eintrag existiert. Regressionstest: Löschen, Keycloak-Fehler, Re-Login, Janitor.

### B-8 Keycloak-Client admin-cli akzeptiert in Prod den Password-Grant (ROPC)

- **Schwere:** Niedrig
- **Kategorie:** OWASP A07:2021, API2:2023, ASVS V2.2.1, RFC 9700 §2.4
- **Ort:** `…/auth/realms/lumen/protocol/openid-connect/token`; `deployment/deploy.sh:303-327` (härtet nur `lumen-frontend` und `lumen-admin`); `lumen-realm.prod.json` enthält kein admin-cli
- **Nachweis:** Ein ROPC-Request mit `client_id=lumen-frontend` liefert `unauthorized_client` (korrekt). Derselbe Request mit `client_id=admin-cli` liefert `invalid_grant` / „Invalid user credentials". Der Grant wird also angenommen und die Zugangsdaten werden geprüft.
- **Auswirkung:** Es gibt einen skriptbaren Endpunkt zur Passwortprüfung ohne Login-Formular. Er erleichtert Credential Stuffing und gezielte Aussperrung, weil `failureFactor=3`. Für MFA, die später kommen könnte, wäre er ein klassischer Umgehungsweg. Die Tokens tragen kein `aud=lumen-api` und erreichen die API nicht. Neue Fähigkeiten gegenüber dem Login-Formular entstehen kaum.
- **Behebung:** In deploy.sh, Schritt 6, für admin-cli im Realm lumen `directAccessGrantsEnabled=false` setzen oder den Client mit `enabled=false` abschalten (kcadm meldet sich gegen master an). admin-cli entsprechend in `lumen-realm.prod.json` aufnehmen. Ein Post-Deploy-Check soll sicherstellen, dass kein Client im Realm lumen ROPC erlaubt.

### B-9 Backup-Retention löscht auch das letzte gute Bildarchiv, wenn der Export ausfällt

- **Schwere:** Niedrig
- **Kategorie:** OWASP A05:2021, ASVS V8.1
- **Ort:** `deployment/backup.sh:98-114` (FAILED=1 bei Z. 104-108, Retention bei Z. 110-112, Prüfung erst bei Z. 127/128)
- **Nachweis:** Schlägt der Bucket-Export fehl, wird nur `FAILED=1` gesetzt. Danach löscht `find … -name "bucket-*.tar.gz*" -mtime +14 -delete` unabhängig davon. Die Retention richtet sich nur nach dem Alter. Die Cron-Ausgabe geht ins Log, und es gibt keine Benachrichtigung.
- **Auswirkung:** Fällt der Export länger als 14 Tage unbemerkt aus, ist lokal kein Bild-Backup mehr vorhanden. Weil es auch keine Offsite-Kopie gibt (B-6), heißt das: Ein späterer Garage-Verlust wäre endgültig.
- **Behebung:** Die Retention einer Backup-Klasse nur ausführen, wenn deren aktueller Lauf erfolgreich war, und immer die N neuesten guten Archive behalten, getrennt für DB und Bucket. Bei Exit ≠ 0 alarmieren.

## 5 Niedrige Befunde und Hinweise (nicht gegengeprüft)

**Extern / Web**
- nginx-Redirect auf `/api` leitet auf `http://lumen.mr-development.de:8080/api/` weiter: interner Port und Klartext. Fix: `absolute_redirect off;` in `frontend/nginx.conf`.
- nginx-Version (`nginx/1.30.6`) steht in Fehlerseiten. Fix: `server_tokens off;`.
- Live-Security-Header weichen von `infra/caddy/security_headers.snippet.caddy` ab: `X-Frame-Options: SAMEORIGIN` statt DENY, `geolocation=(self)` statt `()`. Fix: Snippet einbinden und Drift-Check in deploy.sh.
- CSP erlaubt `style-src 'unsafe-inline'` und ganze Hosts `storage.googleapis.com` und `www.kaggle.com` in connect-src (Ausleitungskanal im XSS-Fall). Fix: Face-Modell selbst hosten.
- Pydantic-422-Fehler spiegeln Eingaben und Feldstruktur. `POST /feedback` parst den Body vor der Auth-Prüfung (Info).
- `nginx location ^~ /lumen-images` trifft auch `/lumen-imagesX`. Das umgeht die S3-Regeln in Caddy, heute ohne Datenleck (Info).

**Identität / Keycloak**
- Keine Refresh-Token-Rotation (`revokeRefreshToken=false`), SSO-Höchstdauer 30 Tage.
- `failureFactor=3` macht die gezielte Aussperrung bekannter Konten leicht. Für Admins wird 2FA empfohlen.
- Offene Selbstregistrierung ohne CAPTCHA und ohne Rate-Limit: Mail-Versand an beliebige Adressen ist möglich.
- Die Passwort-Policy prüft nicht gegen geleakte oder häufige Passwörter und setzt keine Maximallänge (Info).

**API / intern**
- `offset` ohne Obergrenze in `GET /images` und `GET /presets`: 10^19 führt zu einem unbehandelten 500 (int64-Überlauf, im Dev-Stack beobachtet). Fix: `le=…`.
- Der Rate-Limiter vertraut dem linken `X-Forwarded-For` (`FORWARDED_ALLOW_IPS='*'`, nginx reicht den Header durch). Container im caddy-proxy-Netz können IP-Limits umgehen. Fix: realip-Modul und feste Proxy-IP.
- `GET /admin/users` und `/admin/feedback` haben keine Pagination.
- DELETE /me und DELETE /images: keine Re-Authentifizierung, kein Soft-Delete, kein routenspezifisches Rate-Limit.
- Base-Images (`node:22-alpine`, `python:3.12-slim`, `python:3.12-alpine`) und pnpm 9 sind nicht per Digest bzw. exakter Version gepinnt.
- Kein Container läuft mit `read_only: true`.
- `.dockerignore` schließt `.env*` und `*.local` nicht aus (heute keine solchen Dateien vorhanden).
- deploy.sh hinterlässt eine kcadm-Master-Session in `lumen-keycloak` (Info).
- Desktop: LibRaw parst nicht vertrauenswürdige RAW-Dateien im selben Prozess, ohne Sandbox (Info).

**Daten / Betrieb**
- Backup-Fehler alarmieren niemanden. Die Cron-Ausgabe landet nur im Log.
- Restore wurde nie getestet. Der Restore-Befehl im Runbook ist falsch bzw. unvollständig: User und DB sind hart kodiert, `--clean` fehlt, es gibt keinen Keycloak-DB-Restore.
- Die Laufzeit-Rolle `lumen_app` besitzt Schema und Tabellen, hat also zur Laufzeit DDL- und DROP-Rechte. Fix: eine eigene Migrationsrolle.
- Alte MinIO-Daten liegen außerhalb von Löschung und Retention:
  - Volume `lumen_lumen-minio-data`.
  - Eine unverschlüsselte `minio-volume-20261026-214647.tgz` (root), die die Retention nicht erfasst.
  - `MINIO_ROOT_PASSWORD` steht noch in `.env`.
- Auf Prod sind `deployment/.env.bak-20261026-214647` (mit Secret-Schlüsseln, Werte nicht gelesen) und `backups/` untracked und nicht gitignored. Fix: Datei löschen bzw. Secrets rotieren, .gitignore ergänzen.
- deploy.sh ruft backup.sh ohne `BACKUP_DIR` auf. Der Fallback `/opt/backups/lumen` existiert auf Prod nicht und ist nicht beschreibbar, sodass das Backup vor dem Upgrade abbricht oder übersprungen wird.
- Pre-Signed-S3-URLs (900 s gültig) und Client-IPs stehen im nginx-Access-Log. Die Rotation läuft nur nach Größe, was der Datenschutzerklärung („nach wenigen Wochen") widerspricht.
- Alle Lumen-Secrets, Backups und die Passphrase gehören einem OS-User, den rund 20 Projekte teilen und der in den Gruppen docker und sudo ist.
- Edit-State gilt nach „last write wins" ohne Version: ein veralteter Tab oder ein zweites Gerät überschreibt Ergebnisse von Batch-Apply.
- Race zwischen DELETE /images und Thumbnail- bzw. Preview-Erzeugung hinterlässt Derivate gelöschter Fotos in S3. Kein Orphan-Sweep.
- `confirm_upload` akzeptiert Zeilen im Zustand `failed` und kann sie wieder auf `ready` setzen, ohne Kontingentprüfung.
- DELETE /images löscht das S3-Original vor dem DB-Commit. Schlägt der Commit fehl, bleibt eine `ready`-Zeile ohne Original übrig.
- Der Janitor misst die TTL ab dem Init, nicht ab dem Upload. Sehr langsame Uploads können mitten im Lauf entfernt werden (Info).
- Alembic-Downgrades löschen ohne Schutz Lösch-Buchhaltung und Nutzerdaten (Info).
- DB-Dump und Bucket-Export entstehen zu verschiedenen Zeitpunkten und sind daher nicht konsistent (Info).

**Außerhalb des Umfangs bemerkt:** Die gemeinsame Crontab auf dem VPS enthält ein Bearer-Secret eines anderen Projekts im Klartext (Wert nicht wiedergegeben). Es sollte in eine env-Datei mit Modus 600 umziehen.

## 6 Widerlegte Verdachtsfälle

Die Gegenprüfung hat keinen Befund widerlegt. Mehrere Befunde wurden dabei aber herabgestuft:
- B-7: Mittel → Niedrig
- B-8: Mittel → Niedrig
- B-9: Mittel → Niedrig
- B-2: in einer der beiden Prüfungen Mittel → Niedrig

Folgende Verdachtsmomente wurden während der Prüfung als nicht ausnutzbar eingeordnet:
- **JPEG-Polyglot (JPEG + HTML):** wird angenommen, ist aber durch Attachment-Disposition, Sandbox-CSP und nosniff kein XSS-Pfad. Thumbnails werden neu kodiert.
- **Keycloak-Preflight spiegelt fremde Origin:** Das ist KC-Standard. Der echte POST wird mit 403 abgewiesen, und es sind keine Cookies nötig.
- **SOF3-Absturz über `PUT /images/{id}/thumbnail`:** Die draft-Skalierung ist dort nicht erreichbar (2048²-Limit gegenüber der Schwelle von 3200 px).
- **ID-Token als API-Token:** wird abgewiesen, weil die Audience nur im Access-Token steht.
- **Feedback mit zusätzlichen Feldern** (`userId`, `status`, `adminNotes`): wird angenommen, aber nicht gespeichert.
- **Verzögerter Purge trifft neues Konto:** unmöglich, weil Neu-Provisionierungen eine neue uuid4 bekommen.

## 7 Maßnahmenplan

Aufwand: S = unter ½ Tag, M = 1–2 Tage, L = mehr als 2 Tage.

**Sofort**

| # | Maßnahme | Befund | Aufwand |
|---|---|---|---|
| 1 | Pillow ≥ 13.0.0 pinnen, Tests laufen lassen, Image neu bauen und deployen | B-1 | S |
| 2 | Janitor-Cron bzw. -Timer einrichten, in deploy.sh absichern, Alarm bei Fehlern | B-5 | S |
| 3 | `BACKUP_REMOTE` auf einen getrennten, möglichst unveränderlichen Speicher setzen; Passphrase offline sichern; bis dahin Text der Datenschutzerklärung korrigieren | B-6 | M |
| 4 | Retention in backup.sh nur nach erfolgreichem Lauf, immer N neueste behalten; Alarm bei Exit ≠ 0 | B-9 | S |
| 5 | `.env.bak-20261026-214647` löschen bzw. betroffene Secrets rotieren; .gitignore ergänzen | Hinweis | S |
| 6 | `BACKUP_DIR` in `.env` setzen, damit das Backup vor dem Deploy funktioniert | Hinweis | S |

**Vor dem öffentlichen Launch**

| # | Maßnahme | Befund | Aufwand |
|---|---|---|---|
| 7 | `_ensure_may_publish` bei jedem Ergebnis `public` prüfen, plus Regressionstest | B-3 | S |
| 8 | `confirm`: Größe gegen Ankündigung prüfen, Policies verkürzen, späte Staging-Objekte sofort löschen, Garage-Bucket-Quota | B-4 | M |
| 9 | Matomo selbst ausliefern oder Server-Side-Tracking, kein Fremd-Script auf angemeldeten Routen | B-2 | S–M |
| 10 | admin-cli im Realm lumen: ROPC aus bzw. Client abschalten, Post-Deploy-Check | B-8 | S |
| 11 | `keycloak_deletions` beim Neu-Provisionieren bereinigen, plus Test | B-7 | S |
| 12 | Restore-Skript und erster Restore-Test (beide DBs und Bucket) | Hinweis | M |
| 13 | `pip-audit` und `pnpm audit --prod` in `ci.sh` | B-1 | S |
| 14 | Registrierung absichern (CAPTCHA/Rate-Limit oder vorerst aus), Refresh-Token-Rotation, `failureFactor` 5–10, 2FA für Admins | Hinweise | M |
| 15 | Re-Authentifizierung (`auth_time`/`max_age`) für DELETE /me, optional Soft-Delete | Hinweis | M |
| 16 | MinIO-Altdaten und Credentials entfernen (Volume, tgz, `MINIO_ROOT_*`) | Hinweis | S |
| 17 | nginx: `server_tokens off`, `absolute_redirect off`, `location = /lumen-images`, Signaturen nicht loggen | Hinweise | S |
| 18 | `offset` begrenzen, Admin-Listen paginieren | Hinweise | S |

**Später**

| # | Maßnahme | Befund | Aufwand |
|---|---|---|---|
| 19 | Bild-Dekodierung im Subprozess mit rlimit, SOF3-Filter | B-1 | M |
| 20 | DB-Rollen trennen (Migrations- und Laufzeitrolle) | Hinweis | M |
| 21 | XFF-Kette härten (realip, feste Proxy-IP) | Hinweis | S |
| 22 | Container mit `read_only` + tmpfs, Base-Images per Digest pinnen, `.dockerignore` ergänzen | Hinweise | M |
| 23 | Eigener OS-User für Lumen, asymmetrische Backup-Verschlüsselung | Hinweise | M |
| 24 | Security-Header-Drift beheben, Face-Modell selbst hosten, CSP-Styles straffen | Hinweise | M |
| 25 | Edit-Revisionen (409 bei Konflikt), Row-Locks in delete_image, Orphan-Sweep für thumbs/previews, `confirm` nur für `pending`, Delete-Reihenfolge | Hinweise | L |
| 26 | Desktop: LibRaw-Releases beobachten, Decoding in einen Sandbox-Prozess verlagern | Hinweis | L |

Am Repo wurde nichts geändert, und es wurden keine Dateien geschrieben. Der Bericht oben ist das Ergebnis dieses Schritts.