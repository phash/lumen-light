#!/usr/bin/env bash
# Tests fuer deployment/initdb/02-app-roles.sh gegen ein echtes Postgres
# (gleiches Image wie Prod): Rollentrennung lumen_migrator (Owner, DDL) /
# lumen_app (nur DML), Umstellung eines Alt-Bestands (lumen_app war Owner),
# Idempotenz und der initdb-Weg bei Neuinstallation.
#   bash deployment/tests/test-db-roles.sh      (braucht Docker)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
IMAGE="${PG_TEST_IMAGE:-postgres:16.15-alpine}"
docker info >/dev/null 2>&1 || { echo "skip docker nicht verfuegbar"; exit 0; }
FAIL=0
eq() { if [ "$2" == "$3" ]; then echo "ok   $1"; else echo "FAIL $1: erwartet [$3], bekommen [$2]"; FAIL=1; fi; }
PG="lumen-test-roles-$$"; PG2="lumen-test-roles-init-$$"; PG3="lumen-test-roles-skip-$$"
T_ERR="$(mktemp)"
trap 'docker rm -f "$PG" "$PG2" "$PG3" >/dev/null 2>&1 || true; rm -f "$T_ERR"' EXIT

wait_pg() {
  for _ in $(seq 1 60); do
    docker exec "$1" pg_isready -h 127.0.0.1 -U lumen >/dev/null 2>&1 && return 0
    sleep 1
  done
  echo "FAIL $1 nicht bereit"; docker logs "$1" | tail -20; exit 1
}
su_sql() { docker exec -i "$1" psql -X -q -v ON_ERROR_STOP=1 -U lumen -d "$2" -tA; }
# SQL als Rolle ueber TCP + Passwort (prueft auch die Passwoerter).
as_role() { # container rolle passwort db sql
  docker exec -e PGPASSWORD="$3" "$1" psql -X -q -v ON_ERROR_STOP=1 -h 127.0.0.1 \
    -U "$2" -d "$4" -tAc "$5" 2>&1
}
ok_as() { # name container rolle pw db sql
  local out; if out="$(as_role "$2" "$3" "$4" "$5" "$6")"; then echo "ok   $1"
  else echo "FAIL $1: $out"; FAIL=1; fi
}
denied_as() {
  local out; if out="$(as_role "$2" "$3" "$4" "$5" "$6")"; then
    echo "FAIL $1: haette verweigert werden muessen"; FAIL=1
  else echo "ok   $1 (verweigert)"; fi
}
PWS=(-e LUMEN_DB_APP_PASSWORD=apppw -e KEYCLOAK_DB_PASSWORD=kcpw -e LUMEN_DB_MIGRATOR_PASSWORD=migpw)
run_roles() { docker exec -i "${PWS[@]}" "$1" bash -euo pipefail -s < "$ROOT/deployment/initdb/02-app-roles.sh"; }

# ===== A) Bestand (Prod vor der Umstellung): lumen_app besitzt DB + Objekte =====
docker run -d --name "$PG" -e POSTGRES_USER=lumen -e POSTGRES_PASSWORD=su \
  -e POSTGRES_DB=lumen "$IMAGE" >/dev/null
wait_pg "$PG"
su_sql "$PG" postgres <<'SQL'
CREATE DATABASE keycloak;
CREATE ROLE lumen_app LOGIN PASSWORD 'alt';
CREATE ROLE keycloak LOGIN PASSWORD 'alt';
ALTER DATABASE lumen OWNER TO lumen_app;
ALTER DATABASE keycloak OWNER TO keycloak;
SQL
su_sql "$PG" lumen <<'SQL'
CREATE EXTENSION IF NOT EXISTS pgcrypto;
CREATE TYPE image_flag AS ENUM ('none', 'pick', 'reject');
CREATE TABLE users (id serial PRIMARY KEY, name text, flag image_flag DEFAULT 'none');
CREATE TABLE alembic_version (version_num varchar(32) PRIMARY KEY);
INSERT INTO alembic_version VALUES ('014_h2b_ratings');
CREATE VIEW v_users AS SELECT id, name FROM users;
ALTER TABLE users OWNER TO lumen_app;
ALTER TABLE alembic_version OWNER TO lumen_app;
ALTER VIEW v_users OWNER TO lumen_app;
ALTER TYPE image_flag OWNER TO lumen_app;
GRANT USAGE, CREATE ON SCHEMA public TO lumen_app;
SQL

run_roles "$PG" >/dev/null
run_roles "$PG" >/dev/null && echo "ok   zweiter Lauf (idempotent)"

