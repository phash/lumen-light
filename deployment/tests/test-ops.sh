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

# --- kc_require_admin_otp / kc_effective_admin_ids gegen Fake-kcadm ---
# Fake: "get PFAD" liefert $T/kc/<PFAD mit / -> _>.json; fehlt die Datei
# (unbekannter Endpunkt) oder passt PFAD auf FAKE_KC_FAIL (case-Muster),
# endet er mit Exit 1. "update users/ID" schreibt $T/kc/update-ID.json
# (FAKE_KC_FAIL_UPDATE=1 -> Exit 1). Jeder Aufruf landet in $T/kc.calls.
cat > "$T/bin/fake-kcadm" <<EOF
#!/usr/bin/env bash
d="$T/kc"
printf '%s\n' "\$*" >> "$T/kc.calls"
case "\$1" in
  get)
    # shellcheck disable=SC2254 # Muster aus der Umgebung
    case "\$2" in \${FAKE_KC_FAIL:-//nie//}) echo "fake kcadm: \$2 kaputt" >&2; exit 1 ;; esac
    f="\$d/\$(printf '%s' "\$2" | tr '/' '_').json"
    [ -f "\$f" ] || { echo "fake kcadm: 404 \$2" >&2; exit 1; }
    cat "\$f" ;;
  update)
    [ -n "\${FAKE_KC_FAIL_UPDATE:-}" ] && { echo "fake kcadm: update kaputt" >&2; exit 1; }
    cat > "\$d/update-\${2#users/}.json" ;;
  *) echo "fake kcadm: \$*" >&2; exit 2 ;;
esac
EOF
chmod +x "$T/bin/fake-kcadm"
# shellcheck disable=SC2034 # von lib/ops.sh (kc_*) genutzt
KCADM=("$T/bin/fake-kcadm")
kc_put() { printf '%s\n' "$2" > "$T/kc/$(printf '%s' "$1" | tr '/' '_').json"; }
kc_user() { # ID USER_JSON CREDS_JSON
  kc_put "users/$1" "$2"; kc_put "users/$1/credentials" "$3"
}
kc_base() { # Realm mit Rolle admin (ohne Composites/Gruppen/Clients)
  rm -rf "$T/kc"; mkdir -p "$T/kc"; : > "$T/kc.calls"
  kc_put roles '[{"id":"r-admin","name":"admin","composite":false},{"id":"r-user","name":"user","composite":false}]'
  kc_put clients '[]'
  kc_put roles/admin/users '[]'
  kc_put roles/admin/groups '[]'
}
updated() { if [ -e "$T/kc/update-$1.json" ]; then cat "$T/kc/update-$1.json"; else echo -; fi; }
eff_ids() { kc_effective_admin_ids lumen 2>/dev/null | tr '\n' ' ' | sed 's/ $//'; }

# Direkt zugewiesene Admins (Leerzeichen im Namen, OTP vorhanden).
kc_base
kc_put roles/admin/users '[{"id":"a-1","username":"Max Mustermann"},{"id":"a-2","username":"ok"}]'
kc_user a-1 '{"id":"a-1","username":"Max Mustermann"}' '[]'
kc_user a-2 '{"id":"a-2","username":"ok","requiredActions":["VERIFY_EMAIL"]}' '[{"type":"otp"}]'
RC=0; OUT="$(kc_require_admin_otp lumen 2>&1)" || RC=$?
eq "Fake-KC: Erfolg -> rc 0" "$RC" 0
eq "Fake-KC: Admin mit Leerzeichen bekommt CONFIGURE_TOTP" "$(updated a-1)" '{"requiredActions": ["CONFIGURE_TOTP"]}'
eq "Fake-KC: Admin mit OTP ohne Update" "$(updated a-2)" "-"
eq "Fake-KC: Meldung voller Name" "$(printf '%s\n' "$OUT" | grep -c 'Admin Max Mustermann: OTP-Einrichtung beim naechsten Login erzwungen' || true)" 1
eq "Fake-KC: Listen mit Seitenlimit abgefragt" "$(grep -c -- 'get roles/admin/users -r lumen -q first=0 -q max=1000' "$T/kc.calls" || true)" 1

