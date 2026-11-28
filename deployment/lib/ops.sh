# shellcheck shell=bash
# Betriebs-Helfer fuer deploy.sh, backup.sh und janitor.sh (per `.` eingebunden).
#
#   alert MSG...                    Alarm ueber ALERT_CMD (optional, aus .env)
#   alert_throttled KEY SEK MSG...  hoechstens ein Alarm pro KEY und Zeitfenster
#   alert_reset KEY                 Drossel fuer KEY zuruecksetzen (Problem weg)
#   cron_ensure MARKER ZEILE        Crontab-Eintrag idempotent setzen
#   cron_has MUSTER                 gibt es einen Crontab-Eintrag mit MUSTER?
#   resolve_backup_dir [ENV-WERT]   BACKUP_DIR bestimmen (siehe unten)
#   kc_* (Keycloak, brauchen das Array KCADM = kcadm-Aufruf im Container)
#
# ALERT_CMD: beliebiger Shell-Befehl (sh -c), bekommt die Meldung auf stdin und
# in $LUMEN_ALERT_MESSAGE, Timeout 30 s. Beispiele (.env, in '...' wegen $):
#   ALERT_CMD='curl -fsS -m 20 -H "Title: Lumen" --data-binary @- https://ntfy.sh/<geheimes-topic>'
#   ALERT_CMD='mail -s "Lumen-Alarm" ops@example.org'
# Fehler im ALERT_CMD brechen den Aufrufer nie ab (Alarm ist best effort).

# Zustandsverzeichnis fuer die Alarm-Drossel (nicht im Repo, siehe .gitignore).
lumen_state_dir() {
  printf '%s' "${LUMEN_STATE_DIR:-${REPO_DIR:-.}/deployment/.state}"
}

alert() {
  local msg host
  host="$(hostname 2>/dev/null || echo host)"
  msg="[lumen@${host}] $*"
  echo "ALERT: $*" >&2
  [ -n "${ALERT_CMD:-}" ] || return 0
  if ! printf '%s\n' "$msg" | LUMEN_ALERT_MESSAGE="$msg" timeout 30 sh -c "$ALERT_CMD" >/dev/null 2>&1; then
    echo "WARN: ALERT_CMD fehlgeschlagen (Alarm nicht zugestellt)" >&2
  fi
  return 0
}

_alert_state_file() {
  printf '%s/alert-%s' "$(lumen_state_dir)" "${1//[^A-Za-z0-9_.-]/_}"
}

alert_throttled() {
  local key="$1" window="$2" f now last=0
  shift 2
  f="$(_alert_state_file "$key")"
  now="$(date +%s)"
  if [ -r "$f" ]; then last="$(head -c 32 "$f" | tr -dc '0-9')"; fi
  [ -n "$last" ] || last=0
  if (( now - last < window )); then
    echo "ALERT (gedrosselt, $key): $*" >&2
    return 0
  fi
  alert "$@"
  mkdir -p "$(lumen_state_dir)" 2>/dev/null && chmod 700 "$(lumen_state_dir)" 2>/dev/null
  printf '%s\n' "$now" > "$f" 2>/dev/null || true
  return 0
}

alert_reset() {
  rm -f -- "$(_alert_state_file "$1")" 2>/dev/null || true
}

# Crontab des ausfuehrenden Users: alle Zeilen mit MARKER entfernen und ZEILE
# (die den MARKER enthalten muss) anhaengen. Unveraendert -> kein Schreiben.
# Fremde Eintraege bleiben unangetastet.
cron_ensure() {
  local marker="$1" line="$2" cur="" new
  [[ "$line" == *"$marker"* ]] \
    || { echo "FEHLER: cron_ensure: Zeile enthaelt den Marker '$marker' nicht" >&2; return 1; }
  command -v crontab >/dev/null 2>&1 \
    || { echo "FEHLER: crontab nicht installiert (Paket cron)" >&2; return 1; }
  # Nur "no crontab for <user>" heisst leer; jeder andere Fehler (Rechte, Spool
  # kaputt) bricht ab, sonst wuerde die bestehende Crontab ueberschrieben.
  cur="$(_crontab_list)" || return 1
  if [ -n "$cur" ]; then
    new="$(printf '%s\n' "$cur" | grep -vF -- "$marker" || true)"
    new="${new:+$new$'\n'}$line"
  else
    new="$line"
  fi
  if [ "$new" != "$cur" ]; then
    printf '%s\n' "$new" | crontab - || { echo "FEHLER: crontab schreiben fehlgeschlagen" >&2; return 1; }
    echo "   Crontab: Eintrag '$marker' gesetzt"
  else
    echo "   Crontab: Eintrag '$marker' unveraendert"
  fi
  [ "$(crontab -l 2>/dev/null | grep -cF -- "$marker")" = 1 ] \
    || { echo "FEHLER: Crontab-Eintrag '$marker' nach dem Schreiben nicht genau einmal vorhanden" >&2; return 1; }
}

