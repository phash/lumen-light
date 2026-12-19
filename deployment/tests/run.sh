#!/usr/bin/env bash
# Alle Ops-Tests (deployment/, Keycloak-Realm, DB-Rollen). Docker-Tests
# ueberspringen sich selbst, wenn kein Docker da ist.
#   bash deployment/tests/run.sh            (auf testbox ueber tb-run)
#   LUMEN_OPS_SMOKE=1 bash deployment/tests/run.sh   (+ Prod-Compose-Smoke, ~5-10 min)
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
FAILED=()
TESTS=(test-env.sh test-ops.sh test-caddy-swap.sh test-runbook.sh test-janitor.sh test-backup.sh test-db-roles.sh test-kc-realm.sh test-kc-loopback.sh)
[ "${LUMEN_OPS_SMOKE:-0}" = 1 ] && TESTS+=(smoke-prod-compose.sh)
for t in "${TESTS[@]}"; do
  echo "=== $t"
  if bash "$HERE/$t"; then echo "=== $t: ok"; else echo "=== $t: FEHLER"; FAILED+=("$t"); fi
done
if [ "${#FAILED[@]}" -gt 0 ]; then echo "Ops-Tests rot: ${FAILED[*]}"; exit 1; fi
echo "Ops-Tests gruen"