# Gruppen: Rolle admin an Gruppe g-1, Mitglieder rekursiv inkl. Untergruppen.
kc_base
kc_put roles/admin/groups '[{"id":"g-1","name":"ops"}]'
kc_put groups/g-1/members '[{"id":"a-3"}]'
kc_put groups/g-1/children '[{"id":"g-2","name":"nacht"}]'
kc_put groups/g-2/members '[{"id":"a-4"},{"id":"a-3"}]'
kc_put groups/g-2/children '[{"id":"g-3","name":"tief"}]'
kc_put groups/g-3/members '[{"id":"a-8"}]'
kc_put groups/g-3/children '[]'
eq "Gruppe: Mitglieder inkl. Untergruppen (rekursiv, ohne Dublette)" "$(eff_ids)" "a-3 a-4 a-8"
kc_user a-3 '{"id":"a-3","username":"gruppe"}' '[]'
kc_user a-4 '{"id":"a-4","username":"untergruppe"}' '[]'
kc_user a-8 '{"id":"a-8","username":"tief"}' '[{"type":"otp"}]'
RC=0; kc_require_admin_otp lumen >/dev/null 2>&1 || RC=$?
eq "Gruppe: rc 0" "$RC" 0
eq "Gruppen-Admin bekommt CONFIGURE_TOTP" "$(updated a-3)" '{"requiredActions": ["CONFIGURE_TOTP"]}'
eq "Untergruppen-Admin bekommt CONFIGURE_TOTP" "$(updated a-4)" '{"requiredActions": ["CONFIGURE_TOTP"]}'

# Composite-Rollen: superadmin (Realm) enthaelt admin, mega enthaelt superadmin,
# Client-Rolle ops (Client c-1) enthaelt superadmin; Halter und Gruppen dieser
# Rollen sind Admins. Composite ohne admin (default-roles) bleibt aussen vor.
kc_base
kc_put roles '[{"id":"r-admin","name":"admin","composite":false},
 {"id":"r-super","name":"superadmin","composite":true},
 {"id":"r-mega","name":"mega","composite":true},
 {"id":"r-def","name":"default-roles-lumen","composite":true},
 {"id":"r-user","name":"user","composite":false}]'
kc_put roles-by-id/r-super/composites '[{"id":"r-admin","name":"admin"}]'
kc_put roles-by-id/r-mega/composites '[{"id":"r-super","name":"superadmin"}]'
kc_put roles-by-id/r-def/composites '[{"id":"r-user","name":"user"},{"id":"cr-2","name":"view-profile"}]'
kc_put clients '[{"id":"c-1","clientId":"werkzeug"},{"id":"c-2","clientId":"account"}]'
kc_put clients/c-1/roles '[{"id":"cr-1","name":"ops","composite":true}]'
kc_put roles-by-id/cr-1/composites '[{"id":"r-super","name":"superadmin"}]'
kc_put clients/c-2/roles '[{"id":"cr-2","name":"view-profile","composite":false}]'
kc_put roles/superadmin/users '[{"id":"a-5"}]'
kc_put roles/superadmin/groups '[]'
kc_put roles/mega/users '[]'
kc_put roles/mega/groups '[{"id":"g-9"}]'
kc_put groups/g-9/members '[{"id":"a-9"}]'
kc_put groups/g-9/children '[]'
kc_put clients/c-1/roles/ops/users '[{"id":"a-6"}]'
kc_put clients/c-1/roles/ops/groups '[{"id":"g-3"}]'
kc_put groups/g-3/members '[{"id":"a-7"}]'
kc_put groups/g-3/children '[]'
eq "Composite: Halter + Gruppen aller Rollen, die admin enthalten" "$(eff_ids)" "a-5 a-6 a-7 a-9"
eq "Composite ohne admin: Halter nicht abgefragt" "$(grep -c 'default-roles-lumen' "$T/kc.calls" || true)" 0
for u in a-5 a-6 a-7 a-9; do kc_user "$u" "{\"id\":\"$u\",\"username\":\"$u\"}" '[]'; done
RC=0; kc_require_admin_otp lumen >/dev/null 2>&1 || RC=$?
eq "Composite: rc 0" "$RC" 0
eq "Composite-Halter bekommt CONFIGURE_TOTP" "$(updated a-5)" '{"requiredActions": ["CONFIGURE_TOTP"]}'
eq "Client-Composite-Gruppe bekommt CONFIGURE_TOTP" "$(updated a-7)" '{"requiredActions": ["CONFIGURE_TOTP"]}'

