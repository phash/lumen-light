# Runbook N9 — Prod-Umstieg: Desktop-Marketplace, Garage weg, Download-Seite

Einmaliger Ablauf fuer den ersten Prod-Deploy des Branches `feat/n9-marketplace`
(Spec `docs/superpowers/specs/2026-12-18-n9-marketplace-net-design.md`, Abschnitte
„Keycloak“, „Infra-Rückbau“, „Download-Seite“, „Lieferung“). Nur mit Manuels Go.
Allgemeines (Backup, Restore, Rollback, Header) steht in `infra/deployment-runbook.md`.

Was sich aendert:

- Migration `017_desktop_split` (nicht umkehrbar): Bild-Tabellen weg, Presets im
  Desktop-Format, Vorschauen in Postgres.
- Keycloak: neuer Client `lumen-desktop` (Offline-Token), Web-Client ohne.
- Garage/S3 komplett aus Compose, Caddy, nginx, Backup und `deploy.sh`.
- `lumen-web` liefert `/downloads/` aus dem Host-Ordner `/srv/lumen/releases`.
- App-CSP ohne `'wasm-unsafe-eval'`, ohne `blob:` (auch nicht in `img-src`), ohne S3-Pfad.

Alle Befehle auf dem VPS (`ssh musikersuche@musikersuche.org`), sofern nicht anders
angegeben.

```bash
cd /opt/lumen
C=(docker compose -p lumen -f deployment/docker-compose.prod.yml --env-file deployment/.env)
```

## 1. Backup DB

Vor allem anderen, weil 017 nicht umkehrbar ist. `deploy.sh` zieht zwar selbst ein
Vor-Deploy-Backup, aber dieses hier ist der Rueckweg und wird geprueft:

```bash
bash deployment/backup.sh
BD="$(. deployment/lib/env.sh && . deployment/lib/ops.sh && load_dotenv deployment/.env && resolve_backup_dir)"   # wie backup.sh
ls -lt "$BD" | head -5
# erwartet: lumen-db-<ts>.sql.gz.gpg und keycloak-db-<ts>.sql.gz.gpg von eben
```

Den Zeitstempel `<ts>` notieren. Optional (empfohlen): Restore-Test laut
`infra/deployment-runbook.md`, Abschnitt „Restore-Test“, auf dem Rechner mit dem
privaten Schluessel.

## 2. Deploy

```bash
git fetch && git checkout <n9-commit>
bash deployment/deploy.sh
```

`deploy.sh` startet Garage nicht mehr. Die laufenden Alt-Container `lumen-garage`
(und ggf. ein beendeter `lumen-garage-init`) bleiben als verwaiste Container stehen;
compose meldet „orphan containers“. Das ist gewollt, sie gehen in Schritt 6.

Nicht mehr gebrauchte Zeilen in `deployment/.env` (`GARAGE_*`, `MINIO_*`,
`PRESIGNED_URL_EXPIRES_IN`, `MAX_IMAGE_SIZE_BYTES`, `BACKUP_BUCKET_KEEP`,
`BACKUP_FREE_MARGIN_MB`) stoeren nicht (Backend: `extra="ignore"`). Nach Schritt 7
entfernen; bis dahin braucht ein Rollback sie noch.

## 3. Migration 017 laeuft im Deploy

`deploy.sh` migriert als `lumen_migrator` vor dem API-Start (`run_migrations`).
Pruefen:

```bash
"${C[@]}" exec -T lumen-api alembic current
# erwartet: 017_desktop_split (head)
```

Bricht die Migration ab, steht der Deploy vor dem API-Start. Dann nicht erneut
versuchen, sondern Ursache klaeren (Log von `deploy.sh`); Rueckweg = Restore aus
Schritt 1 und alter Commit (`infra/deployment-runbook.md`, „Rollback“ und
„Restore in Prod“).

## 4. Releases-Ordner anlegen

```bash
sudo install -d -m 755 -o musikersuche -g musikersuche /srv/lumen/releases
"${C[@]}" up -d --no-deps lumen-web
curl -s -o /dev/null -w '%{http_code}\n' https://lumen.mr-development.de/downloads/releases.json
# erwartet: 404 (noch keine Version; die Seite /download zeigt „Noch keine Version verfügbar.“)
```

Hat compose den Ordner beim Deploy schon leer (als root) angelegt
(`create_host_path`), stellt `install -d` nur Eigentuemer und Rechte um. N10 legt
`releases.json` und die Installer dort ab (Dateien `644`; Installer mit Version im
Namen, nginx liefert sie `immutable`, `releases.json` mit `no-cache`).

## 5. Keycloak-Regeln nachlesen

`deploy.sh` legt `lumen-desktop` an (create-or-update), setzt die Offline-Regel und
liest beides nach (`kc_assert_offline_rule`, einmal beim Setzen und noch einmal in
Schritt 6c neben `kc_assert_no_ropc`). Jede Abweichung bricht den Deploy ab. Im Log
von `deploy.sh` muessen stehen:

- `Realm-Haertung gesetzt (… Offline-Tokens nur lumen-desktop)`
- Schritt `[6c/8]` ohne `FEHLER`.

Wichtig zur Offline-Regel:

- Die Rolle `offline_access` ist wieder in `default-roles-lumen`. Bestehende
  Prod-Nutzer erben sie damit. Das ist gewollt: ohne die Rolle bekaeme auch
  `lumen-desktop` kein Offline-Token.
