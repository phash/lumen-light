# Lumen · light — Deployment auf MRD Production Cluster

**Stand:** 2026-11-28 — self-contained Stack, Garage statt MinIO, Netztrennung,
Least-Privilege-DB-Rollen (Migrations- und Laufzeitrolle getrennt), `lumen-web`
unprivilegiert auf Port 8080, Janitor-Cron, Backup mit Public-Key-Verschluesselung
und Alarm, read_only-Container, Images per Digest gepinnt.

> **Wichtig (Topologie-Korrektur):** Der Cluster hat KEIN shared Keycloak und
> KEIN shared Garage — jedes Projekt bringt seine eigenen mit. Lumen läuft
> daher **self-contained** unter EINER Domain `lumen.mr-development.de`:
> SPA + `/api` (FastAPI) + `/auth` (eigenes Keycloak, `KC_HTTP_RELATIVE_PATH=/auth`)
> + `/lumen-images` (eigenes Garage, S3, same-origin Pre-Signed POST/GET).
> **Netztrennung:** nur `lumen-web` (nginx) haengt im cluster-geteilten
> `caddy-proxy`-Netz; nginx reicht `/api`, `/auth`, `/lumen-images` ueber
> `lumen-internal` an API/Keycloak/Garage weiter (siehe `frontend/nginx.conf`).
> Der gesamte Ablauf unten ist in **`deployment/deploy.sh`** automatisiert
> (idempotent), Backups in **`deployment/backup.sh`**. Die Abschnitte 2/3
> (shared KC/Garage) sind historisch und entfallen — siehe stattdessen die
> Services `lumen-keycloak` + `lumen-garage` in `docker-compose.prod.yml`.

**Voraussetzungen:**
- VPS läuft, `caddy-proxy`-Network + `caddy-proxy`-Container existieren.
- DNS `lumen.mr-development.de` zeigt auf den VPS (✓ vorhanden).
- SSH-Zugang `musikersuche@musikersuche.org` (= 82.165.40.140).
- Mailserver-Account `noreply-lumen@mr-development.de` (für Keycloak-SMTP).

**Schnellweg (empfohlen):**
```bash
ssh musikersuche@musikersuche.org
cd /opt && git clone https://github.com/phash/lumen-light.git lumen && cd lumen
cp deployment/.env.example deployment/.env   # Secrets ausfüllen!
#   cat > deployment/config.prod.js  (liegt schon im Repo, ggf. Domain prüfen)
bash deployment/deploy.sh
```

---

## 1. Repo klonen

```bash
ssh musikersuche@82.165.40.140
cd /opt
git clone <lumen-repo> lumen
cd /opt/lumen
```

## 2. Keycloak-Realm `lumen` importieren

Cluster-Keycloak ist geteilt. Realm einmalig einspielen (überschreibt nichts, weil Realm-Name `lumen` neu ist).

**Production nutzt `lumen-realm.prod.json`** (nicht das dev-File!): `directAccessGrantsEnabled=false` (kein ROPC-Flow, schliesst Phishing/Credential-Stuffing-Vektoren), `verifyEmail=true` (Schutz gegen Sock-Puppet-Reports im Marketplace), nur die Production-Origin in den Redirect-/Web-Origins.

```bash
docker cp infra/keycloak/lumen-realm.prod.json keycloak:/tmp/lumen-realm.json
docker exec keycloak /opt/keycloak/bin/kc.sh import \
    --file /tmp/lumen-realm.json --override true
docker restart keycloak
```

> Die dev-Variante (`lumen-realm.json`) hat ROPC + verifyEmail=false aktiv, weil die Backend-Tests via Direct-Access-Grant-Flow Test-Tokens beziehen. **Dev-File niemals in Production importieren.**

**Verifizieren:**
```bash
curl -fsS https://auth.mr-development.de/realms/lumen/.well-known/openid-configuration | jq -r .issuer
# erwartet: https://auth.mr-development.de/realms/lumen
```

## 3. Garage-Bucket + Access-Key anlegen