# stdout: Crontab des Users; "no crontab for" = leer (Exit 0), jeder andere
# Fehler von crontab -l = Exit 1 mit FEHLER-Meldung auf stderr.
_crontab_list() {
  local err out rc=0
  err="$(mktemp)" || return 1
  out="$(LC_ALL=C crontab -l 2>"$err")" || rc=$?
  if [ "$rc" != 0 ]; then
    if grep -q 'no crontab for' "$err"; then
      rc=0; out=""
    else
      echo "FEHLER: crontab -l fehlgeschlagen (rc=$rc): $(head -c 300 "$err" | tr '\n' ' ')" >&2
    fi
  fi
  rm -f -- "$err"
  [ "$rc" = 0 ] || return "$rc"
  printf '%s' "$out"
}

# Aktive (nicht auskommentierte) Zeile mit MUSTER in der User-Crontab oder in
# System-Crontabs (cron_has_system).
cron_has() {
  cron_has_system "$1" && return 0
  command -v crontab >/dev/null 2>&1 || return 1
  _crontab_list 2>/dev/null | grep -v '^[[:space:]]*#' | grep -qF -- "$1"
}

# Nur System-Crontabs: lesbare Dateien in /etc/cron.d (LUMEN_CRON_D_DIR) und
# /etc/crontab (LUMEN_SYSTEM_CRONTAB). Die root-Crontab (crontab -l als root)
# ist fuer den Deploy-User nicht lesbar -> Runbook, Abschnitt Janitor.
cron_has_system() {
  local f
  for f in "${LUMEN_CRON_D_DIR:-/etc/cron.d}"/* "${LUMEN_SYSTEM_CRONTAB:-/etc/crontab}"; do
    [ -f "$f" ] && [ -r "$f" ] || continue
    grep -v '^[[:space:]]*#' -- "$f" 2>/dev/null | grep -qF -- "$1" && return 0
  done
  return 1
}

# BACKUP_DIR: expliziter Wert (Aufrufer-Env oder .env) > /opt/lumen/backups
# bzw. $REPO_DIR/backups, falls vorhanden (heutiges Prod) > /opt/backups/lumen.
resolve_backup_dir() {
  local explicit="${1:-${BACKUP_DIR:-}}"
  if [ -n "$explicit" ]; then printf '%s' "$explicit"; return 0; fi
  if [ -d "${REPO_DIR:-/opt/lumen}/backups" ]; then printf '%s' "${REPO_DIR:-/opt/lumen}/backups"; return 0; fi
  printf '%s' /opt/backups/lumen
}

# --- Keycloak --------------------------------------------------------------

# stdin: JSON-Liste von Clients (kcadm get clients). Exit 1, wenn ein aktiver,
# nicht-bearer-only Client den Password-Grant (ROPC) erlaubt.
kc_check_no_ropc() {
  python3 -c '
import json, sys
try:
    clients = json.load(sys.stdin)
except ValueError as exc:
    sys.exit("FEHLER: Client-Liste ist kein JSON: %s" % exc)
if not isinstance(clients, list):
    sys.exit("FEHLER: Client-Liste erwartet")
bad = [c.get("clientId", "?") for c in clients
       if c.get("enabled", True) and not c.get("bearerOnly", False)
       and c.get("directAccessGrantsEnabled", False)]
if bad:
    sys.exit("FEHLER: Clients mit Password-Grant (ROPC): " + ", ".join(sorted(bad)))
print("   kein Client mit Password-Grant (ROPC)")
'
}

# Client-Felder aus der Prod-Realm-JSON; die Prod-Domain wird auf $DOMAIN
# abgebildet (Default identisch). REALM_JSON ueberschreibbar (Tests).
realm_client_json() {
  python3 - "$1" "${DOMAIN:-lumen.mr-development.de}" "${REALM_JSON:-infra/keycloak/lumen-realm.prod.json}" "${@:2}" <<'PY'
import json, sys
client_id, domain, path, keys = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
r = json.load(open(path))
c = next(c for c in r["clients"] if c["clientId"] == client_id)
out = json.dumps({k: c[k] for k in keys if k in c})
print(out.replace("https://lumen.mr-development.de", "https://" + domain))
PY
}

kc_client_uuid() { # realm clientId
  "${KCADM[@]}" get clients -r "$1" -q "clientId=$2" --fields id --format csv --noquotes </dev/null | tr -d '\r'
}

# admin-cli (KC legt ihn in jedem Realm an) im App-Realm ohne ROPC: Werte aus
# der Prod-Realm-JSON. kcadm meldet sich gegen master an, braucht ihn nicht.
kc_harden_admin_cli() {
  local realm="${1:-lumen}" id
  id="$(kc_client_uuid "$realm" admin-cli)"
  if [ -z "$id" ]; then echo "   admin-cli in Realm $realm nicht vorhanden"; return 0; fi
  realm_client_json admin-cli enabled publicClient standardFlowEnabled implicitFlowEnabled \
      directAccessGrantsEnabled serviceAccountsEnabled \
    | "${KCADM[@]}" update "clients/$id" -r "$realm" --merge -f -
  echo "   admin-cli in Realm $realm: Password-Grant (ROPC) aus"
}

kc_assert_no_ropc() {
  local realm="${1:-lumen}"
  "${KCADM[@]}" get clients -r "$realm" --fields clientId,enabled,bearerOnly,directAccessGrantsEnabled </dev/null \
    | kc_check_no_ropc
}

# Reine Pruefung fuer einen Admin, komplett in Python (keine Wort-Trennung von
# Usernamen oder Actions in der Shell):
#   kc_admin_otp_update UID UPDATE_DATEI
#   Eingang: KC_USER_JSON (kcadm get users/UID), KC_CREDS_JSON
#            (kcadm get users/UID/credentials)
#   Ausgang: Statuszeile auf stdout; braucht der Admin CONFIGURE_TOTP, steht
#            das Merge-JSON {"requiredActions": [...]} in UPDATE_DATEI (sonst
#            bleibt sie leer). Kaputtes JSON / fremde ID = Exit != 0.
kc_admin_otp_update() {
  python3 - "$1" "$2" <<'PY'
import json, os, sys
uid, out = sys.argv[1], sys.argv[2]
open(out, "w").close()
try:
    user = json.loads(os.environ.get("KC_USER_JSON", ""))
    creds = json.loads(os.environ.get("KC_CREDS_JSON", ""))
except ValueError as exc:
    sys.exit("FEHLER: Keycloak-Antwort fuer User %s ist kein JSON: %s" % (uid, exc))
if not isinstance(user, dict) or user.get("id") != uid:
    sys.exit("FEHLER: Keycloak-User %s: Antwort passt nicht zur ID" % uid)
if not isinstance(creds, list):
    sys.exit("FEHLER: Keycloak-User %s: Credentials sind keine Liste" % uid)
name = user.get("username") or uid
actions = user.get("requiredActions") or []
if not isinstance(actions, list) or not all(isinstance(a, str) for a in actions):
    sys.exit("FEHLER: Keycloak-User %s: requiredActions unerwartet" % uid)
if any(isinstance(c, dict) and c.get("type") == "otp" for c in creds):
    print("   Admin %s: OTP eingerichtet" % name)
elif "CONFIGURE_TOTP" in actions:
    print("   Admin %s: OTP-Einrichtung ausstehend" % name)
else:
    with open(out, "w") as f:
        f.write(json.dumps({"requiredActions": actions + ["CONFIGURE_TOTP"]}))
    print("   Admin %s: OTP-Einrichtung beim naechsten Login erzwungen" % name)
PY
}

# Admins (Realm-Rolle admin, direkt zugewiesen) ohne OTP-Credential bekommen
# die Required Action CONFIGURE_TOTP. Ab der Einrichtung verlangt der
# Default-Browser-Flow (Conditional OTP, "user configured") das OTP bei jedem
# Login. Bestehende Required Actions bleiben erhalten. Fail-closed: jeder
# Fehler (kcadm, JSON, ungueltige ID) = Exit != 0. Die Shell sieht nur
# gepruefte IDs, nie Usernamen.
kc_require_admin_otp() {
  local realm="${1:-lumen}" list ids uid user creds msg upd rc=0
  # Keycloak liefert ohne max hoechstens 100 Eintraege.
  list="$("${KCADM[@]}" get roles/admin/users -r "$realm" -q first=0 -q max=1000 --fields id </dev/null)" \
    || { echo "FEHLER: Admins (Realm-Rolle admin) nicht abrufbar" >&2; return 1; }
  ids="$(printf '%s' "$list" | python3 -c '
import json, re, sys
try:
    users = json.load(sys.stdin)
except ValueError as exc:
    sys.exit("FEHLER: Admin-Liste ist kein JSON: %s" % exc)
if not isinstance(users, list):
    sys.exit("FEHLER: Admin-Liste erwartet")
for u in users:
    uid = u.get("id") if isinstance(u, dict) else None
    if not isinstance(uid, str) or not re.fullmatch(r"[A-Za-z0-9-]{1,64}", uid):
        sys.exit("FEHLER: ungueltige User-ID in der Admin-Liste: %r" % (uid,))
    print(uid)
')" || return 1
  upd="$(mktemp)" || return 1
  while IFS= read -r uid; do
    [ -n "$uid" ] || continue
    if ! user="$("${KCADM[@]}" get "users/$uid" -r "$realm" </dev/null)" \
        || ! creds="$("${KCADM[@]}" get "users/$uid/credentials" -r "$realm" </dev/null)"; then
      echo "FEHLER: Keycloak-User $uid nicht abrufbar" >&2; rc=1; break
    fi
    msg="$(KC_USER_JSON="$user" KC_CREDS_JSON="$creds" kc_admin_otp_update "$uid" "$upd")" \
      || { rc=1; break; }
    if [ -s "$upd" ]; then
      "${KCADM[@]}" update "users/$uid" -r "$realm" --merge -f - <"$upd" \
        || { echo "FEHLER: CONFIGURE_TOTP fuer User $uid nicht gesetzt" >&2; rc=1; break; }
    fi
    printf '%s\n' "$msg"
  done <<<"$ids"
  rm -f -- "$upd"
  return "$rc"
}

# kcadm speichert Token + Refresh-Token der Master-Session im Container
# ($HOME/.keycloak/kcadm.config). kc_logout beendet die Session zuerst
# serverseitig (OIDC-Logout-Endpoint mit dem gespeicherten Refresh-Token,
# im Container per bash /dev/tcp, Token nur ueber stdin) und loescht danach
# die Datei. Scheitert der Logout, laeuft die Session ueber die Idle-Zeit des
# Master-Realms aus (WARN); die Datei wird trotzdem geloescht.
kc_logout() {
  local c="${KC_CONTAINER:-lumen-keycloak}" req="" port path body code=""
  # shellcheck disable=SC2016 # $HOME wird im Container expandiert
  req="$(docker exec "$c" sh -c 'cat "$HOME/.keycloak/kcadm.config"' 2>/dev/null | python3 -c '
import json, sys, urllib.parse
try:
    cfg = json.load(sys.stdin)
except ValueError:
    sys.exit(1)
for server, realms in (cfg.get("endpoints") or {}).items():
    u = urllib.parse.urlsplit(server)
    if u.scheme != "http" or u.hostname not in ("localhost", "127.0.0.1"):
        continue
    for realm, data in (realms or {}).items():
        rt = (data or {}).get("refreshToken")
        if not rt:
            continue
        form = {"client_id": data.get("clientId") or "admin-cli", "refresh_token": rt}
        if data.get("secret"):
            form["client_secret"] = data["secret"]
        print(u.port or 80)
        print("%s/realms/%s/protocol/openid-connect/logout" % (
            u.path.rstrip("/"), urllib.parse.quote(realm, safe="")))
        print(urllib.parse.urlencode(form))
        sys.exit(0)
sys.exit(1)
' 2>/dev/null)" || req=""
  if [ -n "$req" ]; then
    { IFS= read -r port; IFS= read -r path; IFS= read -r body; } <<<"$req"
    # shellcheck disable=SC2016 # $1/$2/$body werden im Container expandiert
    code="$(printf '%s' "$body" | docker exec -i "$c" bash -c '
body="$(cat)"; exec 3<>"/dev/tcp/127.0.0.1/$1" || exit 1
printf "POST %s HTTP/1.1\r\nHost: localhost:%s\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: %s\r\nConnection: close\r\n\r\n%s" \
  "$2" "$1" "${#body}" "$body" >&3
IFS=" " read -r _ status _ <&3; printf "%s" "$status"' _ "$port" "$path" 2>/dev/null | tr -dc '0-9')" || code=""
  fi
  case "$code" in
    200|204) echo "   kcadm-Master-Session serverseitig beendet" ;;
    *) echo "   WARN: kcadm-Master-Session nicht serverseitig beendet (HTTP ${code:-?}) — laeuft ueber die Idle-Zeit aus" ;;
  esac
  # shellcheck disable=SC2016 # $HOME wird im Container expandiert
  if docker exec "$c" sh -c 'rm -f "$HOME/.keycloak/kcadm.config"' 2>/dev/null; then
    echo "   kcadm-Session im Container entfernt"
  else
    echo "   WARN: kcadm-Session konnte nicht entfernt werden"
  fi
}

