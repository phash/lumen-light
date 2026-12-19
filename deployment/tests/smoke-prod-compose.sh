#!/usr/bin/env bash
# Smoke-Test fuer deployment/docker-compose.prod.yml (ohne Keycloak/Caddy):
# baut API + Web, faehrt db/redis/api/web mit read_only-Rootfs hoch und
# spielt den deploy.sh-Ablauf nach: Rollen-Script, Migration als
# lumen_migrator per `compose run`, Start der API ohne Migration
# (LUMEN_MIGRATE_ON_START=0), dann Health, read_only, DB-Rechte, Janitor,
# Releases-Ordner (/downloads/, N9), danach Restore-Rundlauf wie im Runbook
# (Dump, leere DBs, Rollen, Restore, Rollen, API als lumen_app).
# Seit N9 ohne Garage: kein S3-Dienst, kein Bucket-Export.
# Eigener Projektname + Containernamen, raeumt sich selbst ab
# (down -v nur fuer dieses Smoke-Projekt).
#   bash deployment/tests/smoke-prod-compose.sh   (testbox, ~5-10 min)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
docker info >/dev/null 2>&1 || { echo "skip docker nicht verfuegbar"; exit 0; }
FAIL=0
ok() { echo "ok   $1"; }
bad() { echo "FAIL $1"; FAIL=1; }
P="lumen-smoke-$$"
T="$(mktemp -d)"
NET_CREATED=0
cleanup() {
  docker compose -p "$P" -f "$ROOT/deployment/docker-compose.prod.yml" -f "$T/override.yml" \
    --env-file "$T/.env" down -v --rmi local --remove-orphans >/dev/null 2>&1 || true
  # Volume aus dem Vorzustand-Override (redis-old.yml) kennt die Prod-Datei nicht.
  docker volume rm "${P}_lumen-redis-data" >/dev/null 2>&1 || true
  if [ "$NET_CREATED" = 1 ]; then docker network rm caddy-proxy >/dev/null 2>&1 || true; fi
  rm -rf "$T"
}
trap cleanup EXIT

hex() { openssl rand -hex "$1"; }
cat > "$T/.env" <<EOF
POSTGRES_USER=lumen
POSTGRES_PASSWORD=$(hex 16)
POSTGRES_DB=lumen
LUMEN_DB_APP_PASSWORD=$(hex 16)
LUMEN_DB_MIGRATOR_PASSWORD=$(hex 16)
KEYCLOAK_DB_PASSWORD=$(hex 16)
KC_HOSTNAME=http://localhost/auth
KEYCLOAK_ISSUER=http://localhost/auth/realms/lumen
KEYCLOAK_AUDIENCE=lumen-api
CORS_ORIGIN=http://localhost
EOF
chmod 600 "$T/.env"
# shellcheck source=../lib/env.sh
. "$ROOT/deployment/lib/env.sh"
# shellcheck source=../lib/ops.sh
. "$ROOT/deployment/lib/ops.sh"
load_dotenv "$T/.env"
echo 'window.__APP_CONFIG__ = {};' > "$T/config.js"
# Releases-Ordner: Temp-Verzeichnis statt /srv/lumen/releases (der Host-Pfad
# bleibt unberuehrt; compose ersetzt den Mount mit gleichem Ziel).
mkdir -p "$T/releases"; chmod 755 "$T/releases"
# Eigene Containernamen (Prod-Namen koennten auf dem Host belegt sein),
# config.js und Releases aus dem Temp-Verzeichnis.
python3 - "$T/override.yml" "$P" "$T/config.js" "$T/releases" <<'PY'
import sys
path, p, cfg, rel = sys.argv[1:5]
svcs = ["lumen-db", "lumen-redis", "lumen-keycloak", "lumen-api", "lumen-web"]
out = ["services:"]
for s in svcs:
    out.append(f"  {s}:")
    out.append(f"    container_name: {p}-{s}")
    if s == "lumen-web":
        out.append("    volumes:")
        out.append(f"      - {cfg}:/usr/share/nginx/html/config.js:ro")
        out.append(f"      - {rel}:/srv/releases:ro")