eq "DB-Owner = lumen_migrator" \
  "$(echo "SELECT pg_get_userbyid(datdba) FROM pg_database WHERE datname='lumen'" | su_sql "$PG" postgres)" lumen_migrator
eq "Tabellen-Owner = lumen_migrator" \
  "$(echo "SELECT string_agg(DISTINCT tableowner, ',') FROM pg_tables WHERE schemaname='public'" | su_sql "$PG" lumen)" lumen_migrator
eq "Sequenz-Owner = lumen_migrator" \
  "$(echo "SELECT pg_get_userbyid(relowner) FROM pg_class WHERE relname='users_id_seq'" | su_sql "$PG" lumen)" lumen_migrator
eq "Typ-Owner = lumen_migrator" \
  "$(echo "SELECT pg_get_userbyid(typowner) FROM pg_type WHERE typname='image_flag'" | su_sql "$PG" lumen)" lumen_migrator
eq "lumen_app besitzt nichts mehr" \
  "$(echo "SELECT count(*) FROM pg_class WHERE relowner = 'lumen_app'::regrole" | su_sql "$PG" lumen)" 0
eq "lumen_migrator ist kein Superuser" \
  "$(echo "SELECT rolsuper FROM pg_roles WHERE rolname='lumen_migrator'" | su_sql "$PG" postgres)" f

# lumen_app: DML ja, DDL nein.
ok_as "app: INSERT (inkl. Sequenz)" "$PG" lumen_app apppw lumen "INSERT INTO users(name) VALUES ('a')"
ok_as "app: SELECT" "$PG" lumen_app apppw lumen "SELECT count(*) FROM users"
ok_as "app: SELECT FOR UPDATE" "$PG" lumen_app apppw lumen "SELECT id FROM users FOR UPDATE"
ok_as "app: UPDATE" "$PG" lumen_app apppw lumen "UPDATE users SET name='b'"
ok_as "app: DELETE" "$PG" lumen_app apppw lumen "DELETE FROM users WHERE name='zzz'"
ok_as "app: View lesen" "$PG" lumen_app apppw lumen "SELECT count(*) FROM v_users"
ok_as "app: pgcrypto nutzen" "$PG" lumen_app apppw lumen "SELECT gen_random_uuid()"
ok_as "app: alembic_version lesen" "$PG" lumen_app apppw lumen "SELECT version_num FROM alembic_version"
denied_as "app: CREATE TABLE" "$PG" lumen_app apppw lumen "CREATE TABLE x (id int)"
denied_as "app: DROP TABLE" "$PG" lumen_app apppw lumen "DROP TABLE users"
denied_as "app: ALTER TABLE" "$PG" lumen_app apppw lumen "ALTER TABLE users ADD COLUMN y int"
denied_as "app: TRUNCATE" "$PG" lumen_app apppw lumen "TRUNCATE users"
denied_as "app: alembic_version aendern" "$PG" lumen_app apppw lumen "UPDATE alembic_version SET version_num='x'"
denied_as "app: CREATE SCHEMA" "$PG" lumen_app apppw lumen "CREATE SCHEMA evil"
denied_as "app: Verbindung zur keycloak-DB" "$PG" lumen_app apppw keycloak "SELECT 1"

# lumen_migrator: DDL ja; neue Objekte sind fuer lumen_app per Default-Privileges nutzbar.
ok_as "migrator: CREATE EXTENSION IF NOT EXISTS (wie Migration 001)" "$PG" lumen_migrator migpw lumen \
  "CREATE EXTENSION IF NOT EXISTS pgcrypto"
ok_as "migrator: CREATE TABLE" "$PG" lumen_migrator migpw lumen \
  "CREATE TABLE neu (id serial PRIMARY KEY, v text)"
ok_as "migrator: ALTER TABLE (Bestand)" "$PG" lumen_migrator migpw lumen "ALTER TABLE users ADD COLUMN z int"
ok_as "migrator: alembic_version schreiben" "$PG" lumen_migrator migpw lumen \
  "UPDATE alembic_version SET version_num='015_test'"
ok_as "app: neue Tabelle per Default-Privileges (INSERT + Sequenz)" "$PG" lumen_app apppw lumen \
  "INSERT INTO neu(v) VALUES ('x')"
denied_as "app: neue Tabelle droppen" "$PG" lumen_app apppw lumen "DROP TABLE neu"
denied_as "migrator: Verbindung zur keycloak-DB" "$PG" lumen_migrator migpw keycloak "SELECT 1"

