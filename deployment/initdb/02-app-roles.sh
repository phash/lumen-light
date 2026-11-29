#!/usr/bin/env bash
# Least-Privilege-DB-Rollen (Review M1, Audit 2026-11-28): API und Keycloak
# arbeiten NICHT als Postgres-Superuser (POSTGRES_USER), sondern als
#   lumen_migrator — Owner der App-DB ($POSTGRES_DB) und aller Objekte darin;
#                    fuehrt die Alembic-Migrationen aus (deploy.sh, DDL)
#   lumen_app      — Laufzeit-Rolle der API: NUR DML (SELECT/INSERT/UPDATE/
#                    DELETE, Sequenzen), kein CREATE/ALTER/DROP/TRUNCATE,
#                    alembic_version nur lesend. Neue Objekte des Migrators
#                    bekommt sie per ALTER DEFAULT PRIVILEGES.
#   keycloak       — Owner der DB 'keycloak' und aller Objekte darin
# POSTGRES_USER bleibt nur fuer Init/Admin/Backup (pg_dump).
#
# Migration Bestand (bis 2026-11 war lumen_app Owner): derselbe Lauf stellt
# DB + alle Objekte auf lumen_migrator um und setzt die Grants. Danach kann
# ein ALTES API-Image (migriert beim Start als lumen_app) keine neuen
# Migrationen mehr anwenden — Rollback siehe Runbook.
#
# Zwei Aufrufwege, EIN Code (idempotent, beliebig oft ausfuehrbar):
#   1. Neuinstallation: docker-entrypoint-initdb.d fuehrt das Script nach
#      01-keycloak-db.sql aus (Passwoerter aus der lumen-db-Container-Env;
#      fehlt eines, wird uebersprungen — deploy.sh holt es direkt danach nach).
#   2. Bestehende Prod: deployment/deploy.sh pipet es per
#        docker exec -i -e LUMEN_DB_APP_PASSWORD -e KEYCLOAK_DB_PASSWORD \
#          -e LUMEN_DB_MIGRATOR_PASSWORD lumen-db bash -s < deployment/initdb/02-app-roles.sh
#      BEVOR api/keycloak mit den neuen Credentials starten.
#
# Was passiert: Rollen anlegen (falls fehlend), Passwort + Attribute setzen
# (NOSUPERUSER usw.; Passwort-Rotation = .env aendern + erneut ausfuehren),
# DB-Owner umstellen, CONNECT fuer PUBLIC entziehen (keycloak kommt nicht in
# die App-DB und umgekehrt) und alle Tabellen/Sequenzen/Views/Typen/Funktionen
# im Schema public auf den neuen Owner uebertragen. REASSIGN OWNED geht NICHT:
# POSTGRES_USER ist der Bootstrap-Superuser, dessen Objekte Postgres nicht
# per REASSIGN abgibt. Extension-Objekte (pgcrypto) bleiben beim Superuser.
#
# Passwoerter gehen per Env an psql (\getenv), nicht ueber argv/ps.
# Kein `set -e`/`exit` auf Top-Level: initdb koennte das Script auch sourcen.

lumen_db_roles() {
  local su="${POSTGRES_USER:?POSTGRES_USER fehlt}"
  local appdb="${POSTGRES_DB:-$su}"
  if [ -z "${LUMEN_DB_APP_PASSWORD:-}" ] || [ -z "${KEYCLOAK_DB_PASSWORD:-}" ] \
     || [ -z "${LUMEN_DB_MIGRATOR_PASSWORD:-}" ]; then
    echo "lumen-db-roles: LUMEN_DB_APP_PASSWORD/KEYCLOAK_DB_PASSWORD/LUMEN_DB_MIGRATOR_PASSWORD leer — uebersprungen (deploy.sh holt das nach)"
    return 0
  fi
  case "$su" in
    lumen_app|keycloak|lumen_migrator)
      echo "lumen-db-roles: FEHLER — POSTGRES_USER darf nicht '$su' heissen" >&2
      return 1 ;;
  esac
  if [ "$appdb" = "keycloak" ]; then
    echo "lumen-db-roles: FEHLER — POSTGRES_DB darf nicht 'keycloak' heissen" >&2
    return 1
  fi
  local psql=(psql -X -q -v ON_ERROR_STOP=1 --username "$su" --no-password)

  # 1) Rollen + Datenbanken (cluster-weit, ueber die DB 'postgres').
  "${psql[@]}" --dbname postgres -v appdb="$appdb" <<'SQL' || return 1