open(path, "w").write("\n".join(out) + "\n")
PY
C=(docker compose -p "$P" -f "$ROOT/deployment/docker-compose.prod.yml" -f "$T/override.yml" --env-file "$T/.env")

if ! docker network inspect caddy-proxy >/dev/null 2>&1; then
  docker network create caddy-proxy >/dev/null; NET_CREATED=1
fi

"${C[@]}" config -q && ok "compose config gueltig" || bad "compose config"
# Jeder Service ausser Keycloak hat read_only.
RO="$("${C[@]}" config --format json | python3 -c '
import json, sys
s = json.load(sys.stdin)["services"]
print(",".join(sorted(k for k, v in s.items() if not v.get("read_only"))))')"
[ "$RO" = "lumen-keycloak" ] && ok "read_only ueberall ausser Keycloak" || bad "read_only fehlt bei: $RO"
DIG="$("${C[@]}" config --format json | python3 -c '
import json, sys
s = json.load(sys.stdin)["services"]
print(",".join(sorted(k for k, v in s.items() if "image" in v and "build" not in v and "@sha256:" not in v["image"])))')"
[ -z "$DIG" ] && ok "alle Service-Images per Digest gepinnt" || bad "ohne Digest: $DIG"
# Garage ist weg (N9): kein Service, kein Volume, keine GARAGE_*-Variable.
GAR="$("${C[@]}" config --format json | python3 -c '
import json, sys
c = json.load(sys.stdin)
hits = [k for k in c.get("services", {}) if "garage" in k or "s3" in k]
hits += [k for k in c.get("volumes", {}) if "garage" in k or "minio" in k]
hits += [f"{k}:{e}" for k, v in c.get("services", {}).items() for e in (v.get("environment") or {}) if e.startswith("GARAGE_")]
print(",".join(hits))')"
[ -z "$GAR" ] && ok "compose ohne Garage/S3" || bad "Garage-Reste: $GAR"
# Redis ohne Persistenz (N9, Datenschutz: Download-Salz nie auf Platte):
# kein Volume, --save "" und --appendonly no.
RED="$("${C[@]}" config --format json | python3 -c '
import json, sys
c = json.load(sys.stdin)
r = c["services"]["lumen-redis"]
cmd = r.get("command") or []
ok = (not r.get("volumes") and "lumen-redis-data" not in c.get("volumes", {})
      and cmd[cmd.index("--save") + 1] == "" and cmd[cmd.index("--appendonly") + 1] == "no")
print("ok" if ok else (r.get("volumes"), cmd))')"
[ "$RED" = ok ] && ok "lumen-redis ohne Volume und ohne Persistenz" || bad "lumen-redis persistiert: $RED"
# Prod-Datei (ohne Override): Releases-Mount read-only mit create_host_path.
# compose config gibt create_host_path nur aus, wenn es false ist (true = Standard).
REL="$(docker compose -p "$P" -f "$ROOT/deployment/docker-compose.prod.yml" --env-file "$T/.env" config --format json | python3 -c '
import json, sys
v = json.load(sys.stdin)["services"]["lumen-web"]["volumes"]
m = [x for x in v if x.get("target") == "/srv/releases"]
print("ok" if len(m) == 1 and m[0].get("source") == "/srv/lumen/releases" and m[0].get("read_only")
      and m[0].get("bind", {}).get("create_host_path", True) is not False else m)')"
[ "$REL" = ok ] && ok "lumen-web: /srv/lumen/releases -> /srv/releases (ro, create_host_path)" || bad "Releases-Mount: $REL"

echo "--- build (api, web)"
"${C[@]}" build lumen-api lumen-web >"$T/build.log" 2>&1 || { tail -40 "$T/build.log"; bad "build"; exit 1; }
ok "build api + web"

