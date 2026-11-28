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
#     Stunde; ein erfolgreicher Lauf setzt die Drossel zurueck. Haengt
#     docker exec laenger als JANITOR_TIMEOUT (270 s), bricht timeout ab
#     (rc=124) — zaehlt als Fehler.
#   - Laeuft noch ein Janitor (flock auf deployment/.state/janitor.lock),
#     wird der Lauf mit WARN uebersprungen (Exit 0).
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

# Nie zwei Laeufe gleichzeitig (Cron alle 5 min, Probelauf in deploy.sh):
# Lock im Zustandsverzeichnis; ist er gehalten, wird der Lauf uebersprungen.
STATE_DIR="$(lumen_state_dir)"
mkdir -p "$STATE_DIR" && chmod 700 "$STATE_DIR"
if command -v flock >/dev/null 2>&1; then
  exec 9>"$STATE_DIR/janitor.lock" || { echo "FEHLER: Lock-Datei $STATE_DIR/janitor.lock nicht anlegbar"; exit 1; }
  if ! flock -n 9; then
    echo "$(date -Iseconds) WARN: Janitor laeuft noch (Lock $STATE_DIR/janitor.lock gehalten) — Lauf uebersprungen"
    exit 0
  fi
else
  echo "WARN: flock fehlt (Paket util-linux) — Janitor laeuft ohne Lock" >&2
fi

OUT_FILE="$(mktemp)"; ERR_FILE="$(mktemp)"
trap 'rm -f "$OUT_FILE" "$ERR_FILE"' EXIT
# Timeout unter dem Cron-Intervall (5 min); Abbruch = rc 124 (bzw. 137 nach
# KILL) und damit Alarm wie jeder andere Fehler.
timeout -k 20 "${JANITOR_TIMEOUT:-270}" docker exec lumen-api python -m scripts.janitor >"$OUT_FILE" 2>"$ERR_FILE" 9>&-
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