# Fail-closed: jeder Fehler bricht ab (rc != 0, FEHLER auf stderr).
fails() { # BESCHREIBUNG [ENV=WERT ...]
  local name="$1" rc=0; shift
  env "$@" bash -c '. "$1/../lib/ops.sh"; KCADM=("$2"); kc_require_admin_otp lumen' _ "$HERE" "$T/bin/fake-kcadm" \
    >"$T/fc.out" 2>"$T/fc.err" || rc=$?
  if [ "$rc" != 0 ] && grep -q 'FEHLER' "$T/fc.err"; then echo "ok   fail-closed: $name"
  else echo "FAIL fail-closed: $name (rc=$rc)"; sed 's/^/     /' "$T/fc.err"; FAIL=1; fi
}
fails "Rollen-Liste nicht abrufbar" FAKE_KC_FAIL=roles
fails "Gruppen der Rolle nicht abrufbar" FAKE_KC_FAIL=roles/superadmin/groups
fails "Composites nicht abrufbar" FAKE_KC_FAIL='roles-by-id/r-mega/composites'
fails "Client-Rollen nicht abrufbar" FAKE_KC_FAIL='clients/c-1/roles'
fails "Untergruppen nicht abrufbar" FAKE_KC_FAIL='groups/g-9/children'
fails "Gruppenmitglieder nicht abrufbar" FAKE_KC_FAIL='groups/g-3/members'
fails "User nicht abrufbar" FAKE_KC_FAIL='users/a-6'
fails "Credentials nicht abrufbar" FAKE_KC_FAIL='users/a-6/credentials'
fails "CONFIGURE_TOTP nicht setzbar" FAKE_KC_FAIL_UPDATE=1
# Liste mit genau max Eintraegen kann abgeschnitten sein -> Abbruch.
fails "Rollen-Liste mit genau Seitenlimit" KC_PAGE_MAX=5
kc_put roles/superadmin/users '[{"id":"a-5"},{"id":"a-6"},{"id":"a-7"},{"id":"a-9"},{"id":"a-10"},{"id":"a-11"}]'
fails "User-Liste mit genau Seitenlimit" KC_PAGE_MAX=6
kc_put roles/superadmin/users '[{"id":"a-5"}]'
RC=0; KC_PAGE_MAX=6 kc_require_admin_otp lumen >/dev/null 2>&1 || RC=$?
eq "alle Listen unter dem Seitenlimit -> rc 0" "$RC" 0

kc_base
kc_put roles '[{"id":"r-user","name":"user","composite":false}]'
fails "Realm-Rolle admin fehlt"
kc_base
fails "Admin-Liste nicht abrufbar" FAKE_KC_FAIL=roles/admin/users
kc_put roles/admin/users '[{"id":"a 1; rm","username":"x"}]'
fails "ungueltige User-ID"
kc_base
kc_put roles/admin/groups '[{"id":"../users"}]'
fails "ungueltige Gruppen-ID"
kc_base
kc_put roles '[{"id":"r-admin","name":"admin"},{"id":"r-x","name":"boese rolle/x","composite":true}]'
kc_put roles-by-id/r-x/composites '[{"id":"r-admin"}]'
fails "Rollenname mit Sonderzeichen"
kc_base
kc_put roles/admin/users 'kein json'
fails "kaputtes JSON"
kc_put roles/admin/users '{"id":"a-1"}'
fails "Objekt statt Liste"

