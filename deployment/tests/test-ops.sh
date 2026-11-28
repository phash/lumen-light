#!/usr/bin/env bash
# Tests fuer deployment/lib/ops.sh (alert, alert_throttled, cron_ensure,
# kc_check_no_ropc). Ohne Docker/Keycloak — crontab wird per Fake im PATH
# simuliert.
#   bash deployment/tests/test-ops.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../lib/ops.sh
. "$HERE/../lib/ops.sh"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
FAIL=0
eq() { if [ "$2" == "$3" ]; then echo "ok   $1"; else echo "FAIL $1: erwartet [$3], bekommen [$2]"; FAIL=1; fi; }

# --- Fake-crontab: -l liest, - schreibt (wie das echte crontab) ---
mkdir -p "$T/bin"
cat > "$T/bin/crontab" <<EOF
#!/usr/bin/env bash
f="$T/crontab.txt"
case "\${1:-}" in
  -l) [ -f "\$f" ] || { echo "no crontab for \$(id -un)" >&2; exit 1; }; cat "\$f" ;;
  -)  cat > "\$f"; echo x >> "$T/crontab.writes" ;;
  *)  echo "fake crontab: \$*" >&2; exit 2 ;;
esac
EOF
chmod +x "$T/bin/crontab"
PATH="$T/bin:$PATH"

MARK="# lumen:janitor"
LINE="*/5 * * * * cd /opt/lumen && bash deployment/janitor.sh >> /opt/lumen/janitor.log 2>&1 $MARK"

# Leere Crontab ("no crontab for user"): Eintrag wird angelegt.
cron_ensure "$MARK" "$LINE" >/dev/null
eq "leere crontab: genau ein Eintrag" "$(grep -cF -- "$MARK" "$T/crontab.txt")" 1
eq "leere crontab: keine Leerzeile davor" "$(head -1 "$T/crontab.txt")" "$LINE"

# Zweiter Lauf: unveraendert, kein Schreibzugriff.
cron_ensure "$MARK" "$LINE" >/dev/null
eq "zweiter Lauf schreibt nicht" "$(wc -l < "$T/crontab.writes" | tr -d ' ')" 1
eq "zweiter Lauf: weiterhin ein Eintrag" "$(grep -cF -- "$MARK" "$T/crontab.txt")" 1

# Bestehende Crontab mit fremden Jobs + veraltetem Janitor-Eintrag (anderer
# Zeitplan) + Dublette: fremde Zeilen bleiben, genau ein aktueller Eintrag.
cat > "$T/crontab.txt" <<EOF
# fremdes Projekt
0 1 * * * /usr/local/bin/andere-sache
45 2 * * * cd /opt/lumen && bash deployment/backup.sh >> /opt/lumen/backup.log 2>&1
*/10 * * * * alt $MARK
*/15 * * * * noch-aelter $MARK
EOF
cron_ensure "$MARK" "$LINE" >/dev/null
cron_ensure "$MARK" "$LINE" >/dev/null
eq "veraltet + dublette: genau ein Eintrag" "$(grep -cF -- "$MARK" "$T/crontab.txt")" 1
eq "aktueller Eintrag steht drin" "$(grep -F -- "$MARK" "$T/crontab.txt")" "$LINE"
eq "fremde Jobs bleiben" "$(grep -c -e andere-sache -e backup.sh "$T/crontab.txt")" 2
eq "kommentar bleibt" "$(head -1 "$T/crontab.txt")" "# fremdes Projekt"

# cron_has findet bestehende (auch unmarkierte) Eintraege.
if cron_has "deployment/backup.sh"; then echo "ok   cron_has findet backup.sh"; else echo "FAIL cron_has"; FAIL=1; fi
if cron_has "gibt-es-nicht"; then echo "FAIL cron_has falsch positiv"; FAIL=1; else echo "ok   cron_has negativ"; fi

# Zeile ohne Marker wird abgelehnt (sonst nicht idempotent).
if cron_ensure "$MARK" "*/5 * * * * ohne-marker" 2>/dev/null; then
  echo "FAIL Zeile ohne Marker haette abbrechen muessen"; FAIL=1
