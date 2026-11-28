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
  cur="$(crontab -l 2>/dev/null)" || cur=""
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

cron_has() {
  command -v crontab >/dev/null 2>&1 || return 1
  crontab -l 2>/dev/null | grep -v '^[[:space:]]*#' | grep -qF -- "$1"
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

# Admins (Realm-Rolle admin, direkt zugewiesen) ohne OTP-Credential bekommen
# die Required Action CONFIGURE_TOTP. Ab der Einrichtung verlangt der
# Default-Browser-Flow (Conditional OTP, "user configured") das OTP bei jedem
# Login. Bestehende Required Actions bleiben erhalten.
kc_require_admin_otp() {
  local realm="${1:-lumen}" uid
  "${KCADM[@]}" get roles/admin/users -r "$realm" --fields id,username,requiredActions </dev/null \
    | python3 -c '
import json, sys
for u in json.load(sys.stdin):
    print(u["id"], ",".join(u.get("requiredActions") or []), u.get("username", "?"))
' | while read -r uid actions name; do
    if "${KCADM[@]}" get "users/$uid/credentials" -r "$realm" </dev/null \
        | python3 -c 'import json,sys; sys.exit(0 if any(c.get("type") == "otp" for c in json.load(sys.stdin)) else 1)'; then
      echo "   Admin $name: OTP eingerichtet"
      continue
    fi
    case ",$actions," in *,CONFIGURE_TOTP,*) echo "   Admin $name: OTP-Einrichtung ausstehend"; continue ;; esac
    ACTIONS="$actions" python3 -c '
import json, os
a = [x for x in os.environ["ACTIONS"].split(",") if x]
print(json.dumps({"requiredActions": a + ["CONFIGURE_TOTP"]}))' \
      | "${KCADM[@]}" update "users/$uid" -r "$realm" --merge -f -
    echo "   Admin $name: OTP-Einrichtung beim naechsten Login erzwungen"
  done
}

# kcadm speichert Token + Refresh-Token der Master-Session im Container
# ($HOME/.keycloak/kcadm.config). Nach dem Deploy entfernen.
kc_logout() {
  docker exec "${KC_CONTAINER:-lumen-keycloak}" sh -c 'rm -f "$HOME/.keycloak/kcadm.config"' 2>/dev/null \
    && echo "   kcadm-Session im Container entfernt" \
    || echo "   WARN: kcadm-Session konnte nicht entfernt werden"
}
