#!/usr/bin/env bash
# Tests fuer Prod-Compose-Projektname und Runbook-Befehle (Rollback, Restore):
#   - docker-compose.prod.yml heisst ohne -p/COMPOSE_PROJECT_NAME "lumen"
#     (sonst Projekt "deployment": Namenskonflikt mit lumen-db, beim
#     Umgehen leere deployment_*-Volumes)
#   - jeder Prod-compose-Befehl im Runbook nennt -p lumen
#   - Rollback: Schema-Downgrade mit dem NOCH aktuellen Image, also vor
#     git checkout (das alte Image kennt die neuere Revision nicht)
#   - Alembic-Dateiname = Revision-ID (darauf baut das Rollback-Rezept)
#   bash deployment/tests/test-runbook.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RB="$ROOT/infra/deployment-runbook.md"
FAIL=0
eq() { if [ "$2" == "$3" ]; then echo "ok   $1"; else echo "FAIL $1: erwartet [$3], bekommen [$2]"; FAIL=1; fi; }

# --- Projektname ---
if docker compose version >/dev/null 2>&1; then
  NAME="$(cd "$ROOT" && env -u COMPOSE_PROJECT_NAME docker compose -f deployment/docker-compose.prod.yml \
            config --no-interpolate --format json | python3 -c 'import json,sys;print(json.load(sys.stdin).get("name",""))')"
  eq "compose-Projektname ohne -p (docker compose config)" "$NAME" lumen
else
  echo "skip docker compose fehlt, nur Textpruefung"
fi
eq "docker-compose.prod.yml: top-level name: lumen" "$(grep -c '^name: lumen$' "$ROOT/deployment/docker-compose.prod.yml" || true)" 1

# --- Runbook: Prod-compose immer mit -p lumen ---
BAD="$(grep -n 'docker compose' "$RB" | grep -v 'docker-compose.dev.yml' | grep -v -- '-p lumen' || true)"
eq "Runbook: jeder docker-compose-Aufruf mit -p lumen" "$BAD" ""

# --- Rollback-Abschnitt: Downgrade vor checkout ---
RES="$(python3 - "$RB" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
m = re.search(r"^## Rollback\n(.*?)(?=^## )", text, re.S | re.M)
if not m:
    print("kein Abschnitt"); sys.exit(0)
# Nur die Befehle (```bash-Bloecke), nicht der erklaerende Text.
sec = "\n".join(re.findall(r"```bash\n(.*?)```", m.group(1), re.S))
down = sec.find("alembic downgrade")
co = sec.find("\ngit checkout")
build = sec.find(" build ")
if down < 0 or co < 0 or build < 0:
    print("Befehle fehlen (downgrade=%d checkout=%d build=%d)" % (down, co, build))
elif not (down < co < build):
    print("Reihenfolge falsch (downgrade=%d checkout=%d build=%d)" % (down, co, build))
elif "downgrade -1" in sec:
    print("downgrade -1 statt Ziel-Revision")
else:
    print("ok")
PY
)"
eq "Rollback: Downgrade (Ziel-Revision) vor checkout und build" "$RES" ok

# --- Alembic: Dateiname = Revision-ID ---
MISMATCH=""
for f in "$ROOT"/backend/alembic/versions/[0-9]*.py; do
  stem="$(basename "$f" .py)"
  rev="$(sed -n 's/^revision = "\(.*\)"$/\1/p' "$f")"
  [ "$rev" = "$stem" ] || MISMATCH="$MISMATCH $stem->$rev"
done
eq "Alembic: jede Revision-ID = Dateiname" "$MISMATCH" ""

[ "$FAIL" = 0 ] && echo "ALLE TESTS OK" || { echo "TESTS FEHLGESCHLAGEN"; exit 1; }