# Client-Rolle admin des EIGENEN API-Clients (clientId == KEYCLOAK_AUDIENCE,
# Default lumen-api) zaehlt wie im Backend (_has_admin_role): direkt, ueber
# Gruppen (rekursiv) und ueber Composites. admin an fremden Clients nicht.
kc_aud() { # Realm-admin ohne Halter + Client lumen-api und fremde Clients mit admin
  kc_base
  kc_put roles '[{"id":"r-admin","name":"admin","composite":false},
   {"id":"r-chef","name":"chef","composite":true}]'
  kc_put roles-by-id/r-chef/composites '[{"id":"cr-api-admin","name":"admin"}]'
  kc_put roles/chef/users '[{"id":"a-23"}]'
  kc_put roles/chef/groups '[]'
  kc_put clients '[{"id":"c-api","clientId":"lumen-api"},{"id":"c-fremd","clientId":"werkzeug"},
   {"id":"c-eigen","clientId":"meine-api"}]'
  kc_put clients/c-api/roles '[{"id":"cr-api-admin","name":"admin","composite":false},
   {"id":"cr-api-betrieb","name":"betrieb","composite":true}]'
  kc_put roles-by-id/cr-api-betrieb/composites '[{"id":"cr-api-admin","name":"admin"}]'
  kc_put clients/c-fremd/roles '[{"id":"cr-fremd-admin","name":"admin","composite":false}]'
  kc_put clients/c-eigen/roles '[{"id":"cr-eigen-admin","name":"admin","composite":false}]'
  kc_put clients/c-api/roles/admin/users '[{"id":"a-20"}]'
  kc_put clients/c-api/roles/admin/groups '[{"id":"g-20"}]'
  kc_put groups/g-20/members '[{"id":"a-21"}]'
  kc_put groups/g-20/children '[{"id":"g-21"}]'
  kc_put groups/g-21/members '[{"id":"a-25"}]'
  kc_put groups/g-21/children '[]'
  kc_put clients/c-api/roles/betrieb/users '[{"id":"a-22"}]'
  kc_put clients/c-api/roles/betrieb/groups '[]'
  kc_put clients/c-fremd/roles/admin/users '[{"id":"a-24"}]'
  kc_put clients/c-fremd/roles/admin/groups '[]'
  kc_put clients/c-eigen/roles/admin/users '[{"id":"a-26"}]'
  kc_put clients/c-eigen/roles/admin/groups '[]'
}
eff_aud() { kc_effective_admin_ids lumen "$1" 2>/dev/null | tr '\n' ' ' | sed 's/ $//'; }
kc_aud
eq "Audience-Client: direkt, Gruppe rekursiv, Client- und Realm-Composite (Default lumen-api)" \
  "$(eff_ids)" "a-20 a-21 a-22 a-23 a-25"