echo "--- db + Rollen + Migration als lumen_migrator"
"${C[@]}" up -d --wait --wait-timeout 120 lumen-db
roles() {
  "${C[@]}" exec -T -e LUMEN_DB_APP_PASSWORD -e KEYCLOAK_DB_PASSWORD -e LUMEN_DB_MIGRATOR_PASSWORD \
    lumen-db bash -euo pipefail -s < "$ROOT/deployment/initdb/02-app-roles.sh"
}
roles >/dev/null && ok "Rollen-Script"
export MIGRATION_DATABASE_URL="postgresql+asyncpg://lumen_migrator:${LUMEN_DB_MIGRATOR_PASSWORD}@lumen-db:5432/${POSTGRES_DB}"
if "${C[@]}" run --rm --no-deps -T -e MIGRATION_DATABASE_URL lumen-api alembic upgrade head >"$T/mig.log" 2>&1; then
  ok "alembic upgrade head als lumen_migrator (compose run, read_only)"
else
  tail -30 "$T/mig.log"; bad "Migration"
fi
unset MIGRATION_DATABASE_URL
roles >/dev/null
# Gegenprobe: als lumen_app (DATABASE_URL) scheitert eine Migration am DDL-Verbot.
psql_app() {
  "${C[@]}" exec -T -e PGPASSWORD="$LUMEN_DB_APP_PASSWORD" lumen-db \
    psql -X -q -v ON_ERROR_STOP=1 -h 127.0.0.1 -U lumen_app -d lumen -tAc "$1" 2>&1
}
psql_app "SELECT count(*) FROM users" >/dev/null && ok "lumen_app liest users" || bad "lumen_app SELECT"
if psql_app "CREATE TABLE smoke (id int)" >/dev/null; then bad "lumen_app darf CREATE TABLE"; else ok "lumen_app ohne DDL"; fi

echo "--- redis: alter Stand mit benanntem Volume (vor N9)"
# Vorzustand wie in Prod vor N9: lumen-redis mit lumen-redis-data:/data. Das
# folgende `up -d` mit der N9-Datei darf das Volume nicht weiterreichen.
# !override ersetzt die tmpfs-Liste (sonst doppelter Mountpunkt /data).
cat > "$T/redis-old.yml" <<'YML'
services:
  lumen-redis:
    command: ["redis-server", "--save", "60", "1000", "--appendonly", "no"]
    tmpfs: !override
      - /tmp:size=16m
    volumes:
      - lumen-redis-data:/data
volumes:
  lumen-redis-data:
YML
"${C[@]}" -f "$T/redis-old.yml" up -d --wait --wait-timeout 60 lumen-redis >"$T/redis-old.log" 2>&1 \
  || { sed 's/^/  | /' "$T/redis-old.log" | tail -20; bad "redis alter Stand"; }
docker inspect -f '{{range .Mounts}}{{.Name}} {{end}}' "$P-lumen-redis" | grep -q "${P}_lumen-redis-data" \
  && ok "Vorzustand: redis mit altem Volume" || bad "Vorzustand: altes Volume fehlt"

echo "--- redis, api, web"
EX0=("${C[@]}" exec -T)
# wie deploy.sh vor `up -d`
redis_drop_volume_container "$P-lumen-redis" lumen-redis "${C[@]}" >/dev/null
"${C[@]}" up -d lumen-redis lumen-api lumen-web >"$T/up.log" 2>&1 \
  || { tail -30 "$T/up.log"; bad "up"; }
healthy() {
  local s
  for _ in $(seq 1 60); do
    s="$(docker inspect -f '{{.State.Health.Status}}' "$P-$1" 2>/dev/null || echo none)"
    [ "$s" = healthy ] && return 0
    sleep 3
  done
  docker logs --tail 30 "$P-$1" 2>&1; return 1
}
healthy lumen-api && ok "lumen-api healthy (read_only, ohne Start-Migration)" || bad "lumen-api nicht healthy"
healthy lumen-web && ok "lumen-web healthy (read_only)" || bad "lumen-web nicht healthy"
"${C[@]}" logs lumen-api 2>&1 | grep -q "Running upgrade" && bad "lumen-api migriert beim Start" \
  || ok "lumen-api migriert nicht beim Start"
# Kein uvicorn-Access-Log (Pfad mit Query + IP); nginx loggt /api ohne Query.
docker inspect -f '{{json .Config.Cmd}}' "$P-lumen-api" | grep -q -- '--no-access-log' \
  && ok "lumen-api ohne uvicorn-Access-Log" || bad "lumen-api: --no-access-log fehlt"
