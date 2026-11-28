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
  -l) [ -n "\${FAKE_CRONTAB_FAIL:-}" ] && { echo "crontab: Permission denied" >&2; exit 1; }
      [ -f "\$f" ] ||{ echo "no crontab for \$(id -un)" >&2; exit 1; }; cat "\$f" ;;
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

# --- cron_ensure: crontab -l scheitert aus anderem Grund -> Abbruch, nichts
# ueberschreiben (sonst waere die Crontab nach "permission denied" leer) ---
printf '%s\n' "0 1 * * * /usr/local/bin/andere-sache" > "$T/crontab.txt"
cp "$T/crontab.txt" "$T/crontab.before"
if FAKE_CRONTAB_FAIL=1 cron_ensure "$MARK" "$LINE" >/dev/null 2>"$T/cron.err"; then
  echo "FAIL crontab -l mit Fremdfehler haette abbrechen muessen"; FAIL=1
else echo "ok   crontab -l mit Fremdfehler -> Abbruch"; fi
eq "Fremdfehler: Crontab unveraendert" "$(cat "$T/crontab.txt")" "$(cat "$T/crontab.before")"
eq "Fremdfehler: Meldung FEHLER" "$(grep -c '^FEHLER' "$T/cron.err" || true)" 1
# "no crontab for" bleibt leere Crontab
rm -f "$T/crontab.txt"
cron_ensure "$MARK" "$LINE" >/dev/null
eq "no crontab for -> Eintrag angelegt" "$(grep -cF -- "$MARK" "$T/crontab.txt")" 1

# --- cron_has: auch /etc/cron.d (LUMEN_CRON_D_DIR), Kommentare zaehlen nicht ---
printf '%s\n' "0 1 * * * /usr/local/bin/andere-sache" > "$T/crontab.txt"
mkdir -p "$T/cron.d"
export LUMEN_CRON_D_DIR="$T/cron.d" LUMEN_SYSTEM_CRONTAB="$T/etc-crontab"
if cron_has "deployment/janitor.sh"; then echo "FAIL cron_has ohne Eintrag"; FAIL=1; else echo "ok   cron_has cron.d leer -> negativ"; fi
printf '%s\n' "# */5 * * * * root cd /opt/lumen && bash deployment/janitor.sh" > "$T/cron.d/kommentar"
if cron_has "deployment/janitor.sh"; then echo "FAIL cron_has zaehlt Kommentar in cron.d"; FAIL=1; else echo "ok   cron_has ignoriert Kommentar in cron.d"; fi
printf '%s\n' "SHELL=/bin/bash" "*/5 * * * * root cd /opt/lumen && bash deployment/janitor.sh" > "$T/cron.d/lumen"
if cron_has "deployment/janitor.sh"; then echo "ok   cron_has findet Eintrag in cron.d"; else echo "FAIL cron_has cron.d"; FAIL=1; fi
if cron_has_system "deployment/janitor.sh"; then echo "ok   cron_has_system findet cron.d"; else echo "FAIL cron_has_system"; FAIL=1; fi
if cron_has_system "andere-sache"; then echo "FAIL cron_has_system liest User-Crontab"; FAIL=1; else echo "ok   cron_has_system nur cron.d"; fi
mkdir "$T/cron.d/unterordner"
if [ "$(id -u)" != 0 ]; then
  printf '%s\n' "* * * * * root backup.sh" > "$T/cron.d/geheim"; chmod 000 "$T/cron.d/geheim"
  if cron_has "gibt-es-nicht" 2>"$T/cronhas.err"; then echo "FAIL unlesbare Datei"; FAIL=1
  else echo "ok   unlesbare Datei in cron.d stoert nicht"; fi
  eq "unlesbare Datei: keine Fehlermeldung" "$(grep -c . "$T/cronhas.err" || true)" 0
  chmod 600 "$T/cron.d/geheim"
fi
# Ohne crontab-Binary zaehlt cron.d trotzdem.
mkdir -p "$T/nocron"; ln -sf "$(command -v grep)" "$T/nocron/grep"
if PATH="$T/nocron" cron_has "deployment/janitor.sh" 2>/dev/null; then echo "ok   cron_has ohne crontab-Binary"
else echo "FAIL cron_has ohne crontab-Binary"; FAIL=1; fi
printf '%s\n' "45 2 * * * root cd /opt/lumen && bash deployment/backup.sh" > "$T/etc-crontab"
rm -f "$T/cron.d/lumen"
if cron_has "deployment/backup.sh"; then echo "ok   cron_has findet /etc/crontab"; else echo "FAIL cron_has /etc/crontab"; FAIL=1; fi
unset LUMEN_CRON_D_DIR LUMEN_SYSTEM_CRONTAB