eq "Audience-Client: Default explizit uebergeben" "$(eff_aud lumen-api)" "a-20 a-21 a-22 a-23 a-25"
eq "Audience-Client: admin am fremden Client nicht abgefragt" "$(grep -c 'clients/c-fremd/roles/admin' "$T/kc.calls" || true)" 0
eq "Audience-Client per Argument (meine-api)" "$(eff_aud meine-api)" "a-26"
for u in a-20 a-21 a-22 a-23 a-25; do kc_user "$u" "{\"id\":\"$u\",\"username\":\"$u\"}" '[]'; done
RC=0; kc_require_admin_otp lumen lumen-api >/dev/null 2>&1 || RC=$?
eq "Audience-Client: rc 0" "$RC" 0
eq "Audience-Client-Admin (direkt) bekommt CONFIGURE_TOTP" "$(updated a-20)" '{"requiredActions": ["CONFIGURE_TOTP"]}'
eq "Audience-Client-Admin (Untergruppe) bekommt CONFIGURE_TOTP" "$(updated a-25)" '{"requiredActions": ["CONFIGURE_TOTP"]}'
eq "admin am fremden Client ohne OTP-Pflicht" "$(updated a-24)" "-"
# Audience-Client fehlt: Seed entfaellt, Realm-Rolle admin wirkt weiter.
RC=0; OUT="$(kc_effective_admin_ids lumen gibt-es-nicht 2>/dev/null)" || RC=$?
eq "Audience-Client fehlt: rc 0, nur Realm-Admins (keine)" "$RC:$OUT" "0:"
# Audience-Client ohne Rolle admin: ebenfalls kein Seed, kein Fehler.
kc_aud
kc_put clients/c-api/roles '[{"id":"cr-api-x","name":"x","composite":false}]'
kc_put roles-by-id/r-chef/composites '[{"id":"cr-api-x","name":"x"}]'
RC=0; OUT="$(kc_effective_admin_ids lumen lumen-api 2>/dev/null)" || RC=$?
eq "Audience-Client ohne admin-Rolle: rc 0, keine Admins" "$RC:$OUT" "0:"
# Fail-closed auch fuer den Audience-Seed.
fails_aud() { # BESCHREIBUNG [ENV=WERT ...]
  local name="$1" rc=0; shift
  env "$@" bash -c '. "$1/../lib/ops.sh"; KCADM=("$2"); kc_require_admin_otp lumen lumen-api' _ "$HERE" "$T/bin/fake-kcadm" \
    >"$T/fc.out" 2>"$T/fc.err" || rc=$?
  if [ "$rc" != 0 ] && grep -q 'FEHLER' "$T/fc.err"; then echo "ok   fail-closed: $name"
  else echo "FAIL fail-closed: $name (rc=$rc)"; sed 's/^/     /' "$T/fc.err"; FAIL=1; fi
}
kc_aud
for u in a-20 a-21 a-22 a-23 a-25; do kc_user "$u" "{\"id\":\"$u\",\"username\":\"$u\"}" '[]'; done
fails_aud "Audience-Client-admin-Halter nicht abrufbar" FAKE_KC_FAIL='clients/c-api/roles/admin/users'
fails_aud "Audience-Client-admin-Gruppen nicht abrufbar" FAKE_KC_FAIL='clients/c-api/roles/admin/groups'
fails_aud "Audience-Client-Rollen nicht abrufbar" FAKE_KC_FAIL='clients/c-api/roles'
fails_aud "Client-Liste nicht abrufbar" FAKE_KC_FAIL='clients'
fails_aud "Untergruppe des Audience-Admins nicht abrufbar" FAKE_KC_FAIL='groups/g-21/members'
kc_put clients '[{"id":"c-api","clientId":"lumen-api"},{"id":"c-api2","clientId":"lumen-api"}]'
kc_put clients/c-api2/roles '[{"id":"cr-api2-admin","name":"admin","composite":false}]'
fails_aud "Audience-Client doppelt"

# Keine Admins: rc 0, nichts geaendert.
kc_base
RC=0; kc_require_admin_otp lumen >/dev/null 2>&1 || RC=$?
eq "keine Admins -> rc 0" "$RC" 0

