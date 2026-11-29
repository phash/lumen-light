#!/usr/bin/env bash
# Tests fuer deployment/janitor.sh (Cron-Wrapper um scripts.janitor).
# docker wird per Fake im PATH simuliert; geprueft werden Log-Zeile,
# Exit-Code und Alarm bei Exit != 0 bzw. keycloakGivenUp > 0.
#   bash deployment/tests/test-janitor.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
FAIL=0
eq() { if [ "$2" == "$3" ]; then echo "ok   $1"; else echo "FAIL $1: erwartet [$3], bekommen [$2]"; FAIL=1; fi; }

# Repo-Attrappe: echte Skripte/Libs, eigene .env mit ALERT_CMD.
mkdir -p "$T/repo/deployment" "$T/bin"
ln -s "$ROOT/deployment/lib" "$T/repo/deployment/lib"
cat > "$T/repo/deployment/.env" <<EOF
POSTGRES_USER=lumen
ALERT_CMD='cat >> $T/alerts'
EOF
chmod 600 "$T/repo/deployment/.env"
: > "$T/alerts"

# Fake-docker: gibt FAKE_OUT aus und endet mit FAKE_RC; merkt sich argv.
cat > "$T/bin/docker" <<EOF
#!/usr/bin/env bash
printf '%s\n' "\$*" >> "$T/docker.argv"
printf '%s\n' "\${FAKE_OUT:-}"
exit "\${FAKE_RC:-0}"
EOF
chmod +x "$T/bin/docker"

run() { # FAKE_OUT FAKE_RC -> rc
  local rc=0
  FAKE_OUT="$1" FAKE_RC="$2" REPO_DIR="$T/repo" PATH="$T/bin:$PATH" \
    bash "$ROOT/deployment/janitor.sh" >> "$T/janitor.log" 2>&1 || rc=$?
  return "$rc"
}
alerts() { grep -c . "$T/alerts" || true; }

OK_JSON='{"ttlMinutes": 30, "candidates": 0, "keycloakGivenUp": 0, "errors": {}}'
run "$OK_JSON" 0 && echo "ok   erfolgreicher Lauf -> Exit 0" || { echo "FAIL erfolgreicher Lauf"; FAIL=1; }
eq "kein Alarm bei Erfolg" "$(alerts)" 0
eq "docker exec lumen-api scripts.janitor mit Timeout im Container" "$(tail -1 "$T/docker.argv")" "exec lumen-api timeout -k 10 250 python -m scripts.janitor"
eq "Log enthaelt Statistik" "$(grep -c '"ttlMinutes": 30' "$T/janitor.log")" 1

# keycloakGivenUp > 0: Alarm, aber nur einmal pro Wert (Cron alle 5 min).
GU_JSON='{"ttlMinutes": 30, "keycloakGivenUp": 2, "errors": {}}'
run "$GU_JSON" 0 || true
run "$GU_JSON" 0 || true
eq "givenUp>0 -> genau ein Alarm" "$(alerts)" 1
eq "Alarm nennt givenUp" "$(grep -c 'keycloakGivenUp=2' "$T/alerts")" 1
GU3_JSON='{"ttlMinutes": 30, "keycloakGivenUp": 3, "errors": {}}'
run "$GU3_JSON" 0 || true
eq "neuer givenUp-Wert -> neuer Alarm" "$(alerts)" 2

# Exit != 0 (Fehler in einem Schritt): Alarm + Exit != 0.
ERR_JSON='{"ttlMinutes": 30, "keycloakGivenUp": 0, "errors": {"purges": "OperationalError: x"}}'
if run "$ERR_JSON" 1; then echo "FAIL Exit 1 des Janitors muss durchgereicht werden"; FAIL=1
else echo "ok   Exit != 0 wird durchgereicht"; fi
eq "Fehler -> Alarm" "$(alerts)" 3
eq "Alarm nennt den Schritt" "$(grep -c 'purges' "$T/alerts")" 1
# Gleicher Fehler 5 min spaeter: gedrosselt (1 h).
run "$ERR_JSON" 1 || true
eq "Wiederholungsfehler gedrosselt" "$(alerts)" 3
# Erfolg setzt die Drossel zurueck -> naechster Fehler alarmiert sofort.
run "$OK_JSON" 0 || true
run "$ERR_JSON" 1 || true
eq "nach Erfolg sofort wieder Alarm" "$(alerts)" 4

# Container fehlt (docker exec scheitert ohne JSON): Alarm.
if run "Error: No such container: lumen-api" 1; then echo "FAIL fehlender Container"; FAIL=1
else echo "ok   fehlender Container -> Exit != 0"; fi
eq "fehlender Container innerhalb der Drossel -> kein neuer Alarm" "$(alerts)" 4
eq "Log-Zeile hat Zeitstempel und rc" "$(tail -1 "$T/janitor.log" | grep -cE '^[0-9]{4}-[0-9]{2}-[0-9]{2}T.* rc=1 ')" 1