else echo "ok   Zeile ohne Marker -> Abbruch"; fi

# --- alert ---
ALERT_CMD="cat >> '$T/alerts'" alert "Testmeldung eins" 2>/dev/null
eq "alert ruft ALERT_CMD mit Meldung auf stdin" "$(grep -c 'Testmeldung eins' "$T/alerts")" 1
ALERT_CMD='printf "%s\n" "$LUMEN_ALERT_MESSAGE"'" >> '$T/alerts-env'" alert "Env-Meldung" 2>/dev/null
eq "alert setzt LUMEN_ALERT_MESSAGE" "$(grep -c 'Env-Meldung' "$T/alerts-env")" 1
if ALERT_CMD="exit 7" alert "x" 2>/dev/null; then echo "ok   fehlschlagendes ALERT_CMD bricht nicht ab"
else echo "FAIL alert mit kaputtem ALERT_CMD liefert Fehler"; FAIL=1; fi
if (unset ALERT_CMD; alert "ohne cmd" 2>"$T/stderr"); then echo "ok   alert ohne ALERT_CMD"
else echo "FAIL alert ohne ALERT_CMD"; FAIL=1; fi
eq "alert ohne ALERT_CMD schreibt auf stderr" "$(grep -c 'ohne cmd' "$T/stderr")" 1

# --- alert_throttled: gleiche Meldung innerhalb des Fensters nur einmal ---
export LUMEN_STATE_DIR="$T/state"
: > "$T/alerts-thr"
for _ in 1 2 3; do
  ALERT_CMD="cat >> '$T/alerts-thr'" alert_throttled janitor-failed 3600 "Janitor kaputt" 2>/dev/null
done
eq "gedrosselt: nur ein Alarm" "$(grep -c 'Janitor kaputt' "$T/alerts-thr")" 1
alert_reset janitor-failed
ALERT_CMD="cat >> '$T/alerts-thr'" alert_throttled janitor-failed 3600 "Janitor kaputt" 2>/dev/null
eq "nach alert_reset sofort wieder" "$(grep -c 'Janitor kaputt' "$T/alerts-thr")" 2
ALERT_CMD="cat >> '$T/alerts-thr'" alert_throttled anderer-key 3600 "Anderes Problem" 2>/dev/null
eq "anderer Schluessel ungedrosselt" "$(grep -c 'Anderes Problem' "$T/alerts-thr")" 1

# --- kc_check_no_ropc: kein aktiver Client im Realm darf ROPC erlauben ---
ok_json='[{"clientId":"lumen-frontend","enabled":true,"directAccessGrantsEnabled":false},
 {"clientId":"admin-cli","enabled":true,"directAccessGrantsEnabled":false},
 {"clientId":"realm-management","enabled":true,"bearerOnly":true,"directAccessGrantsEnabled":true},
 {"clientId":"alt","enabled":false,"directAccessGrantsEnabled":true}]'
if printf '%s' "$ok_json" | kc_check_no_ropc >/dev/null 2>&1; then echo "ok   kein ROPC -> ok"
else echo "FAIL kc_check_no_ropc lehnt sauberen Realm ab"; FAIL=1; fi
bad_json='[{"clientId":"lumen-frontend","enabled":true,"directAccessGrantsEnabled":false},
 {"clientId":"admin-cli","directAccessGrantsEnabled":true}]'
if printf '%s' "$bad_json" | kc_check_no_ropc 2>"$T/ropc.err" >/dev/null; then
  echo "FAIL admin-cli mit ROPC haette abbrechen muessen"; FAIL=1
else echo "ok   admin-cli mit ROPC -> Abbruch"; fi
eq "Fehlermeldung nennt den Client" "$(grep -c admin-cli "$T/ropc.err")" 1
if printf 'kein json' | kc_check_no_ropc >/dev/null 2>&1; then
  echo "FAIL kaputtes JSON haette abbrechen muessen"; FAIL=1
else echo "ok   kaputtes JSON -> Abbruch"; fi

[ "$FAIL" = 0 ] && echo "ALLE TESTS OK" || { echo "TESTS FEHLGESCHLAGEN"; exit 1; }