# --- cron_has_system: nur cron-taugliche Dateinamen, REPO_DIR in der Zeile ---
mkdir -p "$T/cron2.d"
export LUMEN_CRON_D_DIR="$T/cron2.d" LUMEN_SYSTEM_CRONTAB="$T/etc-crontab2"
printf '%s\n' "*/5 * * * * root cd /opt/lumen && bash deployment/janitor.sh" > "$T/cron2.d/lumen.bak"
if cron_has_system "deployment/janitor.sh"; then echo "FAIL lumen.bak zaehlt nicht"; FAIL=1; else echo "ok   lumen.bak zaehlt nicht"; fi
mv "$T/cron2.d/lumen.bak" "$T/cron2.d/lumen~"
if cron_has_system "deployment/janitor.sh"; then echo "FAIL lumen~ zaehlt nicht"; FAIL=1; else echo "ok   lumen~ zaehlt nicht"; fi
rm -f "$T/cron2.d/lumen~"
printf '%s\n' "*/5 * * * * root cd /opt/lumen-alt && bash deployment/janitor.sh" > "$T/cron2.d/lumen_alt"
if cron_has_system "deployment/janitor.sh"; then echo "FAIL anderes Repo zaehlt nicht"; FAIL=1; else echo "ok   anderes Repo (/opt/lumen-alt) zaehlt nicht"; fi
printf '%s\n' "*/5 * * * * root bash deployment/janitor.sh" > "$T/cron2.d/lumen_alt"
if cron_has_system "deployment/janitor.sh"; then echo "FAIL Zeile ohne REPO_DIR zaehlt nicht"; FAIL=1; else echo "ok   Zeile ohne REPO_DIR zaehlt nicht"; fi
printf '%s\n' "*/5 * * * * root cd /srv/lumen && bash deployment/janitor.sh" > "$T/cron2.d/lumen-janitor"
if cron_has_system "deployment/janitor.sh"; then echo "FAIL fremdes REPO_DIR"; FAIL=1; else echo "ok   Default-REPO_DIR /opt/lumen passt nicht auf /srv/lumen"; fi
if REPO_DIR=/srv/lumen cron_has_system "deployment/janitor.sh"; then echo "ok   REPO_DIR=/srv/lumen findet Eintrag in lumen-janitor"
else echo "FAIL REPO_DIR=/srv/lumen"; FAIL=1; fi
printf '%s\n' "*/5 * * * * root /opt/lumen/deployment/janitor.sh" > "$T/cron2.d/lumen-janitor"
if cron_has_system "deployment/janitor.sh"; then echo "ok   absoluter Pfad mit REPO_DIR zaehlt"; else echo "FAIL absoluter Pfad"; FAIL=1; fi
unset LUMEN_CRON_D_DIR LUMEN_SYSTEM_CRONTAB

# --- cron_remove: markierte User-Zeile entfernen (System-Crontab hat den Job) ---
cat > "$T/crontab.txt" <<EOF
0 1 * * * /usr/local/bin/andere-sache
*/5 * * * * cd /opt/lumen && bash deployment/janitor.sh $MARK
45 2 * * * cd /opt/lumen && bash deployment/backup.sh # lumen:backup
EOF
rm -f "$T/crontab.writes"
RC=0; cron_remove "$MARK" >/dev/null || RC=$?
eq "cron_remove: rc 0" "$RC" 0
eq "cron_remove: Janitor-Zeile weg" "$(grep -cF -- "$MARK" "$T/crontab.txt" || true)" 0
eq "cron_remove: fremde Zeilen bleiben" "$(grep -c -e andere-sache -e 'lumen:backup' "$T/crontab.txt")" 2
cron_remove "# lumen:backup" >/dev/null
eq "cron_remove: Backup-Marker weg" "$(grep -c 'lumen:backup' "$T/crontab.txt" || true)" 0
eq "cron_remove: zwei Schreibvorgaenge" "$(wc -l < "$T/crontab.writes" | tr -d ' ')" 2
cron_remove "$MARK" >/dev/null
eq "cron_remove ohne Treffer schreibt nicht" "$(wc -l < "$T/crontab.writes" | tr -d ' ')" 2
printf '%s\n' "*/5 * * * * x $MARK" > "$T/crontab.txt"
cron_remove "$MARK" >/dev/null
eq "cron_remove: letzte Zeile -> leere Crontab" "$(grep -c . "$T/crontab.txt" || true)" 0
printf '%s\n' "*/5 * * * * x $MARK" > "$T/crontab.txt"
if FAKE_CRONTAB_FAIL=1 cron_remove "$MARK" >/dev/null 2>"$T/rm.err"; then echo "FAIL cron_remove mit kaputtem crontab -l"; FAIL=1
else echo "ok   cron_remove: crontab -l kaputt -> rc != 0"; fi
eq "cron_remove: Crontab unveraendert bei Fehler" "$(grep -cF -- "$MARK" "$T/crontab.txt")" 1
if PATH="$T/nocron" cron_remove "$MARK" >/dev/null 2>&1; then echo "ok   cron_remove ohne crontab-Binary -> nichts zu tun"
else echo "FAIL cron_remove ohne crontab-Binary"; FAIL=1; fi