\getenv app_pw LUMEN_DB_APP_PASSWORD
\getenv kc_pw KEYCLOAK_DB_PASSWORD
\getenv mig_pw LUMEN_DB_MIGRATOR_PASSWORD
SELECT 'CREATE ROLE lumen_app' WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'lumen_app')\gexec
SELECT 'CREATE ROLE keycloak' WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'keycloak')\gexec
SELECT 'CREATE ROLE lumen_migrator' WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'lumen_migrator')\gexec
-- Passwort kommt aus der Env (psql-Variable), per format(%L) sicher gequotet.
SELECT format('ALTER ROLE %I WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD %L', 'lumen_app', :'app_pw')\gexec
SELECT format('ALTER ROLE %I WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD %L', 'keycloak', :'kc_pw')\gexec
SELECT format('ALTER ROLE %I WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD %L', 'lumen_migrator', :'mig_pw')\gexec
SELECT 'CREATE DATABASE keycloak' WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = 'keycloak')\gexec
ALTER DATABASE :"appdb" OWNER TO lumen_migrator;
ALTER DATABASE keycloak OWNER TO keycloak;
-- Laeuft auch bei laufender API (deploy.sh): CONNECT fuer lumen_app ZUERST
-- geben und nie entziehen — dieser Teil laeuft wegen CREATE DATABASE ohne
-- Transaktion, ein REVOKE ALL + GRANT CONNECT liesse eine Luecke, in der
-- neue API-Verbindungen scheitern.
GRANT CONNECT ON DATABASE :"appdb" TO lumen_app;
REVOKE CONNECT, TEMPORARY ON DATABASE :"appdb" FROM PUBLIC;
REVOKE CONNECT, TEMPORARY ON DATABASE keycloak FROM PUBLIC;
-- lumen_app war bis 2026-11 DB-Owner: explizite Rechte bis auf CONNECT
-- zuruecksetzen (kein CREATE = keine Schemas, kein TEMP).
REVOKE CREATE, TEMPORARY ON DATABASE :"appdb" FROM lumen_app;
SQL

  # 2) Objekt-Ownership je DB. Ziel-Rolle per Session-GUC in den DO-Block
  #    (psql-Variablen werden in $$-Strings nicht ersetzt).
  local db target
  for pair in "$appdb:lumen_migrator" "keycloak:keycloak"; do
    db="${pair%%:*}"; target="${pair##*:}"
    "${psql[@]}" --dbname "$db" -v target="$target" <<'SQL' || return 1
SELECT set_config('lumen.target', :'target', false) \g /dev/null
DO $$
DECLARE
  tgt     text := current_setting('lumen.target');
  tgt_oid oid  := (SELECT oid FROM pg_roles WHERE rolname = current_setting('lumen.target'));
  r       record;
