#!/usr/bin/env bash
# N9 Ende-zu-Ende: echter Stack (Postgres, Keycloak unter /auth, Backend, nginx als gemeinsamer
# Ursprung) und der lumen-net-Test `e2e_echter_stack` (Anmelden ueber das Keycloak-Formular,
# Handle, Veroeffentlichen, anonym Liste/Vorschau/Download, Zurueckziehen, Abmelden).
#
# Aufruf aus beliebigem Ordner: desktop/scripts/n9-e2e.sh
# Braucht Docker (Compose), python3, cargo. Ports (nur 127.0.0.1, Container mit network_mode host):
# 18480 Ursprung (nginx), 18481 Keycloak, 18482 Backend, 5443 Postgres. Raeumt immer auf (`docker compose down`
# ohne -v; der Stack hat kein Volume) und beendet das Backend.
# Feste Ports und fester Compose-Projektname: ein Lauf zur Zeit je Rechner. Eine Sperre (`flock`
# auf LUMEN_E2E_LOCK, Standard /tmp/lumen-n9-e2e.lock) umschliesst den ganzen Lauf samt Aufraeumen;
# ein zweiter Lauf (z. B. paralleler tb-ci-Slot) wartet bis zu 30 Minuten.
set -euo pipefail

LOCK="${LUMEN_E2E_LOCK:-/tmp/lumen-n9-e2e.lock}"
exec 9>>"$LOCK"
if ! flock -n 9; then
    echo "n9-e2e: anderer Lauf haelt $LOCK, warte"
    flock -w 1800 9 || { echo "n9-e2e: Sperre $LOCK nach 30 min nicht frei" >&2; exit 1; }
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
COMPOSE=(docker compose -p lumen-n9-e2e -f "$ROOT/deployment/docker-compose.e2e.yml")
ORIGIN="http://127.0.0.1:18480"
KC_DIRECT="http://127.0.0.1:18481/auth"
API_PID=""
START=$(date +%s)

aufraeumen() {
    if [ -n "$API_PID" ]; then
        kill "$API_PID" 2>/dev/null || true
        wait "$API_PID" 2>/dev/null || true
    fi
    "${COMPOSE[@]}" down --remove-orphans >/dev/null 2>&1 || true
}
trap aufraeumen EXIT

warte() { # warte <beschreibung> <sekunden> <befehl...>
    local was="$1" max="$2"
    shift 2
    local i=0
    until "$@" >/dev/null 2>&1; do
        i=$((i + 1))
        if [ "$i" -ge "$max" ]; then
            echo "n9-e2e: $was nicht bereit nach ${max} s" >&2
            return 1
        fi
        sleep 1
    done
}

echo "n9-e2e: Stack hoch"
"${COMPOSE[@]}" up -d
warte "Postgres" 60 "${COMPOSE[@]}" exec -T postgres pg_isready -h 127.0.0.1 -p 5443 -U lumen
warte "Keycloak" 180 curl -fs "$KC_DIRECT/realms/lumen/.well-known/openid-configuration"

echo "n9-e2e: Backend"
cd "$ROOT/backend"
if [ ! -x .venv/bin/uvicorn ] || [ ! -x .venv/bin/alembic ]; then
    python3 -m venv .venv
    .venv/bin/pip install -q --upgrade pip
    .venv/bin/pip install -q -r requirements.txt
fi
export DATABASE_URL="postgresql+asyncpg://lumen:lumen@127.0.0.1:5443/lumen"
.venv/bin/alembic upgrade head
DATABASE_URL="$DATABASE_URL" \
    KEYCLOAK_ISSUER="$ORIGIN/auth/realms/lumen" \
    KEYCLOAK_AUDIENCE="lumen-api" \
    KEYCLOAK_INTERNAL_URL="$KC_DIRECT" \
    CORS_ORIGIN="$ORIGIN" \
    .venv/bin/uvicorn app.main:app --host 127.0.0.1 --port 18482 --no-access-log &
API_PID=$!
warte "Backend ueber den Ursprung" 60 curl -fs "$ORIGIN/api/v1/meta"
curl -fs "$ORIGIN/auth/realms/lumen/.well-known/openid-configuration" >/dev/null

echo "n9-e2e: Testnutzer"
SUFFIX="$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"
E2E_USER="e2e-$SUFFIX@local.test"
E2E_PASSWORD="pw-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
ADMIN_TOKEN="$(curl -fs -X POST "$KC_DIRECT/realms/master/protocol/openid-connect/token" \
    -d "username=admin&password=admin&grant_type=password&client_id=admin-cli" |
    python3 -c 'import sys, json; print(json.load(sys.stdin)["access_token"])')"
python3 -c '
import json, sys
user, pw = sys.argv[1], sys.argv[2]
print(json.dumps({
    "username": user, "email": user, "firstName": "E2E", "lastName": "Lumen",
    "enabled": True, "emailVerified": True, "requiredActions": [],
    "credentials": [{"type": "password", "value": pw, "temporary": False}],
}))
' "$E2E_USER" "$E2E_PASSWORD" |
    curl -fs -X POST "$KC_DIRECT/admin/realms/lumen/users" \
        -H "Authorization: Bearer $ADMIN_TOKEN" -H "Content-Type: application/json" \
        --data-binary @-

echo "n9-e2e: lumen-net e2e_echter_stack"
cd "$ROOT/desktop"
T0=$(date +%s)
LUMEN_SERVER_URL="$ORIGIN" LUMEN_E2E_USER="$E2E_USER" LUMEN_E2E_PASSWORD="$E2E_PASSWORD" \
    cargo test -p lumen-net --test e2e_stack -- --ignored --exact e2e_echter_stack --nocapture
ENDE=$(date +%s)
echo "n9-e2e: GRUEN, Test $((ENDE - T0)) s, gesamt $((ENDE - START)) s (inkl. Stack und Build)"