# --- janitor_probe: Probelauf in deploy.sh, Exit 75 = uebersprungen (Lock) ---
probe() { # RC -> Ausgabe von janitor_probe; merkt sich JANITOR_LOCK_WAIT
  # shellcheck disable=SC2016 # ${JANITOR_LOCK_WAIT} expandiert erst im Fake
  printf '#!/usr/bin/env bash\necho "wait=${JANITOR_LOCK_WAIT:-}" >> "%s"\nexit %s\n' "$T/probe.env" "$1" > "$T/fake-janitor.sh"
  JANITOR_SCRIPT="$T/fake-janitor.sh" janitor_probe "$T/probe.log"
}
eq "Probe rc 0 -> OK" "$(probe 0 | grep -c 'Janitor-Probelauf OK' || true)" 1
eq "Probe rc 75 -> uebersprungen (Lock)" "$(probe 75 | grep -c 'Probelauf uebersprungen (Lock)' || true)" 1
eq "Probe rc 75 -> kein WARN" "$(probe 75 | grep -c 'WARN' || true)" 0
eq "Probe rc 1 -> WARN mit rc" "$(probe 1 | grep -c 'WARN: Janitor-Probelauf fehlgeschlagen (rc=1)' || true)" 1
eq "Probe wartet per Default 300 s auf den Lock" "$(tail -1 "$T/probe.env")" "wait=300"
JANITOR_LOCK_WAIT=5 probe 0 >/dev/null
eq "JANITOR_LOCK_WAIT ueberschreibbar" "$(tail -1 "$T/probe.env")" "wait=5"

# --- janitor_probe laeuft ohne geerbtes REPO_DIR (wie Cron) ---
# shellcheck disable=SC2016 # ${REPO_DIR-unset} expandiert erst im Fake
printf '#!/usr/bin/env bash\necho "repo=${REPO_DIR-unset}" >> "%s"\n' "$T/probe.repo" > "$T/fake-janitor.sh"
REPO_DIR=/irgendwo JANITOR_SCRIPT="$T/fake-janitor.sh" janitor_probe "$T/probe.log" >/dev/null
eq "janitor_probe: kein geerbtes REPO_DIR" "$(tail -1 "$T/probe.repo")" "repo=unset"

# --- Cron-Zeilen (lumen_cron_line) wie deploy.sh, ausgefuehrt wie cron:
# leere Umgebung, nur PATH. Das Checkout liegt NICHT unter /opt/lumen. ---
eq "Cron-Zeile Janitor (Format unveraendert)" "$(lumen_cron_line janitor /opt/lumen)" "$LINE"
eq "Cron-Zeile Backup" "$(lumen_cron_line backup /opt/lumen)" \
  "45 2 * * * cd /opt/lumen && bash deployment/backup.sh >> /opt/lumen/backup.log 2>&1 # lumen:backup"
