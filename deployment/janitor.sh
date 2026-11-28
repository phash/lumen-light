#!/usr/bin/env bash
# Lumen · light — Janitor-Lauf fuer Cron (Upload-Cleanup, Purge-Retry,
# Aufbewahrungsfristen, Keycloak-Loesch-Retry; backend/scripts/janitor.py).
# deploy.sh installiert den Cron-Eintrag (Marker "# lumen:janitor"):
#
#   */5 * * * * cd /opt/lumen && bash deployment/janitor.sh >> /opt/lumen/janitor.log 2>&1 # lumen:janitor
#
# Ausgabe: eine Zeile pro Lauf "<ISO-Zeit> rc=<exit> <JSON-Statistik>".
# Alarm (ALERT_CMD aus deployment/.env, siehe lib/ops.sh):
#   - Exit != 0 (Schritt fehlgeschlagen, Container weg): hoechstens 1x pro
#     Stunde; ein erfolgreicher Lauf setzt die Drossel zurueck.
#   - keycloakGivenUp > 0 (KC-Loeschung endgueltig aufgegeben -> Handarbeit):
#     einmal pro neuem Wert, sonst einmal am Tag.
# Exit-Code = Exit-Code des Janitors.
set -uo pipefail

REPO_DIR="${REPO_DIR:-/opt/lumen}"
cd "$REPO_DIR" || { echo "FEHLER: $REPO_DIR fehlt"; exit 1; }
# shellcheck source=lib/env.sh
. deployment/lib/env.sh
# shellcheck source=lib/ops.sh
. deployment/lib/ops.sh
# Nur fuer ALERT_CMD; die Janitor-Settings stehen in der Container-Env.
if [ -f deployment/.env ]; then
  ensure_private_file deployment/.env && load_dotenv deployment/.env \
    || echo "WARN: deployment/.env nicht lesbar — Alarm ohne ALERT_CMD"
fi

OUT_FILE="$(mktemp)"; ERR_FILE="$(mktemp)"
trap 'rm -f "$OUT_FILE" "$ERR_FILE"' EXIT
docker exec lumen-api python -m scripts.janitor >"$OUT_FILE" 2>"$ERR_FILE"
RC=$?
OUT="$(tr '\n' ' ' < "$OUT_FILE")"
ERR="$(tail -c 2000 "$ERR_FILE" | tr '\n' ' ')"

# Letzte JSON-Zeile auswerten: keycloakGivenUp + Namen fehlgeschlagener Schritte.
read -r GIVEN_UP STEPS < <(python3 -c '
import json, sys
stats = {}
for line in open(sys.argv[1]):
    line = line.strip()
    if line.startswith("{"):
        try:
            stats = json.loads(line)
        except ValueError:
            pass
print(int(stats.get("keycloakGivenUp") or 0), ",".join(sorted((stats.get("errors") or {}).keys())) or "-")
' "$OUT_FILE" 2>/dev/null || echo "0 -")

if [ "$RC" != 0 ]; then
  alert_throttled janitor-failed 3600 \
    "Janitor fehlgeschlagen (rc=$RC, Schritte: ${STEPS}): ${OUT:0:300} ${ERR:0:300}"
else
  alert_reset janitor-failed
fi
if [ "${GIVEN_UP:-0}" -gt 0 ] 2>/dev/null; then
  alert_throttled "janitor-givenup-$GIVEN_UP" 86400 \
    "Janitor: keycloakGivenUp=$GIVEN_UP — Keycloak-Loeschungen aufgegeben, Tabelle keycloak_deletions pruefen (Runbook, Abschnitt Janitor)"
fi

echo "$(date -Iseconds) rc=$RC ${OUT}${ERR:+ stderr: $ERR}"
exit "$RC"