# --- Lock: laeuft schon ein Janitor (Lock gehalten), wird uebersprungen ---
# Zustandsverzeichnis wie in Prod: $REPO_DIR/deployment/.state
LOCK="$T/repo/deployment/.state/janitor.lock"
mkdir -p "$(dirname "$LOCK")"
: > "$T/docker.argv"
exec 9>"$LOCK"
flock -n 9
RC=0; run "$OK_JSON" 0 || RC=$?
eq "Lock gehalten -> Exit 75 (uebersprungen)" "$RC" 75
eq "Lock gehalten: docker nicht aufgerufen" "$(grep -c . "$T/docker.argv" || true)" 0
eq "Lock gehalten: Warnung im Log" "$(tail -1 "$T/janitor.log" | grep -c 'WARN: Janitor laeuft noch')" 1
eq "Lock gehalten: kein Alarm" "$(alerts)" 4
# JANITOR_LOCK_WAIT: wartet hoechstens so lange, dann Exit 75.
START=$(date +%s)
RC=0; JANITOR_LOCK_WAIT=1 run "$OK_JSON" 0 || RC=$?
eq "Lock-Wartezeit abgelaufen -> Exit 75" "$RC" 75
if [ $(( $(date +%s) - START )) -ge 1 ]; then echo "ok   JANITOR_LOCK_WAIT wartet"; else echo "FAIL JANITOR_LOCK_WAIT wartet nicht"; FAIL=1; fi
exec 9>&-
run "$OK_JSON" 0 || true
eq "Lock frei: docker aufgerufen" "$(grep -c . "$T/docker.argv" || true)" 1
# Lock wird waehrend der Wartezeit frei -> Lauf findet statt.
: > "$T/docker.argv"
flock "$LOCK" sleep 2 &
LOCK_PID=$!
sleep 0.5
RC=0; JANITOR_LOCK_WAIT=10 run "$OK_JSON" 0 || RC=$?
wait "$LOCK_PID" || true
eq "Lock frei nach Wartezeit -> Exit 0" "$RC" 0
eq "Lock frei nach Wartezeit: docker aufgerufen" "$(grep -c . "$T/docker.argv" || true)" 1
eq "Ungueltiges JANITOR_LOCK_WAIT bricht ab" "$(JANITOR_LOCK_WAIT=abc run "$OK_JSON" 0 >/dev/null 2>&1; echo $?)" 1

# --- DB-Lock im Container gehalten (scripts.janitor Exit 75): uebersprungen ---
SKIP_JSON='{"skipped": "lock", "errors": {}}'
RC=0; run "$SKIP_JSON" 75 || RC=$?
eq "Container Exit 75 -> Exit 75" "$RC" 75
eq "Container Exit 75 -> kein Alarm" "$(alerts)" 4
eq "Container Exit 75 -> WARN im Log" "$(grep -c 'WARN: Janitor uebersprungen (DB-Lock gehalten)' "$T/janitor.log")" 1
eq "Container Exit 75 -> Logzeile rc=75" "$(tail -1 "$T/janitor.log" | grep -c ' rc=75 ')" 1

# --- Zustandsverzeichnis unbrauchbar: ungedrosselter Alarm, Lauf ohne Lock ---
printf 'datei' > "$T/keinordner"
: > "$T/docker.argv"
RC=0; LUMEN_STATE_DIR="$T/keinordner/state" run "$OK_JSON" 0 || RC=$?
eq "Zustandsverzeichnis kaputt: Lauf trotzdem (Exit 0)" "$RC" 0
eq "Zustandsverzeichnis kaputt: docker aufgerufen" "$(grep -c . "$T/docker.argv" || true)" 1
eq "Zustandsverzeichnis kaputt: Alarm" "$(alerts)" 5
eq "Zustandsverzeichnis kaputt: Alarm nennt Verzeichnis" "$(grep -c 'Zustandsverzeichnis.*keinordner/state' "$T/alerts")" 1
eq "Zustandsverzeichnis kaputt: WARN im Log" "$(grep -c 'WARN: Zustandsverzeichnis' "$T/janitor.log")" 1
LUMEN_STATE_DIR="$T/keinordner/state" run "$OK_JSON" 0 || true
eq "Zustandsverzeichnis kaputt: Alarm ungedrosselt (jeder Lauf)" "$(alerts)" 6

# --- Timeout: haengendes docker exec wird abgebrochen und zaehlt als Fehler ---
cat > "$T/bin/docker" <<EOF
#!/usr/bin/env bash
printf '%s\n' "\$*" >> "$T/docker.argv"
sleep 20
EOF
chmod +x "$T/bin/docker"
rm -f "$T/repo/deployment/.state/alert-janitor-failed"
START=$(date +%s)
if JANITOR_TIMEOUT=1 run "" 0; then echo "FAIL Timeout haette Exit != 0 liefern muessen"; FAIL=1
else echo "ok   Timeout -> Exit != 0"; fi
DUR=$(( $(date +%s) - START ))
if [ "$DUR" -lt 10 ]; then echo "ok   Timeout bricht ab (${DUR}s)"; else echo "FAIL Timeout greift nicht (${DUR}s)"; FAIL=1; fi
eq "Timeout -> Alarm" "$(alerts)" 7
eq "Timeout: Log rc=124" "$(tail -1 "$T/janitor.log" | grep -c ' rc=124 ')" 1
eq "Standard-Timeout 270 s im Skript" "$(grep -c 'JANITOR_TIMEOUT:-270' "$ROOT/deployment/janitor.sh")" 1

[ "$FAIL" = 0 ] && echo "ALLE TESTS OK" || { echo "TESTS FEHLGESCHLAGEN"; exit 1; }