CR="$T/srv/lumen"
mkdir -p "$CR/deployment" "$T/cronbin"
ln -s "$HERE/../lib" "$CR/deployment/lib"
cp "$HERE/../janitor.sh" "$CR/deployment/janitor.sh"
cat > "$T/cronbin/docker" <<EOF
#!/usr/bin/env bash
printf '%s\n' "\$*" >> "$T/cron-docker.argv"
echo '{"ttlMinutes": 15, "keycloakGivenUp": 0, "errors": {}}'
EOF
chmod +x "$T/cronbin/docker"
CRON_LINE="$(lumen_cron_line janitor "$CR")"
CRON_CMD="${CRON_LINE#\*/5 \* \* \* \* }"
env -i PATH="$T/cronbin:/usr/local/bin:/usr/bin:/bin" HOME="$T" sh -c "$CRON_CMD" || true
eq "Cron-Janitor laeuft im eigenen Checkout (rc=0 im Log)" "$(grep -c ' rc=0 ' "$CR/janitor.log" 2>/dev/null || true)" 1
eq "Cron-Janitor ruft docker exec" "$(grep -c 'scripts.janitor' "$T/cron-docker.argv" 2>/dev/null || true)" 1

# --- redis_drop_volume_container: nur bei Volume-Mount wird der Container entfernt ---
mkdir -p "$T/rbin"
cat > "$T/rbin/docker" <<'EOF'
#!/usr/bin/env bash
[ "$1" = inspect ] || exit 2
[ -n "${FAKE_NO_CONTAINER:-}" ] && exit 1
printf '%s' "${FAKE_MOUNTS:-}"
# Viel Ausgabe nach dem Treffer: ein frueh beendetes `grep -q` liesse docker
# in SIGPIPE laufen (pipefail -> Pipeline gilt als fehlgeschlagen).
[ -n "${FAKE_FLOOD:-}" ] && { printf '\n'; yes xxxxxxxx | head -n 200000; }
exit 0
EOF
chmod +x "$T/rbin/docker"
fake_compose() { echo "$*" >> "$T/compose.calls"; }
: > "$T/compose.calls"
PATH="$T/rbin:$PATH" FAKE_MOUNTS="volume tmpfs " redis_drop_volume_container lumen-redis lumen-redis fake_compose -p lumen >/dev/null
eq "redis: Volume-Mount -> rm -sf lumen-redis" "$(cat "$T/compose.calls")" "-p lumen rm -sf lumen-redis"
: > "$T/compose.calls"
PATH="$T/rbin:$PATH" FAKE_MOUNTS="volume " redis_drop_volume_container smoke-lumen-redis lumen-redis fake_compose -p smoke >/dev/null
eq "redis: Containername und Compose-Dienst getrennt" "$(cat "$T/compose.calls")" "-p smoke rm -sf lumen-redis"
: > "$T/compose.calls"
PATH="$T/rbin:$PATH" FAKE_MOUNTS="volume " FAKE_FLOOD=1 redis_drop_volume_container lumen-redis lumen-redis fake_compose >/dev/null
eq "redis: Treffer auch bei langer Ausgabe (pipefail)" "$(cat "$T/compose.calls")" "rm -sf lumen-redis"
: > "$T/compose.calls"
PATH="$T/rbin:$PATH" FAKE_MOUNTS="" redis_drop_volume_container lumen-redis lumen-redis fake_compose >/dev/null
eq "redis: ohne Volume kein rm" "$(cat "$T/compose.calls")" ""
PATH="$T/rbin:$PATH" FAKE_NO_CONTAINER=1 redis_drop_volume_container lumen-redis lumen-redis fake_compose >/dev/null
eq "redis: ohne Container kein rm" "$(cat "$T/compose.calls")" ""

[ "$FAIL" = 0 ] && echo "ALLE TESTS OK" || { echo "TESTS FEHLGESCHLAGEN"; exit 1; }