"${EX0[@]}" lumen-redis redis-cli CONFIG GET save | tail -n1 | grep -qx '' \
  && ok "redis: save leer (live)" || bad "redis: save nicht leer"
healthy lumen-redis && ok "lumen-redis healthy (tmpfs /data, chown im Entrypoint)" || bad "lumen-redis nicht healthy"
MNT="$(docker inspect -f '{{range .Mounts}}{{.Type}}:{{.Name}}:{{.Destination}} {{end}}' "$P-lumen-redis")"
[ -z "${MNT// /}" ] && ok "lumen-redis ohne Volume nach Neuanlage (altes nicht weitergereicht)" \
  || bad "lumen-redis Mounts: $MNT"
docker inspect -f '{{json .HostConfig.Tmpfs}}' "$P-lumen-redis" | grep -q '"/data"' \
  && ok "lumen-redis: /data ist tmpfs" || bad "lumen-redis: /data kein tmpfs"
docker volume rm "${P}_lumen-redis-data" >/dev/null \
  && ok "altes Redis-Volume loeschbar (nicht in Benutzung)" || bad "altes Redis-Volume in Benutzung"

EX=("${C[@]}" exec -T)
"${EX[@]}" lumen-api curl -fsS http://lumen-web:8080/ >/dev/null && ok "web liefert / aus" || bad "web /"
"${EX[@]}" lumen-api curl -fsS http://lumen-web:8080/api/v1/health >/dev/null \
  && ok "web -> api Proxy (/api/v1/health)" || bad "web -> api"
"${EX[@]}" lumen-api sh -c 'touch /app/x' 2>/dev/null && bad "api: /app beschreibbar" || ok "api: Root-FS read-only"
"${EX[@]}" lumen-api sh -c 'touch /tmp/x' && ok "api: /tmp beschreibbar" || bad "api: /tmp"
"${EX[@]}" lumen-web sh -c 'touch /usr/share/nginx/html/x' 2>/dev/null && bad "web: html beschreibbar" || ok "web: Root-FS read-only"
"${EX[@]}" lumen-db sh -c 'touch /x' 2>/dev/null && bad "db: Root-FS beschreibbar" || ok "db: Root-FS read-only"

echo "--- Releases-Ordner (/downloads/, N9)"
code_web() { "${EX[@]}" lumen-api curl -s -o /dev/null -w '%{http_code}' "http://lumen-web:8080$1"; }
c="$(code_web /downloads/releases.json)"
[ "$c" = 404 ] && ok "ohne releases.json: 404" || bad "ohne releases.json: $c statt 404"
echo '{"releases":[]}' > "$T/releases/releases.json"; chmod 644 "$T/releases/releases.json"
c="$(code_web /downloads/releases.json)"
[ "$c" = 200 ] && ok "mit releases.json: 200" || bad "mit releases.json: $c statt 200"
"${EX[@]}" lumen-web sh -c 'touch /srv/releases/x' 2>/dev/null && bad "web: Releases beschreibbar" || ok "web: Releases read-only"
c="$(code_web /lumen-images/)"
[ "$c" = 404 ] && ok "/lumen-images/: 404" || bad "/lumen-images/: $c statt 404"

echo "--- Janitor (wie Cron, als lumen_app)"
if "${EX[@]}" lumen-api python -m scripts.janitor >"$T/janitor.json" 2>"$T/janitor.err"; then
  ok "Janitor laeuft als lumen_app: $(head -c 200 "$T/janitor.json")"
else
  bad "Janitor: $(cat "$T/janitor.json" "$T/janitor.err" | tail -5)"
fi

echo "--- Restore-Rundlauf (Runbook \"Restore in Prod\": Dump -> leere DBs -> Rollen -> psql ON_ERROR_STOP -> Rollen)"
# Testdaten als Laufzeit-Rolle: ein User.
psql_app "INSERT INTO users (id, keycloak_sub, email) VALUES (gen_random_uuid(), 'smoke-restore', 'restore@example.org')" >/dev/null \
  || bad "Testdaten: users"