Entfaellt als Handarbeit: `lumen-garage-init` legt Layout, Key und Bucket
beim `up -d` an. Nur die Werte in `.env` setzen (siehe Abschnitt
„Garage statt MinIO" unten).

## 4. `.env` für die Lumen-Stack erstellen

```bash
cd /opt/lumen/deployment
cp .env.example .env
```

Werte ergänzen:
```env
POSTGRES_USER=lumen
POSTGRES_PASSWORD=<openssl rand -hex 24>
POSTGRES_DB=lumen
# Least-Privilege-Rollen; leer lassen = deploy.sh generiert + traegt ein
LUMEN_DB_APP_PASSWORD=
KEYCLOAK_DB_PASSWORD=
KEYCLOAK_ISSUER=https://auth.mr-development.de/realms/lumen
KEYCLOAK_AUDIENCE=lumen-api
GARAGE_S3_ENDPOINT=http://garage:3900
GARAGE_S3_REGION=garage
GARAGE_S3_BUCKET=lumen-images
GARAGE_S3_ACCESS_KEY_ID=<aus Schritt 3>
GARAGE_S3_SECRET_ACCESS_KEY=<aus Schritt 3>
CORS_ORIGIN=https://lumen.mr-development.de
```

> Optional fuer Multi-Worker-API: `LUMEN_RATELIMIT_STORAGE=redis://lumen-redis:6379/0`
> ist im prod-compose schon als Default gesetzt. Wenn die `lumen-api`
> mit `--workers 1` laeuft (Default), ist Redis nicht zwingend
> noetig — der Counter bleibt dann pro Prozess in-memory.

## 5. Frontend Run-Time-Config schreiben

```bash
cd /opt/lumen/deployment
cat > config.prod.js <<'EOF'
window.__APP_CONFIG__ = {
  KEYCLOAK_AUTHORITY: "https://auth.mr-development.de/realms/lumen",
  KEYCLOAK_CLIENT_ID: "lumen-frontend",
  API_BASE: "/api/v1"
};
EOF
```

## 6. Stack bauen und starten

```bash
cd /opt/lumen
docker compose -p lumen -f deployment/docker-compose.prod.yml --env-file deployment/.env build --no-cache
docker compose -p lumen -f deployment/docker-compose.prod.yml --env-file deployment/.env up -d
```

Projektname immer `lumen` (wie `deploy.sh`; die Compose-Datei setzt ihn
zusaetzlich per `name: lumen`). Ohne ihn hiesse das Projekt `deployment`:
`up -d` scheitert am Namenskonflikt mit `lumen-db`, und wer die Container
wegraeumt, bekommt leere `deployment_*`-Volumes (leere App- und Keycloak-DB).

Seit 2026-11-28 migriert `lumen-api` in Prod NICHT mehr beim Start
(`LUMEN_MIGRATE_ON_START=0`): `deploy.sh` fuehrt `alembic upgrade head` vorher
als Schema-Owner `lumen_migrator` in einem Einmal-Container aus (siehe
„Least Privilege"). Ohne deploy.sh von Hand:

```bash
. deployment/lib/env.sh && load_dotenv deployment/.env
export MIGRATION_DATABASE_URL="postgresql+asyncpg://lumen_migrator:${LUMEN_DB_MIGRATOR_PASSWORD}@lumen-db:5432/${POSTGRES_DB}"
docker compose -p lumen -f deployment/docker-compose.prod.yml --env-file deployment/.env \
  run --rm --no-deps -T -e MIGRATION_DATABASE_URL lumen-api alembic upgrade head
```

## 7. Caddy-Netz

Nur `lumen-web` ist im `caddy-proxy`-Netz (Compose setzt das, kein manueller
`network connect`). API, Keycloak und Garage NICHT ins `caddy-proxy`-Netz
haengen — sonst ist die Netztrennung aufgehoben.

## 8. Caddyfile ergänzen

`/opt/caddyserver/Caddyfile` um den Block aus `infra/caddy/lumen.caddyfile` ergänzen.
Normalerweise macht das `deploy.sh` (`swap_caddy_block` in
`deployment/lib/ops.sh`): der Inhalt steht zwischen `# --- Lumen BEGIN ---`
und `# --- Lumen END ---` und wird bei jedem Deploy genau dort ersetzt
(idempotent, fremde Sites bleiben; Altformat ohne Marker wird einmal
bereinigt; die 5 neuesten `Caddyfile.bak.<ts>` bleiben). Von Hand dieselben
Marker setzen:

```bash
{ printf '\n# --- Lumen BEGIN ---\n'; cat /opt/lumen/infra/caddy/lumen.caddyfile; printf '# --- Lumen END ---\n'; } \
  >> /opt/caddyserver/Caddyfile
docker exec caddy caddy reload --config /etc/caddy/Caddyfile
```

## 9. Smoke-Test

```bash
# Health
curl -fsS https://lumen.mr-development.de/api/v1/health
# erwartet: {"status":"ok"}

# Frontend laed
curl -fsS https://lumen.mr-development.de/ | head -5
# erwartet: <!doctype html> ...

# config.js wird ausgeliefert
curl -fsS https://lumen.mr-development.de/config.js
# erwartet: window.__APP_CONFIG__ = { KEYCLOAK_AUTHORITY: ..., ... }
```

UI im Browser auf `https://lumen.mr-development.de`:
- Klick "Login" → leitet zu Keycloak
- Account anlegen
- /editor und /library sind erreichbar
- In /library ein Bild hochladen → Upload, Confirm, Liste, Delete funktionieren.

## 10. MRD-API Status-Update

```bash
curl -X PUT \
    -H "X-API-Key: $MRD_API_KEY" \
    -H "Content-Type: application/json" \
    "https://www.mr-development.de/api/v1/external/clusters/1258842b-b60b-41b8-bf21-0df6f4b21b9d/status" \
    -d '{
        "projectId": "aacc8f75-9b15-48b5-a7ce-8efa8ee01a7d",
        "status": "running",
        "deployedAt": "'"$(date -u +%FT%TZ)"'"
    }'
```

## Updates / Re-Deploys

```bash
cd /opt/lumen
bash deployment/deploy.sh
# Migrationen laufen in deploy.sh als lumen_migrator (vor dem API-Start).
```

## Security-Haertung (Stand 2026-10)

**Re-Deploy immer ueber `bash deployment/deploy.sh`** — das Script zieht vor
Image-Upgrades ein Backup, pullt Service-Images, baut mit `--pull` und
uebertraegt die Realm-Haertung (Password-Policy, Events, exakte Redirect-URIs,
Offline-Tokens nur fuer den Client `lumen-desktop`, `lumen-frontend` ohne
Client-Scope `offline_access`) per `kcadm` auf den laufenden Realm.

**Keycloak 26.1 -> 26.8:** KC migriert sein DB-Schema beim ersten Start
automatisch. deploy.sh legt vorher ein Backup an (`SKIP_BACKUP=1` zum
Ueberspringen). Bootstrap-Admin heisst jetzt `KC_BOOTSTRAP_ADMIN_*` (greift
nur bei leerer KC-DB).

**Bootstrap-Admin nicht in der Container-Env (2026-11):** In compose stehen
`KC_BOOTSTRAP_ADMIN_USERNAME/_PASSWORD` ohne Wert. `deploy.sh` exportiert sie
(aus `KC_ADMIN_USER/_PASSWORD`) NUR, wenn die DB `keycloak` noch keinen
Master-Realm hat, und erzeugt `lumen-keycloak` am Ende des Erst-Installs ohne
sie neu (Schritt 6b). Der Admin-Account bleibt in der KC-DB; `kcadm` loggt sich
weiter mit `KC_ADMIN_*` aus `.env` ein (per `docker exec -e KC_CLI_PASSWORD`).
`KC_BOOTSTRAP_ADMIN_*` NICHT in `.env` eintragen (deploy.sh bricht dann ab).
Wird das Admin-Passwort in Keycloak geaendert, `KC_ADMIN_PASSWORD` in `.env`
nachziehen — sonst scheitert Schritt 6.

**`.env` wird nicht mehr gesourct (2026-11):** `deploy.sh`/`backup.sh` lesen sie
mit `load_dotenv` (`deployment/lib/env.sh`): `KEY=WERT`, optionale `"..."`/`'...'`,
`#`-Kommentare, keine Expansion. Ein `$` in unquoted oder `"..."`-Werten bricht
ab (compose wuerde dort expandieren) — literales `$` in `'...'` setzen.
Beide Scripts erzwingen `chmod 600` auf `.env` und `BACKUP_PASSPHRASE_FILE`
und brechen ab, wenn das nicht geht (fremder Owner) und die Datei fuer
Gruppe/Andere lesbar bleibt. Tests: `bash deployment/tests/test-env.sh`.

**Keycloak-Admin-Konsole ist nicht mehr oeffentlich** (Caddy liefert 404 fuer
`/auth/admin` + `/auth/admin/*` komplett inkl. Admin-REST-API aller Realms,
sowie `/auth/realms/master/*`; nginx spiegelt das). Die API ruft die
Admin-REST-API fuer `DELETE /me` intern ueber `KEYCLOAK_INTERNAL_URL`
(`http://lumen-keycloak:8080/auth`) auf. Zugriff per SSH-Tunnel:

```bash
# auf dem VPS: Container-IP im lumen-internal-Netz ermitteln
docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' lumen-keycloak
# lokal: Tunnel aufbauen, dann http://localhost:18080/auth/admin/ oeffnen
ssh -L 18080:<kc-container-ip>:8080 root@82.165.40.140
```

Einzelne Aktionen gehen auch ohne Konsole per `kcadm` im Container, z.B.
Admin-Rolle vergeben:

```bash
KC_CLI_PASSWORD="$KC_ADMIN_PASSWORD" docker exec -e KC_CLI_PASSWORD lumen-keycloak \
  /opt/keycloak/bin/kcadm.sh config credentials --server http://localhost:8080/auth \
  --realm master --user "$KC_ADMIN_USER"
docker exec lumen-keycloak /opt/keycloak/bin/kcadm.sh add-roles -r lumen \
  --uusername <email> --rolename admin
```

**Garage statt MinIO (2026-10):** `lumen-garage` (dxflrs/garage v1.3.1,
Single-Node) ersetzt das EOL-MinIO. `lumen-garage-init` richtet Layout,
API-Key und Bucket idempotent ueber die Admin-API ein
(`backend/scripts/garage_init.py`). Der API-Key hat read+write auf genau
diesen Bucket, kein owner-Recht. Neue `.env`-Werte:

```bash
GARAGE_RPC_SECRET=$(openssl rand -hex 32)
GARAGE_ADMIN_TOKEN=$(openssl rand -hex 32)
GARAGE_S3_ENDPOINT=http://lumen-garage:3900
GARAGE_S3_REGION=garage
GARAGE_S3_ACCESS_KEY_ID=GK$(openssl rand -hex 12)
GARAGE_S3_SECRET_ACCESS_KEY=$(openssl rand -hex 32)
```

**Migration MinIO -> Garage** macht `deploy.sh` (Schritt 5b) einmalig, solange
der Alt-Container `lumen-minio` laeuft: Bucket per `scripts.s3_archive` aus
MinIO exportieren, nach Garage importieren, Manifeste (Key + Groesse)
vergleichen, Archiv verschluesselt als `bucket-minio-migration-*.tar.gz.gpg`
in `BACKUP_DIR` ablegen, `lumen-minio` entfernen. Scheitert der Abgleich,
bricht das Script ab; `lumen-minio` bleibt (ohne `caddy-proxy`-Netz) stehen. Das Volume
`lumen_lumen-minio-data` bleibt fuer einen Rollback; nach ein paar Tagen
Betrieb: `docker volume rm lumen_lumen-minio-data` und `MINIO_*` aus `.env`.

**Uploads per Pre-Signed POST:** die signierte Policy begrenzt die Groesse
(`content-length-range` = angekuendigte Dateigroesse), Key und Content-Type.
Caddy laesst auf `/lumen-images/*` nur GET/HEAD/POST durch (405 sonst) und
setzt eine Sandbox-CSP auf S3-Antworten.

## Least Privilege + KC-Account-Loeschung (Stand 2026-11)

**DB-Rollen (seit 2026-11-28 mit eigener Migrationsrolle):** API und Keycloak
laufen nicht als Postgres-Superuser.

| Rolle | Rechte | Wer nutzt sie |
|---|---|---|
| `lumen_migrator` | Owner der App-DB und aller Objekte (DDL) | nur Alembic, per `deploy.sh` (`MIGRATION_DATABASE_URL`) |
| `lumen_app` | nur `SELECT/INSERT/UPDATE/DELETE` + Sequenzen, kein `CREATE/ALTER/DROP/TRUNCATE`, `alembic_version` nur lesend; neue Tabellen per `ALTER DEFAULT PRIVILEGES` | API, Janitor, Backfills, `s3_archive` |
| `keycloak` | Owner der DB `keycloak` | Keycloak |
| `POSTGRES_USER` | Superuser | nur Init, Admin, Backup (`pg_dump`) |

CONNECT fuer PUBLIC ist auf beiden DBs entzogen. Ein Script fuer beide Wege:
`deployment/initdb/02-app-roles.sh` (Erst-Init per initdb, Bestand per
`deploy.sh` -> `ensure_db_roles`, laeuft VOR der Migration und VOR dem Start
von API/KC, nach der Migration ein zweites Mal). Idempotent;
Passwort-Rotation = Wert in `.env` aendern + `deploy.sh`.
`LUMEN_DB_MIGRATOR_PASSWORD` generiert `deploy.sh`, wenn es fehlt.
Manuell (ohne deploy.sh):

```bash
. deployment/lib/env.sh && load_dotenv deployment/.env   # .env als Daten, nicht als Shell-Code
docker exec -i -e LUMEN_DB_APP_PASSWORD -e KEYCLOAK_DB_PASSWORD -e LUMEN_DB_MIGRATOR_PASSWORD lumen-db \
  bash -euo pipefail -s < deployment/initdb/02-app-roles.sh
```

**Umstellung Bestand (einmalig, macht der erste `deploy.sh`-Lauf):** DB und
alle Objekte wandern von `lumen_app` zu `lumen_migrator` (`ALTER ... OWNER`),
`lumen_app` verliert `CREATE` im Schema und alle Nicht-DML-Rechte. Pruefen:

```bash
docker exec lumen-db psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c '\dt'    # Owner = lumen_migrator
docker exec lumen-db psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c '\ddp'   # Default-Privileges fuer lumen_app
```

**Rollback-Falle:** Ein Image von vor 2026-11-28 migriert beim Start als
`lumen_app` — mit offenen Migrationen scheitert es jetzt am DDL-Verbot. Bei
Rollback auf so einen Stand vorher die Migration als `lumen_migrator` laufen
lassen (Befehl in Abschnitt 6) bzw. `alembic downgrade` ebenso als
`lumen_migrator` (siehe „Rollback").
Tests: `bash deployment/tests/test-db-roles.sh` (echtes Postgres, auf testbox).

**Service-Account `lumen-admin`:** confidential Client nur mit
`client_credentials` und der Rolle `realm-management/manage-users`.
`deploy.sh` (Schritt 6a) legt ihn idempotent an, liest das von Keycloak
generierte Secret und schreibt `KEYCLOAK_ADMIN_CLIENT_ID/SECRET` in `.env`
(danach `lumen-api` neu erzeugt). Damit loescht `DELETE /me` auch den
Keycloak-Account. Bei jedem Lauf erzwungen: nur client_credentials (Flags
werden zurueckgelesen, Abweichung = Abbruch), Access-Token 60 s, und der
Service-Account behaelt GENAU `manage-users` (alle anderen Rollen inkl.
`default-roles-lumen` werden entfernt). Restrisiko siehe
`docs/08-risiken-offene-fragen.md` R9. Secret rotieren: in KC neu generieren
(`kcadm.sh create clients/<id>/client-secret -r lumen`) + `deploy.sh`.

**Realm-Haertung:** `deploy.sh` uebertraegt aus `lumen-realm.prod.json`
zusaetzlich `verifyEmail`, `sslRequired`, Brute-Force-Parameter,
Token-/Session-Laufzeiten (`accessTokenLifespan`, `ssoSessionMaxLifespan`,
`ssoSessionIdleTimeout`, `revokeRefreshToken`, `refreshTokenMaxReuse`) sowie
`duplicateEmailsAllowed`/`registrationAllowed` und fuer
`lumen-frontend` `directAccessGrantsEnabled=false`, Redirect-URIs,
Web-Origins und Attribute (Merge, nichts anderes wird geloescht).

**Stand 2026-11-28 (Audit):**
- **Refresh-Token-Rotation:** `revokeRefreshToken=true`, `refreshTokenMaxReuse=0`
  — jeder Refresh-Token ist einmal gueltig; wird ein schon benutzter Token
  erneut vorgelegt, beendet Keycloak die Session.
  UX-Folge: oidc-client-ts speichert den User in `sessionStorage`, also pro
  Tab. Zwei Faelle teilen trotzdem einen Refresh-Token-Strang:
  (1) ein **duplizierter Tab** kopiert den `sessionStorage` samt
  Refresh-Token; (2) ein **neuer Tab/Fenster in derselben SSO-Session**
  meldet sich ohne Passwort an und landet in derselben Keycloak-Client-
  Session (`lumen-frontend`) — Keycloak fuehrt den "aktuellen" Refresh-Token
  pro Client-Session, der neue Tab macht den des alten zum verbrauchten.
  Erneuert danach der andere Tab, legt er einen schon verbrauchten Token vor
  -> `invalid_grant`, Session weg, alle Tabs muessen neu anmelden.
  Erwartetes Verhalten, kein Fehler im Backend. Haeufen sich solche
  Meldungen, `refreshTokenMaxReuse=1` erwaegen (ein Wiederholungsversuch,
  schwaechere Diebstahl-Erkennung) statt die Rotation abzuschalten.
- **Vor dem Deploy der Re-Authentifizierung (DELETE /me, `auth_time`):**
  pruefen, dass Access-Tokens des Prod-Realms den Claim `auth_time`
  tragen (Client-Scope `basic` mit Mapper „auth_time", Default-Scope von
  `lumen-frontend`). Fehlt er, lehnt die API jedes DELETE /me mit 401
  `reauth_required` ab (fail closed, Nutzer kommen nicht mehr zur Loeschung):

  ```bash
  # VPS, nach kcadm-Login (siehe Schritt 6 in deploy.sh)
  docker exec lumen-keycloak /opt/keycloak/bin/kcadm.sh get client-scopes -r lumen \
    --fields name,protocolMappers | grep -A3 '"auth_time"'
  CID=$(docker exec lumen-keycloak /opt/keycloak/bin/kcadm.sh get clients -r lumen \
    -q clientId=lumen-frontend --fields id --format csv --noquotes)
  docker exec lumen-keycloak /opt/keycloak/bin/kcadm.sh get "clients/$CID/default-client-scopes" -r lumen \
    --fields name   # muss "basic" enthalten
  ```

  Gegenprobe im Browser: nach dem Login den Access-Token (Devtools,
  Session-Storage `oidc.user:*`) lokal dekodieren (`cut -d. -f2 | base64 -d`,
  nicht auf Web-Dekodierern einfuegen) — `auth_time` muss drinstehen.
- **Brute-Force:** `failureFactor=8` (vorher 3 — gezielte Aussperrung bekannter
  Konten war zu leicht), Wartezeit steigt weiter um 120 s bis max. 30 min.
- **Password-Policy:** zusaetzlich `maxLength(128)`; `notEmail`/`notUsername`
  bleiben. Bestehende Passwoerter gelten weiter, die Policy greift bei der
  naechsten Aenderung.
- **admin-cli ohne ROPC (B-8):** Keycloak legt `admin-cli` in jedem Realm an.
  Im Realm `lumen` ist der Password-Grant jetzt aus (`kc_harden_admin_cli`,
  Werte aus `lumen-realm.prod.json`). `kcadm` meldet sich gegen `master` an und
  braucht ihn nicht.
- **Post-Deploy-Check (Schritt 6c):** kein aktiver, nicht-bearer-only Client
  im Realm `lumen` darf `directAccessGrantsEnabled=true` haben, sonst bricht
  `deploy.sh` ab (`kc_assert_no_ropc`).
- **OTP fuer Admins:** alle **effektiven** Admins ohne OTP-Credential bekommen
  die Required Action `CONFIGURE_TOTP` (`kc_require_admin_otp`). Effektiv
  (`kc_effective_admin_ids`, wie Keycloak die Rolle ins Token schreibt):
  direkt zugewiesene Realm-Rolle `admin`; Mitglieder von Gruppen mit `admin`
  inkl. aller Untergruppen (rekursiv); Composite-Rollen (Realm- und
  Client-Rollen, transitiv), die `admin` enthalten, samt ihren Haltern und
  Gruppen. Beim naechsten Login richten sie die Authenticator-App ein; ab
  dann verlangt der Default-Browser-Flow („Browser - Conditional 2FA",
  Bedingung „user configured") das OTP bei jedem Login. Grenzen: entfernt ein
  Admin sein OTP in der Account-Konsole oder kommt ein Admin zwischen zwei
  Deploys dazu, setzt erst der naechste Deploy die Pflicht. Rollennamen auf
  dem Admin-Pfad muessen aus `[A-Za-z0-9_.:@-]` bestehen (sonst Abbruch). Abschalten: `KC_ADMIN_REQUIRE_OTP=0` in `.env`. Vor dem
  ersten Deploy damit: Authenticator-App bereithalten.
- **kcadm-Logout:** `deploy.sh` beendet am Ende (auch bei Abbruch) die
  Master-Session serverseitig (OIDC-Logout mit dem gespeicherten
  Refresh-Token, `kc_logout`) und loescht danach
  `$HOME/.keycloak/kcadm.config` im Container. Meldet der Logout
  `WARN: ... nicht serverseitig beendet`, laeuft die Session ueber die
  Idle-Zeit des Master-Realms aus; sofort beenden: KC-Admin-Konsole (Tunnel,
  siehe oben) -> Realm master -> Sessions -> Sign out.
- **OTP-Pruefung fail-closed:** `kc_require_admin_otp` bricht den Deploy mit
  `FEHLER` ab, wenn die Aufloesung scheitert (Rollen, Clients, Composites,
  Rollen-User/-Gruppen, Gruppenmitglieder oder Untergruppen nicht lesbar,
  Rolle `admin` fehlt, ungueltige ID), User oder Credentials nicht lesbar
  sind oder das Setzen von `CONFIGURE_TOTP` scheitert (Aufloesung und
  Pruefung laufen komplett in Python, die Shell sieht nur gepruefte
  User-IDs). Alle Listen werden mit `max=1000` abgefragt (Keycloak-Default
  waere 100); hat eine Liste genau 1000 Eintraege, koennte sie abgeschnitten
  sein -> ebenfalls Abbruch.
- **Registrierung** bleibt offen (Produktentscheidung, siehe
  `docs/security/2026-11-28-security-audit.md`, Massnahme 14). Bremsen heute:
  `verifyEmail`, Brute-Force-Schutz, keine Offline-Tokens.

Tests: `bash deployment/tests/test-kc-realm.sh` (importiert die Prod-Realm-JSON
in ein echtes Keycloak 26.8.1 und prueft die kcadm-Funktionen, auf testbox).

**lumen-web:** `nginxinc/nginx-unprivileged` (uid 101, Port **8080**, keine
Capabilities). Caddy routet auf `lumen-web:8080`. `lumen-db`/`lumen-redis`
laufen mit `cap_drop: ALL` + minimalem `cap_add` und `no-new-privileges`.

**Client-IP (`set_real_ip_from`) einengen:** `frontend/nginx.conf` vertraut
`X-Forwarded-For` aus allen privaten Netzen (172.16/12, 192.168/16, 10/8).
Jeder andere Container im cluster-geteilten `caddy-proxy`-Netz kann damit
eine Client-IP vorgeben (Rate-Limit-Schluessel, KC-Brute-Force-Zaehler).
In Prod auf das Subnetz des `caddy-proxy`-Netzes (oder die feste IP des
Caddy-Containers) einengen:

```bash
docker network inspect caddy-proxy --format '{{range .IPAM.Config}}{{.Subnet}}{{end}}'
# IP des Caddy-Containers IM caddy-proxy-Netz (der Container haengt in
# mehreren Netzen; docker inspect ueber alle Netze waere mehrdeutig).
# Ausgabe mit Praefix, z. B. 172.20.0.5/16 -> "set_real_ip_from 172.20.0.5;"
docker network inspect caddy-proxy \
  --format '{{range .Containers}}{{if eq .Name "caddy-proxy"}}{{.IPv4Address}}{{end}}{{end}}'
# in frontend/nginx.conf die drei set_real_ip_from-Zeilen durch genau eine
# ersetzen, z. B. "set_real_ip_from 172.20.0.0/16;", committen, deployen.
# Pruefen: Rate-Limit-Logs/KC-Events zeigen echte Client-IPs, nicht die
# Caddy-IP; ein mitgeschicktes X-Forwarded-For: 6.6.6.6 taucht nicht auf.
```

Die feste Caddy-IP haelt nur, wenn sie im Netz reserviert ist
(`ipv4_address` im Caddy-Compose) — sonst das Subnetz nehmen. Vor der
Aenderung `frontend/scripts/nginx-smoke.sh` laufen lassen (auch Gate in
`ci.sh`).

**Header live pruefen (nach jedem Deploy, der Caddy oder nginx betrifft):**

```bash
curl -sSI https://lumen.mr-development.de/ | grep -iE \
  'strict-transport-security|content-security-policy|x-content-type-options|referrer-policy|permissions-policy|x-frame-options|^server'
# erwartet: HSTS (preload), CSP, nosniff, Referrer-Policy, Permissions-Policy;
# Server ohne Versionsnummer
curl -s -o /dev/null -w '%{http_code}\n' https://lumen.mr-development.de/docs   # 404
curl -sSI https://lumen.mr-development.de/api/v1/health | grep -i '^server'      # ohne Version
```

Alternativ extern mit securityheaders.com / Mozilla Observatory (nur die
oeffentliche URL, keine Tokens).

**Garage-Bucket-Quota (Audit B-4, harte Obergrenze):** die App-Kontingente
(10 GiB pro Nutzer) zaehlen nur bestaetigte Bilder; eine Bucket-Quota
deckelt zusaetzlich alles, was am Kontingent vorbei in den Bucket kommt.
Garage-Image hat keine Shell, der Binary-Pfad ist `/garage`:

```bash
docker exec lumen-garage /garage bucket info lumen-images        # aktuelle Groesse/Objekte
docker exec lumen-garage /garage bucket set-quotas lumen-images \
  --max-size 500GiB --max-objects 2000000                          # Werte an Platte anpassen
docker exec lumen-garage /garage bucket info lumen-images        # Quota pruefen
# aufheben: --max-size none --max-objects none
```

Groesse so waehlen, dass Platte (`df -h` auf dem Volume) plus Backups
darunter bleiben; bei Erreichen lehnt Garage weitere Uploads ab (Nutzer
sehen einen Upload-Fehler) — dann Platte/Quota erhoehen.

**read_only-Rootfs (2026-11-28):** alle Container ausser `lumen-keycloak`
laufen mit `read_only: true`; beschreibbar sind nur die Volumes und kleine
tmpfs (`/tmp` fuer API und nginx, `/var/run/postgresql` + `/tmp` fuer
Postgres). Keycloak bleibt beschreibbar, weil `start` ohne `--optimized` beim
Start nach `/opt/keycloak/lib/quarkus` baut (dafuer braeuchte es ein eigenes,
vorgebautes KC-Image). Smoke-Test: `bash deployment/tests/smoke-prod-compose.sh`
(testbox; baut API + Web, spielt Rollen-Script, Migration als Migrator,
Health, read_only, Janitor und Bucket-Export durch).

**Images per Digest gepinnt (2026-11-28):** Service-Images in
`docker-compose.prod.yml` und die Basis-Images in `backend/Dockerfile` /
`frontend/Dockerfile` stehen als `<tag>@sha256:<digest>`, pnpm als exakte
Version. `deploy.sh` (`pull`, `build --pull`) holt damit exakt diese Images —
Security-Patches kommen NICHT mehr automatisch, sondern per bewusstem Update:

```bash
docker buildx imagetools inspect python:3.12.16-slim --format '{{json .Manifest.Digest}}'
# Tag + Digest gemeinsam ersetzen, testen (smoke-prod-compose.sh), deployen
```

Empfehlung: monatlich bzw. bei Advisories, oder Dependabot (`docker`,
`docker-compose`) aktualisiert Tag + Digest per PR.
Beim ersten Deploy mit den Digests erzeugt compose db/redis/keycloak/garage
einmal neu (kurzer Neustart, Volumes bleiben).

## Janitor (Cron, seit 2026-11-28)

`backend/scripts/janitor.py` raeumt abgelaufene `pending`/`failed`-Uploads und
spaete Staging-Objekte, wiederholt fehlgeschlagene S3-Prefix-Purges und
Keycloak-Loeschungen (DELETE /me) und setzt die Aufbewahrungsfristen der
Datenschutzerklaerung durch (Feedback, Meldungen, `preset_applies`). Ohne ihn
greifen diese Fristen nicht (Audit B-5).

`deploy.sh` (Schritt 6d) installiert idempotent in der Crontab des Deploy-Users
(Marker `# lumen:janitor`; Eintraege mit dem Marker werden ersetzt, fremde
bleiben):

```cron
*/5 * * * * cd /opt/lumen && bash deployment/janitor.sh >> /opt/lumen/janitor.log 2>&1 # lumen:janitor
```

und laesst den Janitor einmal sofort laufen (Probelauf, prueft auch die
DB-Rechte von `lumen_app`). Fehlt ein Backup-Eintrag (`deployment/backup.sh`)
in der Crontab, legt er ebenfalls einen an (taeglich 02:45, Marker
`# lumen:backup`); ein bestehender, unmarkierter Eintrag bleibt.
Eintraege in System-Crontabs (lesbare Dateien in `/etc/cron.d/`,
`/etc/crontab`) zaehlen mit: steht Janitor oder Backup dort, legt `deploy.sh`
keinen zweiten Eintrag in der User-Crontab an und entfernt eine frueher
gesetzte, markierte User-Zeile (`# lumen:janitor` bzw. `# lumen:backup`;
scheitert das, `WARN` — dann von Hand per `crontab -e`). Gezaehlt werden
nur Zeilen, die `/opt/lumen` (`REPO_DIR`) als Pfad enthalten, und in
`/etc/cron.d/` nur Dateinamen aus `[A-Za-z0-9_-]` — cron selbst ignoriert
`lumen.bak`, `lumen~`, `*.dpkg-old`, also zaehlen sie auch hier nicht.
**Die root-Crontab
(`sudo crontab -l -u root`) kann der Deploy-User nicht lesen** — einmalig
von Hand pruefen und doppelte Lumen-Eintraege dort entfernen. Scheitert
`crontab -l` mit etwas anderem als „no crontab for <user>" (Rechte, Spool
kaputt), bricht `deploy.sh` mit `FEHLER` ab, statt die Crontab zu
ueberschreiben.

Parallel-Laeufe verhindern zwei Locks: `flock -n` auf
`deployment/.state/janitor.lock` (Host) und ein Postgres-Advisory-Lock in
`scripts.janitor` (`pg_try_advisory_lock`, auch ueber Hosts hinweg und fuer
einen Lauf, der nach dem Host-Timeout im Container weiterlaeuft). Ist einer
gehalten, wird der Lauf mit `WARN: Janitor laeuft noch` bzw.
`WARN: Janitor uebersprungen (DB-Lock gehalten)` uebersprungen: **Exit 75**,
kein Alarm. Der Probelauf in `deploy.sh` wartet bis `JANITOR_LOCK_WAIT`
(Default 300 s) auf den Host-Lock und meldet sonst
`Janitor-Probelauf uebersprungen (Lock)` (kein Fehler). Timeouts:
im Container `timeout -k 10 250 python -m scripts.janitor`
(`JANITOR_INNER_TIMEOUT`), auf dem Host `timeout -k 20 270` um `docker exec`
als Rueckfallnetz (`JANITOR_TIMEOUT`), beide unter dem 5-min-Intervall; ein
Abbruch ergibt `rc=124` und alarmiert wie jeder Fehler.

Ist das Zustandsverzeichnis (`deployment/.state/`, `LUMEN_STATE_DIR`) nicht
anleg-/beschreibbar (Rechte, Platte voll), laeuft der Janitor ohne Host-Lock
weiter (den Schutz uebernimmt der Advisory-Lock) und alarmiert bei **jedem**
Lauf ungedrosselt (`Janitor: Zustandsverzeichnis ...`), weil auch die
Alarm-Drossel dort liegt. Beheben: `ls -ld /opt/lumen/deployment/.state`,
Besitzer = Deploy-User, `chmod 700`.

`deployment/janitor.sh` schreibt pro Lauf eine Zeile
`<ISO-Zeit> rc=<exit> <JSON-Statistik>` und alarmiert (siehe „Alarm"):
- Exit != 0 (Schritt fehlgeschlagen, `lumen-api` weg): hoechstens einmal pro
  Stunde, ein erfolgreicher Lauf setzt die Drossel zurueck.
- `keycloakGivenUp > 0`: Keycloak-Loeschungen nach 50 Versuchen aufgegeben —
  einmal pro neuem Wert, sonst taeglich. Handarbeit:

```bash
docker exec lumen-db psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" \
  -c 'SELECT * FROM keycloak_deletions ORDER BY attempts DESC'
# Ursache beheben (meist Secret von lumen-admin rotiert -> deploy.sh), KC-User
# per kcadm loeschen, Zeile entfernen.
```

Der `keycloakGivenUp`-Alarm geht NUR ueber `ALERT_CMD` raus — ohne
`ALERT_CMD` steht er nur in `janitor.log`, und ein DSGVO-Loeschauftrag
bleibt unbemerkt in Keycloak liegen. Deshalb `ALERT_CMD` setzen (siehe
„Alarm") und nach dem Einrichten einmal pruefen:
`grep -c 'keycloakGivenUp=' /opt/lumen/janitor.log` bzw. Testalarm (siehe
„Alarm").

Pruefen: `crontab -l | grep lumen:`, `tail /opt/lumen/janitor.log`. Das Log
waechst um ~100 KB/Woche; bei Bedarf per logrotate kuerzen. Der
Drossel-Zustand liegt in `deployment/.state/` (gitignored).
Tests: `bash deployment/tests/test-janitor.sh`, `bash deployment/tests/test-ops.sh`
(alle Ops-Tests: `bash deployment/tests/run.sh`, Gate `ops` in `ci.sh`).

## Alarm (`ALERT_CMD`)

`deploy.sh`, `backup.sh` und `janitor.sh` melden Fehler ueber `alert`
(`deployment/lib/ops.sh`). Ist `ALERT_CMD` in `.env` gesetzt, wird es per
`sh -c` mit der Meldung auf stdin (und in `$LUMEN_ALERT_MESSAGE`) aufgerufen,
Timeout 30 s; ein kaputtes `ALERT_CMD` bricht nichts ab. Ohne `ALERT_CMD`
landen Alarme nur im jeweiligen Log (`deploy.sh` warnt am Ende). Wegen
`$`/Leerzeichen in einfache Quotes setzen:

```bash
# ntfy (Topic-Name = Geheimnis, lang + zufaellig waehlen)
ALERT_CMD='curl -fsS -m 20 -H "Title: Lumen" --data-binary @- https://ntfy.sh/lumen-<zufall>'
# oder Mail ueber den lokalen MTA
ALERT_CMD='mail -s "Lumen-Alarm" ops@mr-development.de'
```

Testalarm (auf dem VPS als Deploy-User; laedt `.env` wie die Skripte, in
einer eigenen bash, damit nichts in der eigenen Shell haengen bleibt):

```bash
cd /opt/lumen && bash -c '. deployment/lib/env.sh && . deployment/lib/ops.sh \
  && load_dotenv deployment/.env \
  && { [ -n "${ALERT_CMD:-}" ] || { echo "ALERT_CMD leer"; exit 1; }; } \
  && alert "Testalarm $(date -Iseconds)"'
```

Erwartet: `ALERT: Testalarm ...` auf stderr und die Nachricht im Ziel (ntfy,
Mail). Steht zusaetzlich `WARN: ALERT_CMD fehlgeschlagen` da, ist der Befehl
kaputt (Netz, Topic, MTA) — `ALERT_CMD` von Hand mit
`echo test | sh -c "$ALERT_CMD"` pruefen.

## Backup

`deployment/backup.sh` (Cron auf dem VPS) sichert drei Klassen — `lumen-db`,
`keycloak-db` (beide `pg_dump`) und `bucket` (`scripts.s3_archive export`,
Objekt-Ebene als tar) — verschluesselt jede Datei per gpg und kopiert sie per
rsync offsite. Jede Klasse laeuft fuer sich: faellt eine aus, laufen die
anderen trotzdem und gehen offsite, das Script endet aber mit Exit 1 und
alarmiert (`ALERT_CMD`). Abgebrochene Laeufe hinterlassen keine
Klartext-Teildateien. `deploy.sh` ruft es vor jedem Upgrade auf (mit
`BACKUP_DIR` und `BACKUP_SKIP_BUCKET=1`: nur die DB-Dumps, die KC- und
Schema-Upgrades absichern; den Bucket sichert der naechtliche Lauf).

**Platz (Review 2026-11):** jedes Bucket-Archiv ist eine volle Kopie aller
Bilder auf derselben Platte wie DB und Garage. Vor dem Bucket-Export prueft
`backup.sh` per `df`, ob Platz fuer das letzte Bucket-Archiv (x2 mit
Verschluesselung, +10 %) plus `BACKUP_FREE_MARGIN_MB` (Default 2048) frei ist.
Sonst faellt nur die Klasse `bucket` aus (Alarm „zu wenig Platz", Exit 1),
die DB-Dumps laufen weiter. Lokal bleiben hoechstens `BACKUP_BUCKET_KEEP`
(Default 3, `0` = ohne Obergrenze) Bucket-Archive; offsite gelten 30 Tage.
Faustregel Platte: Bucket x (`BACKUP_BUCKET_KEEP` + 2) + DB + Reserve.

**Verschwundene Objekte:** Objekte, die waehrend des Exports geloescht werden
(Janitor, DELETE /images, DELETE /me), fehlen im Bucket-Archiv, ihre Zeilen
stehen aber im davor gezogenen DB-Dump. `backup.sh` alarmiert bei
„N verschwunden" > 0; nach einem Restore zeigt der Abgleich unter
„Restore in Prod" die betroffenen Keys.

**`BACKUP_DIR`:** aus `.env`, sonst `/opt/lumen/backups` (falls vorhanden —
heutiges Prod), sonst `/opt/backups/lumen`. Empfehlung: in `.env` explizit
`BACKUP_DIR=/opt/lumen/backups` setzen.

**Aufbewahrung lokal (je Klasse):** Archive aelter als `RETENTION_DAYS`
(Default 14) werden geloescht, aber nur, wenn die Klasse im aktuellen Lauf
erfolgreich war, und die `BACKUP_KEEP_MIN` (Default 3) neuesten Archive der
Klasse bleiben immer. Ein dauerhaft ausfallender Bucket-Export raeumt so nie
das letzte gute Bildarchiv ab (Audit B-9). Offsite: **30 Tage** per Cron am
Ziel (unten).

### Verschluesselung: Public Key statt Passphrase (empfohlen)

Mit `BACKUP_GPG_RECIPIENT_FILE` verschluesselt der VPS nur mit dem
oeffentlichen Schluessel; der private Schluessel liegt **nie** auf dem VPS. Ein
kompromittierter Host kann seine eigenen Backups dann nicht lesen. Liegt der
private Schluessel doch im gpg-Keyring des Cron-Users, warnt und alarmiert
`backup.sh` bei jedem Lauf. Reihenfolge: `BACKUP_GPG_RECIPIENT_FILE` >
`BACKUP_GPG_RECIPIENT` (Keyring) > `BACKUP_PASSPHRASE_FILE` (symmetrisch,
Altbetrieb).

Einmalig auf einem **vertrauenswuerdigen Rechner** (nicht auf dem VPS):

```bash
gpg --quick-gen-key "Lumen Backup <backup@lumen.mr-development.de>" ed25519 cert never
FPR=$(gpg --with-colons --list-keys backup@lumen.mr-development.de | awk -F: '/^fpr/{print $10; exit}')
gpg --quick-add-key "$FPR" cv25519 encr never
gpg --armor --export "$FPR" > lumen-backup.pub.asc
gpg --armor --export-secret-keys "$FPR" > lumen-backup.secret.asc
# lumen-backup.secret.asc + Passphrase in den Passwortmanager/Tresor (zwei Orte),
# danach lokal sicher loeschen. NIE auf den VPS kopieren.
scp lumen-backup.pub.asc musikersuche@musikersuche.org:/opt/lumen/deployment/.backup-pubkey.asc
```

Auf dem VPS in `.env`:

```bash
BACKUP_GPG_RECIPIENT_FILE=/opt/lumen/deployment/.backup-pubkey.asc
BACKUP_DIR=/opt/lumen/backups
```

Die alte `.backup-passphrase` wird dann nicht mehr benutzt (Hinweis im Log).
Sie wird aber fuer die **bisherigen** symmetrischen Archive gebraucht: offline
im Passwortmanager sichern und erst vom VPS loeschen, wenn die alten Archive
lokal und offsite abgelaufen sind (30 Tage).

### Offsite einrichten (`BACKUP_REMOTE`)

Ziel: anderer Anbieter bzw. anderer Host; der VPS darf dort nur **schreiben**
(kein Loeschen, kein Lesen), Retention am Ziel.

```bash
# Ziel-Host: eigener User + Verzeichnis, write-only rsync per Forced Command
sudo useradd -m lumenbackup && sudo -u lumenbackup mkdir -p /srv/lumen
# ~lumenbackup/.ssh/authorized_keys (rrsync liegt rsync bei, z. B. /usr/bin/rrsync):
#   restrict,command="/usr/bin/rrsync -wo /srv/lumen" ssh-ed25519 AAAA... lumen-vps
# Retention am Ziel (crontab -e als lumenbackup):
#   15 4 * * *  find /srv/lumen -maxdepth 1 -type f -name '*.gpg' -mtime +30 -delete

# VPS (Cron-User): eigener Key nur fuer das Backup, Host-Key einmal bestaetigen
ssh-keygen -t ed25519 -f ~/.ssh/lumen-backup -N '' -C lumen-vps
ssh -i ~/.ssh/lumen-backup lumenbackup@<ziel> true      # known_hosts fuellen
# ~/.ssh/config:
#   Host lumen-backup
#     HostName <ziel>
#     User lumenbackup
#     IdentityFile ~/.ssh/lumen-backup
# .env:
#   BACKUP_REMOTE=lumen-backup:          (rrsync bildet das Ziel auf /srv/lumen ab)
#   BACKUP_REQUIRE_REMOTE=1              (ab jetzt ist ein fehlendes Ziel ein Fehler)
bash deployment/backup.sh                                # einmal von Hand, "Offsite OK"
```

Alternativen: S3 mit Object Lock (Compliance-Modus, 30 Tage) oder
restic/borg im append-only-Modus. `rsync` laeuft ohne `--delete` und nimmt
nur `*.gpg`.

Ohne `BACKUP_REMOTE` gibt es bei jedem Lauf `WARN` + Alarm; mit
`BACKUP_REQUIRE_REMOTE=1` zusaetzlich Exit 1 (und damit Abbruch von
`deploy.sh` vor dem Upgrade). Default 0, damit der heutige Prod-Stand nicht
bricht — nach Einrichtung des Ziels auf 1 stellen.

### Restore-Test (nach Einrichtung, danach quartalsweise)

Auf dem Rechner mit dem privaten Schluessel, NICHT gegen Prod:

```bash
mkdir lumen-restore && cd lumen-restore
rsync -a <quelle>/ ./          # Offsite-Ziel oder VPS:/opt/lumen/backups
TS=<YYYYMMDD-HHMMSS>            # juengster vollstaendiger Lauf
gpg -d lumen-db-$TS.sql.gz.gpg    | gunzip > lumen-db.sql
gpg -d keycloak-db-$TS.sql.gz.gpg | gunzip > keycloak-db.sql
gpg -d bucket-$TS.tar.gz.gpg      | gunzip > bucket.tar
# Wegwerf-Postgres (gleiches Image wie Prod), Rollen wie in Prod anlegen
docker run -d --name lumen-restore-test -e POSTGRES_USER=lumen -e POSTGRES_PASSWORD=test \
  -e POSTGRES_DB=lumen postgres:16.15-alpine
sleep 5
docker exec -i -e LUMEN_DB_APP_PASSWORD=t -e KEYCLOAK_DB_PASSWORD=t -e LUMEN_DB_MIGRATOR_PASSWORD=t \
  lumen-restore-test bash -euo pipefail -s < <repo>/deployment/initdb/02-app-roles.sh
docker exec -i lumen-restore-test psql -v ON_ERROR_STOP=1 -U lumen -d lumen    < lumen-db.sql
docker exec -i lumen-restore-test psql -v ON_ERROR_STOP=1 -U lumen -d keycloak < keycloak-db.sql
docker exec lumen-restore-test psql -U lumen -d lumen \
  -c 'SELECT version_num FROM alembic_version' -c 'SELECT count(*) FROM users' -c 'SELECT count(*) FROM images'
docker exec lumen-restore-test psql -U lumen -d keycloak -c 'SELECT count(*) FROM user_entity'
tar -tf bucket.tar | wc -l      # Objekte im Archiv (grob gegen images-Zeilen + Derivate)
docker rm -f lumen-restore-test && cd .. && rm -rf lumen-restore
```

Ergebnis (Datum, TS, Zaehler) notieren. Schlaegt ein Schritt fehl, ist das
Backup nicht brauchbar — Ursache klaeren, bevor die Retention es abraeumt.

### Restore in Prod (Ernstfall)

Die Dumps sind Plain-SQL ohne `--clean`: nur in **leere** Datenbanken
einspielen. Entschluesselt wird auf dem Rechner mit dem privaten Schluessel
und per SSH gestreamt (Klartext landet nicht auf der VPS-Platte):

```bash
# VPS
cd /opt/lumen && . deployment/lib/env.sh && load_dotenv deployment/.env
C=(docker compose -p lumen -f deployment/docker-compose.prod.yml --env-file deployment/.env)
"${C[@]}" stop lumen-web lumen-api lumen-keycloak
docker exec lumen-db psql -U "$POSTGRES_USER" -d postgres \
  -c "DROP DATABASE \"$POSTGRES_DB\" WITH (FORCE)" -c "CREATE DATABASE \"$POSTGRES_DB\"" \
  -c 'DROP DATABASE keycloak WITH (FORCE)' -c 'CREATE DATABASE keycloak'
docker exec -i -e LUMEN_DB_APP_PASSWORD -e KEYCLOAK_DB_PASSWORD -e LUMEN_DB_MIGRATOR_PASSWORD lumen-db \
  bash -euo pipefail -s < deployment/initdb/02-app-roles.sh

# Rechner mit privatem Schluessel (-U/-d = POSTGRES_USER/POSTGRES_DB der Prod-.env)
gpg -d lumen-db-$TS.sql.gz.gpg | ssh musikersuche@musikersuche.org \
  'gunzip | docker exec -i lumen-db psql -v ON_ERROR_STOP=1 -U lumen -d lumen'
gpg -d keycloak-db-$TS.sql.gz.gpg | ssh musikersuche@musikersuche.org \
  'gunzip | docker exec -i lumen-db psql -v ON_ERROR_STOP=1 -U lumen -d keycloak'

# VPS: Rechte nachziehen (Owner -> lumen_migrator), API starten
docker exec -i -e LUMEN_DB_APP_PASSWORD -e KEYCLOAK_DB_PASSWORD -e LUMEN_DB_MIGRATOR_PASSWORD lumen-db \
  bash -euo pipefail -s < deployment/initdb/02-app-roles.sh
"${C[@]}" up -d lumen-api

# Rechner: Bucket zurueckspielen
gpg -d bucket-$TS.tar.gz.gpg | ssh musikersuche@musikersuche.org \
  'gunzip | docker exec -i lumen-api python -m scripts.s3_archive import'

# VPS: Abgleich DB <-> Bucket — Keys aus der DB, die im Bucket fehlen
# (z. B. waehrend des Exports geloescht). Leere Ausgabe = alles da.
docker exec lumen-db psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -tAc "
  SELECT bucket_key FROM images WHERE upload_state = 'ready'
  UNION SELECT thumb_key FROM images WHERE thumb_key IS NOT NULL
  UNION SELECT preview_key FROM images WHERE preview_key IS NOT NULL
  UNION SELECT preview_key FROM presets WHERE preview_key IS NOT NULL" \
  | LC_ALL=C sort -u > /tmp/lumen-db-keys
docker exec lumen-api python -m scripts.s3_archive manifest | cut -f1 | LC_ALL=C sort -u > /tmp/lumen-bucket-keys
LC_ALL=C comm -23 /tmp/lumen-db-keys /tmp/lumen-bucket-keys    # fehlende Objekte
rm -f /tmp/lumen-db-keys /tmp/lumen-bucket-keys
# Fehlende Originale: Bild ist nicht mehr nutzbar -> Zeile loeschen (Nutzer
# hatte es meist ohnehin geloescht); fehlende thumb/preview-Keys auf NULL
# setzen (Vorschau entsteht neu: backfill_thumbnails bzw. beim Oeffnen).

# VPS: normaler Deploy (Realm-Haertung, Crons, Smoke)
SKIP_PULL=1 SKIP_BACKUP=1 bash deployment/deploy.sh
```

Dumps von vor 2026-11-28 enthalten `OWNER TO lumen_app`; das zweite
`02-app-roles.sh` stellt alle Owner auf `lumen_migrator` um. Symmetrische
Altarchive: `gpg --batch --passphrase-file <passphrase> -d ...` statt `gpg -d`.

Tests: `bash deployment/tests/test-backup.sh` (Fake-docker, echtes gpg/rsync).

## Rollback

Bei kaputtem Deploy. Reihenfolge wichtig: das Schema zuerst mit dem NOCH
aktuellen `lumen-api`-Image zurueckdrehen. Nur dieses Image kennt die neueren
Revisionen; nach `git checkout` + Build bricht `alembic downgrade` mit
„Can't locate revision" ab, und `build --no-cache` hat das neue Image dann
schon ersetzt. Ziel ist der Alembic-Head des guten Commits (Dateiname =
Revision-ID, `deployment/tests/test-runbook.sh` prueft das). Migriert wird
als Schema-Owner `lumen_migrator` (`lumen_app` darf kein DDL):

```bash
cd /opt/lumen
GOOD=<last-known-good-commit>
C=(docker compose -p lumen -f deployment/docker-compose.prod.yml --env-file deployment/.env)
. deployment/lib/env.sh && load_dotenv deployment/.env

# 1) Ziel-Revision = juengste Migration im guten Commit
TARGET_REV="$(git ls-tree --name-only "$GOOD" backend/alembic/versions/ \
  | sed -n 's#^.*/\([0-9][0-9][0-9]_[A-Za-z0-9_]*\)\.py$#\1#p' | LC_ALL=C sort | tail -n 1)"
echo "Ziel-Revision: $TARGET_REV"
"${C[@]}" run --rm --no-deps -T lumen-api alembic current   # Ist-Stand

# 2) Downgrade mit dem aktuellen Image (nur wenn der Ist-Stand neuer ist)
export MIGRATION_DATABASE_URL="postgresql+asyncpg://lumen_migrator:${LUMEN_DB_MIGRATOR_PASSWORD}@lumen-db:5432/${POSTGRES_DB}"
"${C[@]}" run --rm --no-deps -T -e MIGRATION_DATABASE_URL lumen-api alembic downgrade "$TARGET_REV"
unset MIGRATION_DATABASE_URL

# 3) Erst jetzt alten Stand auschecken, bauen, starten
git checkout "$GOOD"
"${C[@]}" build --no-cache
"${C[@]}" up -d
"${C[@]}" run --rm --no-deps -T lumen-api alembic current   # = TARGET_REV
```

Ohne Schema-Aenderung zwischen gutem und kaputtem Commit entfaellt Schritt 2
(`alembic current` zeigt schon `TARGET_REV`). Downgrades verwerfen Spalten
bzw. Tabellen der neueren Migrationen samt Daten — vorher pruefen, ob das
Vor-Deploy-Backup (`lumen-db-<ts>`) da ist.

## Häufige Stolpersteine

| Symptom | Ursache | Fix |
|---|---|---|
| 502 von Caddy | Caddy-Block zeigt noch auf `lumen-web:80` (seit 2026-11: `:8080`) bzw. `lumen-web` nicht im `caddy-proxy`-Netz | `deploy.sh` erneut (tauscht den Block), `docker network inspect caddy-proxy` |
| API/KC: `password authentication failed for user "lumen_app"/"keycloak"` | Rollen-Umstellung nicht gelaufen oder Passwort in `.env` geaendert | `02-app-roles.sh` (siehe „Least Privilege") ausfuehren |
| `permission denied for schema public` / `must be owner of table` beim API-Start | altes Image migriert beim Start als `lumen_app` | Migration als `lumen_migrator` (Abschnitt 6), aktuelles Image mit `LUMEN_MIGRATE_ON_START=0` |
| `deploy.sh` bricht in 6c ab: `Clients mit Password-Grant (ROPC)` | ein Client im Realm `lumen` erlaubt ROPC | Client pruefen, `directAccessGrantsEnabled=false` (bzw. in `lumen-realm.prod.json` + `deploy.sh` aufnehmen) |
| Admin kommt nach Deploy nicht ohne OTP rein | `kc_require_admin_otp` hat `CONFIGURE_TOTP` gesetzt | Authenticator-App einrichten; Notfall: `KC_ADMIN_REQUIRE_OTP=0` + Required Action per kcadm entfernen |
| Login redirected, aber `/auth/me` ist 401 | Issuer-Mismatch zwischen `KEYCLOAK_ISSUER` und Token-`iss`-Claim | `.env`-Wert auf den exakt selben URL setzen, der im Token steht |
| Pre-Signed-URL 403 beim Browser-PUT | CORS auf dem Garage-Bucket fehlt | `garage bucket cors-set lumen-images <CORS-Konfig>` |
| Image-Confirm gibt 409 | Object liegt nicht im Bucket | Upload-PUT prüfen — Browser-Console öffnen |
| `alembic upgrade head` hängt | DB-Healthcheck nicht durch | Postgres-Logs prüfen, ggf. `docker compose -p lumen -f deployment/docker-compose.prod.yml --env-file deployment/.env down` (ohne `-v`) und wieder hoch |