# keycloak: eigene DB ja, App-DB nein.
ok_as "keycloak: eigene DB" "$PG" keycloak kcpw keycloak "CREATE TABLE kc_test (id int)"
denied_as "keycloak: App-DB" "$PG" keycloak kcpw lumen "SELECT 1"

# Nach erneutem Lauf (z. B. Passwort-Rotation) bleibt alles bestehen.
run_roles "$PG" >/dev/null
ok_as "dritter Lauf: app weiterhin DML auf neuer Tabelle" "$PG" lumen_app apppw lumen "SELECT count(*) FROM neu"
denied_as "dritter Lauf: app weiterhin ohne DDL" "$PG" lumen_app apppw lumen "CREATE TABLE y (id int)"

# ===== D) Laufende API waehrend des Rollen-Scripts (deploy.sh ruft es 2x pro
# Deploy, die alte API bedient noch): lumen_app sieht nie eine Rechte-Luecke.
# Eine Sitzung feuert ununterbrochen SELECTs (Tabellen-/Schema-Rechte), eine
# Schleife baut laufend neue Verbindungen auf (CONNECT auf der DB). =====
: > "$T_ERR"
yes 'SELECT 1 FROM users LIMIT 1;' | docker exec -i -e PGPASSWORD=apppw "$PG" \
    psql -X -q -h 127.0.0.1 -U lumen_app -d lumen -o /dev/null 2>>"$T_ERR" &
LOAD_PID=$!
docker exec -d -e PGPASSWORD=apppw "$PG" sh -c \
  'while [ ! -e /tmp/stop-conn ]; do psql -X -q -h 127.0.0.1 -U lumen_app -d lumen -tAc "SELECT 1 FROM users LIMIT 1" >/dev/null 2>>/tmp/conn.err; done'
sleep 1
for _ in $(seq 1 20); do run_roles "$PG" >/dev/null; done
docker exec "$PG" touch /tmp/stop-conn
kill "$LOAD_PID" 2>/dev/null || true
wait "$LOAD_PID" 2>/dev/null || true
sleep 1
docker exec "$PG" sh -c 'cat /tmp/conn.err 2>/dev/null' >> "$T_ERR" || true
eq "Rollen-Script 20x unter Last: keine permission-denied-Fehler fuer lumen_app" \
  "$(grep -c 'permission denied' "$T_ERR" || true)" 0
grep -m 3 'permission denied' "$T_ERR" || true

# ===== B) Neuinstallation ueber docker-entrypoint-initdb.d =====
docker run -d --name "$PG2" -e POSTGRES_USER=lumen -e POSTGRES_PASSWORD=su -e POSTGRES_DB=lumen \
  "${PWS[@]}" -v "$ROOT/deployment/initdb:/docker-entrypoint-initdb.d:ro" "$IMAGE" >/dev/null
wait_pg "$PG2"
eq "initdb: DB-Owner = lumen_migrator" \
  "$(echo "SELECT pg_get_userbyid(datdba) FROM pg_database WHERE datname='lumen'" | su_sql "$PG2" postgres)" lumen_migrator
ok_as "initdb: migrator legt Schema an" "$PG2" lumen_migrator migpw lumen "CREATE TABLE t (id serial PRIMARY KEY)"
ok_as "initdb: app nutzt es" "$PG2" lumen_app apppw lumen "INSERT INTO t DEFAULT VALUES"
denied_as "initdb: app ohne DDL" "$PG2" lumen_app apppw lumen "CREATE TABLE x (id int)"

# ===== C) initdb ohne Migrator-Passwort: ueberspringen statt Init-Abbruch =====
docker run -d --name "$PG3" -e POSTGRES_USER=lumen -e POSTGRES_PASSWORD=su -e POSTGRES_DB=lumen \
  -e LUMEN_DB_APP_PASSWORD=apppw -e KEYCLOAK_DB_PASSWORD=kcpw \
  -v "$ROOT/deployment/initdb:/docker-entrypoint-initdb.d:ro" "$IMAGE" >/dev/null
wait_pg "$PG3"
eq "initdb ohne Migrator-Passwort: Init laeuft durch, keycloak-DB da" \
  "$(echo "SELECT count(*) FROM pg_database WHERE datname='keycloak'" | su_sql "$PG3" postgres)" 1
eq "initdb ohne Migrator-Passwort: Hinweis im Log" \
  "$(docker logs "$PG3" 2>&1 | grep -c 'uebersprungen')" 1

[ "$FAIL" = 0 ] && echo "ALLE TESTS OK" || { echo "TESTS FEHLGESCHLAGEN"; exit 1; }