USER_ID="$(psql_app "SELECT id FROM users WHERE keycloak_sub = 'smoke-restore'")"
psql_su() { "${C[@]}" exec -T lumen-db psql -X -q -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" "$@"; }
counts() { psql_su -d "$POSTGRES_DB" -tAc "SELECT (SELECT count(*) FROM users) || '/' || (SELECT count(*) FROM presets) || '/' || (SELECT version_num FROM alembic_version)"; }
PRE="$(counts)"
"${C[@]}" exec -T lumen-db pg_dump -U "$POSTGRES_USER" "$POSTGRES_DB" > "$T/lumen-db.sql"
"${C[@]}" exec -T lumen-db pg_dump -U "$POSTGRES_USER" keycloak > "$T/keycloak-db.sql"
[ -s "$T/lumen-db.sql" ] && ok "pg_dump lumen + keycloak" || bad "pg_dump"
"${C[@]}" stop lumen-web lumen-api >/dev/null 2>&1
psql_su -d postgres \
  -c "DROP DATABASE \"$POSTGRES_DB\" WITH (FORCE)" -c "CREATE DATABASE \"$POSTGRES_DB\"" \
  -c 'DROP DATABASE keycloak WITH (FORCE)' -c 'CREATE DATABASE keycloak' >/dev/null \
  && ok "DBs geleert" || bad "DROP/CREATE DATABASE"
roles >/dev/null && ok "Rollen-Script auf leeren DBs" || bad "Rollen-Script vor Restore"
if psql_su -d "$POSTGRES_DB" < "$T/lumen-db.sql" >"$T/restore.log" 2>&1 \
   && psql_su -d keycloak < "$T/keycloak-db.sql" >>"$T/restore.log" 2>&1; then
  ok "Restore mit ON_ERROR_STOP=1"
else
  tail -20 "$T/restore.log"; bad "Restore"
fi
roles >/dev/null && ok "Rollen-Script nach Restore" || bad "Rollen-Script nach Restore"
eq_ok() { if [ "$2" = "$3" ]; then ok "$1 ($2)"; else bad "$1: erwartet [$3], bekommen [$2]"; fi; }
eq_ok "Restore: users/presets/alembic wie vor dem Dump" "$(counts)" "$PRE"
"${C[@]}" up -d lumen-api lumen-web >"$T/up2.log" 2>&1 || { tail -20 "$T/up2.log"; bad "up nach Restore"; }
healthy lumen-api && ok "lumen-api healthy nach Restore" || bad "lumen-api nach Restore"
healthy lumen-web && ok "lumen-web healthy nach Restore" || bad "lumen-web nach Restore"
"${EX[@]}" lumen-api curl -fsS http://lumen-web:8080/api/v1/health >/dev/null \
  && ok "nach Restore: /api/v1/health" || bad "nach Restore: health"
psql_app "UPDATE users SET email = 'restore2@example.org' WHERE id = '$USER_ID'" >/dev/null \
  && ok "nach Restore: lumen_app schreibt (UPDATE users)" || bad "nach Restore: UPDATE als lumen_app"
psql_app "INSERT INTO users (id, keycloak_sub, email) VALUES (gen_random_uuid(), 'smoke-restore-2', 'r3@example.org')" >/dev/null \
  && ok "nach Restore: lumen_app schreibt (INSERT users)" || bad "nach Restore: INSERT als lumen_app"
if psql_app "CREATE TABLE smoke2 (id int)" >/dev/null; then bad "nach Restore: lumen_app darf DDL"; else ok "nach Restore: lumen_app ohne DDL"; fi
CUR="$("${EX[@]}" lumen-api alembic current 2>/dev/null | tail -n 1 || true)"
HEAD="$("${EX[@]}" lumen-api alembic heads 2>/dev/null | tail -n 1 || true)"
if [ -n "$CUR" ]; then eq_ok "nach Restore: alembic current = head" "$CUR" "$HEAD"; else bad "nach Restore: alembic current leer"; fi

[ "$FAIL" = 0 ] && echo "ALLE TESTS OK" || { echo "TESTS FEHLGESCHLAGEN"; exit 1; }