# --- kc_admin_otp_update (reine Pruefung, JSON rein/raus) ---
otp() { # UID USER_JSON CREDS_JSON -> stdout Meldung, $T/otp.update Update-JSON
  rm -f "$T/otp.update"
  KC_USER_JSON="$2" KC_CREDS_JSON="$3" kc_admin_otp_update "$1" "$T/otp.update"
}
upd() { if [ -s "$T/otp.update" ]; then cat "$T/otp.update"; else echo "-"; fi; }
MSG="$(otp u1 '{"id":"u1","username":"chef@x.invalid"}' '[]')"
eq "Admin ohne requiredActions -> nur CONFIGURE_TOTP" "$(upd)" '{"requiredActions": ["CONFIGURE_TOTP"]}'
eq "Meldung erzwungen" "$MSG" "   Admin chef@x.invalid: OTP-Einrichtung beim naechsten Login erzwungen"
otp u2 '{"id":"u2","username":"b","requiredActions":["VERIFY_EMAIL","UPDATE_PASSWORD"]}' '[{"type":"password"}]' >/dev/null
eq "bestehende Actions bleiben" "$(upd)" '{"requiredActions": ["VERIFY_EMAIL", "UPDATE_PASSWORD", "CONFIGURE_TOTP"]}'
MSG="$(otp u3 '{"id":"u3","username":"Chef Mit Leer zeichen","requiredActions":[]}' '[]')"
eq "Username mit Leerzeichen: Update" "$(upd)" '{"requiredActions": ["CONFIGURE_TOTP"]}'
eq "Username mit Leerzeichen: Meldung" "$MSG" "   Admin Chef Mit Leer zeichen: OTP-Einrichtung beim naechsten Login erzwungen"
MSG="$(otp u4 '{"id":"u4","username":"c","requiredActions":["CONFIGURE_TOTP"]}' '[]')"
eq "ausstehend -> kein Update" "$(upd)" "-"
eq "ausstehend -> Meldung" "$MSG" "   Admin c: OTP-Einrichtung ausstehend"
MSG="$(otp u5 '{"id":"u5","username":"d"}' '[{"type":"password"},{"type":"otp"}]')"
eq "OTP vorhanden -> kein Update" "$(upd)" "-"
eq "OTP vorhanden -> Meldung" "$MSG" "   Admin d: OTP eingerichtet"
if otp u6 '{"id":"anderer","username":"e"}' '[]' >/dev/null 2>&1; then echo "FAIL falsche User-ID haette abbrechen muessen"; FAIL=1
else echo "ok   falsche User-ID -> Abbruch"; fi
if otp u7 'kaputt' '[]' >/dev/null 2>&1; then echo "FAIL kaputtes User-JSON"; FAIL=1; else echo "ok   kaputtes User-JSON -> Abbruch"; fi
if otp u8 '{"id":"u8","username":"f"}' '{"type":"otp"}' >/dev/null 2>&1; then echo "FAIL Credentials keine Liste"; FAIL=1
else echo "ok   Credentials keine Liste -> Abbruch"; fi

# --- kc_require_admin_otp gegen Fake-kcadm (Ablauf, Leerzeichen, Fehler) ---
cat > "$T/bin/fake-kcadm" <<EOF
#!/usr/bin/env bash
d="$T/kc"
case "\$1 \$2" in
  "get roles/admin/users") [ -n "\${FAKE_KC_FAIL_LIST:-}" ] && exit 1; cat "\$d/admins.json" ;;
  "get users/"*/credentials) id="\${2#users/}"; id="\${id%/credentials}"; cat "\$d/creds-\$id.json" ;;
  "get users/"*) cat "\$d/user-\${2#users/}.json" ;;
  "update users/"*) cat > "\$d/update-\${2#users/}.json" ;;
  *) echo "fake kcadm: \$*" >&2; exit 2 ;;
esac
EOF
chmod +x "$T/bin/fake-kcadm"
mkdir -p "$T/kc"
echo '[{"id":"a-1","username":"Max Mustermann"},{"id":"a-2","username":"ok"}]' > "$T/kc/admins.json"
echo '{"id":"a-1","username":"Max Mustermann"}' > "$T/kc/user-a-1.json"; echo '[]' > "$T/kc/creds-a-1.json"
echo '{"id":"a-2","username":"ok","requiredActions":["VERIFY_EMAIL"]}' > "$T/kc/user-a-2.json"
echo '[{"type":"otp"}]' > "$T/kc/creds-a-2.json"
# shellcheck disable=SC2034 # von lib/ops.sh (kc_*) genutzt
KCADM=("$T/bin/fake-kcadm")
OUT="$(kc_require_admin_otp lumen 2>&1 || echo "rc!=0")"
eq "Fake-KC: Admin mit Leerzeichen bekommt CONFIGURE_TOTP" "$(cat "$T/kc/update-a-1.json" 2>/dev/null || true)" '{"requiredActions": ["CONFIGURE_TOTP"]}'
eq "Fake-KC: Admin mit OTP ohne Update" "$(if [ -e "$T/kc/update-a-2.json" ]; then echo da; else echo -; fi)" "-"
eq "Fake-KC: Meldung voller Name" "$(printf '%s\n' "$OUT" | grep -c 'Admin Max Mustermann: OTP-Einrichtung beim naechsten Login erzwungen' || true)" 1
if FAKE_KC_FAIL_LIST=1 kc_require_admin_otp lumen >/dev/null 2>&1; then echo "FAIL Fehler beim Admin-Listen haette abbrechen muessen"; FAIL=1
else echo "ok   Fehler beim Admin-Listen -> Exit != 0"; fi
echo '[{"id":"a 1; rm","username":"x"}]' > "$T/kc/admins.json"
if kc_require_admin_otp lumen >/dev/null 2>&1; then echo "FAIL ungueltige User-ID haette abbrechen muessen"; FAIL=1
else echo "ok   ungueltige User-ID -> Exit != 0"; fi

[ "$FAIL" = 0 ] && echo "ALLE TESTS OK" || { echo "TESTS FEHLGESCHLAGEN"; exit 1; }
