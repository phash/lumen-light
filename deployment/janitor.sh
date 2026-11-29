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
#     Stunde; ein erfolgreicher Lauf setzt die Drossel zurueck. Timeouts:
#     im Container `timeout -k 10 250` (JANITOR_INNER_TIMEOUT), auf dem Host
#     als Rueckfallnetz `timeout -k 20 270` um docker exec (JANITOR_TIMEOUT);
#     Abbruch = rc 124 (bzw. 137) — zaehlt als Fehler.
#   - Laeuft noch ein Janitor (flock auf deployment/.state/janitor.lock bzw.
#     Postgres-Advisory-Lock in scripts.janitor), wird der Lauf mit WARN
#     uebersprungen: Exit 75, kein Alarm. JANITOR_LOCK_WAIT=<sek> wartet
#     so lange auf den flock (Probelauf in deploy.sh), Default 0 = sofort.
#   - Zustandsverzeichnis/Lock-Datei unbrauchbar: ungedrosselter Alarm bei
#     jedem Lauf, der Janitor laeuft trotzdem (ohne flock; den Parallel-
#     Schutz uebernimmt der Advisory-Lock).
#   - keycloakGivenUp > 0 (KC-Loeschung endgueltig aufgegeben -> Handarbeit):
#     einmal pro neuem Wert, sonst einmal am Tag.
# Exit-Code = Exit-Code des Janitors (75 = uebersprungen).
set -uo pipefail

EX_SKIPPED=75
# Ohne REPO_DIR (Cron) das eigene Checkout, nicht fest /opt/lumen.
REPO_DIR="${REPO_DIR:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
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

LOCK_WAIT="${JANITOR_LOCK_WAIT:-0}"
[[ "$LOCK_WAIT" =~ ^[0-9]{1,5}$ ]] \
  || { echo "FEHLER: JANITOR_LOCK_WAIT='$LOCK_WAIT' ist keine Sekundenzahl"; exit 1; }

# Nie zwei Laeufe gleichzeitig (Cron alle 5 min, Probelauf in deploy.sh):
# Lock im Zustandsverzeichnis; ist er gehalten, wird der Lauf uebersprungen.
STATE_DIR="$(lumen_state_dir)"
STATE_PROBLEM=""
take_lock() { # fd 9; JANITOR_LOCK_WAIT > 0 = so lange warten
  if [ "$LOCK_WAIT" -gt 0 ]; then flock -w "$LOCK_WAIT" 9; else flock -n 9; fi
}
if ! mkdir -p "$STATE_DIR" 2>/dev/null; then
  STATE_PROBLEM="nicht anlegbar"
elif ! chmod 700 "$STATE_DIR" 2>/dev/null; then
  STATE_PROBLEM="chmod 700 fehlgeschlagen"
elif ! command -v flock >/dev/null 2>&1; then
  echo "WARN: flock fehlt (Paket util-linux) — Janitor laeuft ohne Lock" >&2
elif ! { exec 9>"$STATE_DIR/janitor.lock"; } 2>/dev/null; then
  STATE_PROBLEM="Lock-Datei janitor.lock nicht anlegbar"
elif ! take_lock; then
  echo "$(date -Iseconds) WARN: Janitor laeuft noch (Lock $STATE_DIR/janitor.lock gehalten) — Lauf uebersprungen"
  exit "$EX_SKIPPED"
fi
if [ -n "$STATE_PROBLEM" ]; then
  # Drossel und Lock liegen im Zustandsverzeichnis -> direkt alarmieren
  # (ungedrosselt) und ohne flock weiterlaufen.
  echo "$(date -Iseconds) WARN: Zustandsverzeichnis $STATE_DIR $STATE_PROBLEM — Janitor laeuft ohne Lock, Alarme ungedrosselt"
  alert "Janitor: Zustandsverzeichnis $STATE_DIR $STATE_PROBLEM (Rechte/Platte pruefen) — Lauf ohne Lock, Alarm-Drossel aus"
fi

OUT_FILE="$(mktemp)"; ERR_FILE="$(mktemp)"
trap 'rm -f "$OUT_FILE" "$ERR_FILE"' EXIT
# Timeout im Container (beendet python auch, wenn docker exec auf dem Host
# abreisst) und auf dem Host als Rueckfallnetz, beide unter dem
# Cron-Intervall (5 min); Abbruch = rc 124 (bzw. 137 nach KILL) und damit
# Alarm wie jeder andere Fehler.
timeout -k 20 "${JANITOR_TIMEOUT:-270}" \
  docker exec lumen-api timeout -k 10 "${JANITOR_INNER_TIMEOUT:-250}" python -m scripts.janitor \
  >"$OUT_FILE" 2>"$ERR_FILE" 9>&-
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

if [ "$RC" = "$EX_SKIPPED" ]; then
  # Postgres-Advisory-Lock gehalten (anderer Lauf, z. B. von einem zweiten
  # Host): kein Fehler, Drossel unveraendert.
  echo "$(date -Iseconds) WARN: Janitor uebersprungen (DB-Lock gehalten)"
elif [ "$RC" != 0 ]; then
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