- Die Einschraenkung laeuft ueber Client-Scopes: nur `lumen-desktop` hat den
  optionalen Client-Scope `offline_access`; `lumen-frontend` und alle anderen
  Clients haben ihn nicht, und er steht nicht in den Realm-Standard-Scopes. Das
  erzwingt `deploy.sh` bei jedem Lauf (`kc_ensure_offline_rule`).
- Der Dev-Stack (`deployment/docker-compose.dev.yml`) importiert nur
  `infra/keycloak/lumen-realm.json` und ruft `kc_ensure_offline_rule` nicht auf.
  Eingebaute Dev-Clients koennen dort weiter `offline_access` anfordern. Das gilt
  nur fuer Dev.

Gegenprobe von aussen (optional): Login im Web, danach in der Account-Konsole unter
„Anwendungen“ steht fuer `lumen-frontend` kein Offline-Zugriff.

## 6. Garage-Container stoppen

Erst wenn Schritte 2–5 gruen sind und die Seite laeuft:

```bash
docker ps -a --filter name=lumen-garage --format '{{.Names}} {{.Status}}'
docker stop lumen-garage
docker rm lumen-garage
docker ps -aq --filter name=garage-init | xargs -r docker rm   # z. B. lumen-lumen-garage-init-1
docker ps -a --filter name=garage --format '{{.Names}}'   # erwartet: leer
```

`docker rm` loescht nur die Container, nicht die Volumes.

## 7. Volumes erst nach Manuels Freigabe loeschen

Bis zur Freigabe bleiben die Volumes fuer einen Rollback vor N9 liegen (die alten
`bucket-*`-Backup-Archive dagegen laufen nach 14 Tagen aus, siehe unten):

```bash
docker volume ls --filter name=lumen_lumen-garage --filter name=lumen_lumen-minio --filter name=lumen_lumen-redis
# lumen_lumen-garage-meta, lumen_lumen-garage-data, ggf. lumen_lumen-minio-data,
# lumen_lumen-redis-data (nur alte Rate-Limit-Counter/Download-Salz; Redis laeuft
# seit N9 ohne Volume und ohne Persistenz)
```

**Nur mit ausdruecklicher Freigabe von Manuel** (z. B. nach ein paar Tagen Betrieb):

```bash
docker volume rm lumen_lumen-garage-meta lumen_lumen-garage-data
docker volume rm lumen_lumen-minio-data 2>/dev/null || true
```

Redis-Volume (ebenfalls nur mit Freigabe): Das Redis-Image deklariert `VOLUME /data`,
ein blosses `up -d` wuerde das alte benannte Volume an den neuen Container
weiterreichen. `deploy.sh` legt `lumen-redis` deshalb neu an, solange noch ein
Volume daran haengt (`redis_drop_volume_container`). Pruefen, dann loeschen — hier
**ohne** `|| true`, ein Fehler muss sichtbar sein:

```bash
docker inspect lumen-redis --format '{{range .Mounts}}{{.Type}} {{.Name}} {{.Destination}}{{println}}{{end}}'
# erwartet: leer (kein Volume; /data ist tmpfs). Sonst zuerst:
#   docker compose -p lumen -f deployment/docker-compose.prod.yml --env-file deployment/.env rm -sf lumen-redis
#   docker compose -p lumen -f deployment/docker-compose.prod.yml --env-file deployment/.env up -d --wait lumen-redis
docker inspect lumen-redis --format '{{json .HostConfig.Tmpfs}}'   # enthaelt "/data"
docker volume rm lumen_lumen-redis-data
docker volume ls -q --filter name=lumen_lumen-redis-data          # erwartet: leer
```

Neuanlegen von `lumen-redis` startet Rate-Limit-Counter und Download-Salz des Tages
neu (unkritisch, siehe Kommentar in `docker-compose.prod.yml`).

Danach die Altzeilen aus `deployment/.env` entfernen (Liste in Schritt 2).

Alte `bucket-*`-Backup-Archive (Fotos der Web-Zeit) laufen von selbst aus: lokal
loescht `backup.sh` sie nach `RETENTION_DAYS` (14 Tage, wie in der
Datenschutzerklaerung), offsite der Ziel-Cron nach 30 Tagen. Vorzeitig loeschen
ist optional:

```bash
BD="$(. deployment/lib/env.sh && . deployment/lib/ops.sh && load_dotenv deployment/.env && resolve_backup_dir)"   # wie backup.sh
find "$BD" -maxdepth 1 -type f -name 'bucket-*' -print   # erst ansehen
find "$BD" -maxdepth 1 -type f -name 'bucket-*' -delete
```

## 8. Header pruefen

Vom eigenen Rechner (oder VPS) aus dem Repo:

```bash
bash infra/caddy/check-live-headers.sh
# erwartet: "Security-Header wie im Snippet, App-CSP wie in lumen.caddyfile (2 URL(s))", Exit 0
curl -s -o /dev/null -w '%{http_code}\n' https://lumen.mr-development.de/lumen-images/   # 404
```

`check-live-headers.sh` vergleicht die Security-Header mit
`infra/caddy/security_headers.snippet.caddy` und die App-CSP mit
`infra/caddy/lumen.caddyfile`. Drift (Exit 1) heisst meist: der Caddy-Block im
Cluster-Caddyfile ist alt. `deploy.sh` erneut laufen lassen (tauscht den Block).

Abschliessend MRD-Cluster-Status aktualisieren (`PUT /clusters/:id/status`).