BEGIN
  EXECUTE format('GRANT USAGE, CREATE ON SCHEMA public TO %I', tgt);

  -- Tabellen/Views zuerst; Sequenzen danach (serial-Sequenzen wandern mit
  -- ALTER TABLE mit, Identity-Sequenzen duerfen gar nicht direkt -> Owner
  -- je Objekt frisch lesen).
  FOR r IN
    SELECT c.oid, c.relkind, format('%I.%I', n.nspname, c.relname) AS fq
      FROM pg_class c
      JOIN pg_namespace n ON n.oid = c.relnamespace
     WHERE n.nspname = 'public'
       AND c.relkind IN ('r', 'p', 'v', 'm', 'f', 'S')
       AND NOT EXISTS (SELECT FROM pg_depend d
                        WHERE d.classid = 'pg_class'::regclass
                          AND d.objid = c.oid AND d.deptype = 'e')
     ORDER BY (c.relkind = 'S'), c.relname
  LOOP
    IF (SELECT relowner FROM pg_class WHERE oid = r.oid) <> tgt_oid THEN
      EXECUTE format('ALTER %s %s OWNER TO %I',
        CASE r.relkind WHEN 'S' THEN 'SEQUENCE' WHEN 'v' THEN 'VIEW'
                       WHEN 'm' THEN 'MATERIALIZED VIEW'
                       WHEN 'f' THEN 'FOREIGN TABLE' ELSE 'TABLE' END,
        r.fq, tgt);
    END IF;
  END LOOP;

  -- Enums/Domains/Ranges (Array- und Zeilentypen folgen automatisch).
  FOR r IN
    SELECT t.typtype, format('%I.%I', n.nspname, t.typname) AS fq
      FROM pg_type t
      JOIN pg_namespace n ON n.oid = t.typnamespace
     WHERE n.nspname = 'public'
       AND t.typtype IN ('e', 'd', 'r')
       AND t.typowner <> tgt_oid
       AND NOT EXISTS (SELECT FROM pg_depend d
                        WHERE d.classid = 'pg_type'::regclass
                          AND d.objid = t.oid AND d.deptype = 'e')
  LOOP
    EXECUTE format('ALTER %s %s OWNER TO %I',
      CASE r.typtype WHEN 'd' THEN 'DOMAIN' ELSE 'TYPE' END, r.fq, tgt);
  END LOOP;

  -- Funktionen/Prozeduren (ohne Extension-Mitglieder wie pgcrypto).
  FOR r IN
    SELECT p.prokind, p.oid::regprocedure AS sig
      FROM pg_proc p
      JOIN pg_namespace n ON n.oid = p.pronamespace
     WHERE n.nspname = 'public'
       AND p.proowner <> tgt_oid
       AND NOT EXISTS (SELECT FROM pg_depend d
                        WHERE d.classid = 'pg_proc'::regclass
                          AND d.objid = p.oid AND d.deptype = 'e')
  LOOP
    EXECUTE format('ALTER %s %s OWNER TO %I',
      CASE r.prokind WHEN 'p' THEN 'PROCEDURE' WHEN 'a' THEN 'AGGREGATE'
                     ELSE 'FUNCTION' END, r.sig, tgt);
  END LOOP;
END
$$;
SQL
  done

  # 3) Laufzeit-Rolle lumen_app in der App-DB: nur DML. REVOKE ALL vorweg
  #    raeumt Alt-Rechte (TRUNCATE/REFERENCES/TRIGGER, CREATE im Schema) ab.
  #    In EINER Transaktion: die laufende API (deploy.sh ruft das Script bei
  #    laufendem Stack) sieht nur den Stand davor oder danach, nie die Luecke
  #    zwischen REVOKE und GRANT ("permission denied for table ...").
  "${psql[@]}" --single-transaction --dbname "$appdb" <<'SQL' || return 1
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
REVOKE ALL ON SCHEMA public FROM lumen_app;
GRANT USAGE ON SCHEMA public TO lumen_app;
REVOKE ALL ON ALL TABLES IN SCHEMA public FROM lumen_app;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA public FROM lumen_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO lumen_app;
GRANT USAGE, SELECT, UPDATE ON ALL SEQUENCES IN SCHEMA public TO lumen_app;
GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA public TO lumen_app;
-- Kuenftige Objekte aus Migrationen (Owner lumen_migrator).
ALTER DEFAULT PRIVILEGES FOR ROLE lumen_migrator IN SCHEMA public
  GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO lumen_app;
ALTER DEFAULT PRIVILEGES FOR ROLE lumen_migrator IN SCHEMA public
  GRANT USAGE, SELECT, UPDATE ON SEQUENCES TO lumen_app;
-- Migrationsstand nur lesbar (die API prueft ihn ggf., schreibt ihn nie).
DO $$
BEGIN
  IF to_regclass('public.alembic_version') IS NOT NULL THEN
    REVOKE INSERT, UPDATE, DELETE ON public.alembic_version FROM lumen_app;
  END IF;
END
$$;
SQL
  echo "lumen-db-roles: lumen_migrator -> ${appdb} (Owner), lumen_app (nur DML), keycloak -> keycloak ok"
}

lumen_db_roles
