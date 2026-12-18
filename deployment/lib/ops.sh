# shellcheck shell=bash
# Betriebs-Helfer fuer deploy.sh, backup.sh und janitor.sh (per `.` eingebunden).
#
#   alert MSG...                    Alarm ueber ALERT_CMD (optional, aus .env)
#   alert_throttled KEY SEK MSG...  hoechstens ein Alarm pro KEY und Zeitfenster
#   alert_reset KEY                 Drossel fuer KEY zuruecksetzen (Problem weg)
#   cron_ensure MARKER ZEILE        Crontab-Eintrag idempotent setzen
#   cron_has MUSTER                 gibt es einen Crontab-Eintrag mit MUSTER?
#   cron_has_system MUSTER          ... in /etc/cron.d bzw. /etc/crontab?
#   cron_remove MARKER              markierte Zeilen aus der User-Crontab
#   lumen_cron_line JOB REPO_DIR    Cron-Zeile fuer janitor|backup (deploy.sh)
#   janitor_probe LOGDATEI          Janitor-Probelauf (deploy.sh)
#   swap_caddy_block                Lumen-Block im Cluster-Caddyfile ersetzen (deploy.sh)
#   redis_drop_volume_container CONTAINER SERVICE CMD...  Redis-Dienst mit altem Volume entfernen (deploy.sh)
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
# Wie cron selbst zaehlen in cron.d nur Dateinamen aus [A-Za-z0-9_-]
# (lumen.bak, lumen~, lumen.dpkg-old laufen nie). Die Zeile muss MUSTER und
# REPO_DIR (Default /opt/lumen) als Pfad enthalten — ein Eintrag fuer ein
# anderes Checkout (/opt/lumen-alt, /srv/lumen) zaehlt nicht.
cron_has_system() {
  local f line
  for f in "${LUMEN_CRON_D_DIR:-/etc/cron.d}"/* "${LUMEN_SYSTEM_CRONTAB:-/etc/crontab}"; do
    if [ ! -f "$f" ] || [ ! -r "$f" ]; then continue; fi
    if [ "$f" != "${LUMEN_SYSTEM_CRONTAB:-/etc/crontab}" ]; then
      [[ "${f##*/}" =~ ^[A-Za-z0-9_-]+$ ]] || continue
    fi
    while IFS= read -r line; do
      _cron_line_has_repo "$line" && return 0
    done < <(grep -v '^[[:space:]]*#' -- "$f" 2>/dev/null | grep -F -- "$1")
  done
  return 1
}

# Enthaelt ZEILE ${REPO_DIR} als ganzen Pfad (danach Ende, /, Leerzeichen
# oder Shell-Trenner)?
_cron_line_has_repo() {
  local rest="$1" repo="${REPO_DIR:-/opt/lumen}" after
  repo="${repo%/}"
  [ -n "$repo" ] || return 1
  while [[ "$rest" == *"$repo"* ]]; do
    after="${rest#*"$repo"}"
    case "${after:0:1}" in
      ""|/|" "|$'\t'|";"|"&"|"|"|")"|"'"|'"') return 0 ;;
    esac
    rest="$after"
  done
  return 1
}

# Alle Zeilen mit MARKER aus der User-Crontab entfernen (z. B. wenn der Job
# in einer System-Crontab steht -> sonst laeuft er doppelt). Kein Treffer
# bzw. kein crontab-Binary = nichts zu tun (Exit 0). crontab -l/-schreiben
# scheitert = Exit 1, Crontab bleibt unveraendert.
cron_remove() {
  local marker="$1" cur new
  command -v crontab >/dev/null 2>&1 || return 0
  cur="$(_crontab_list)" || return 1
  printf '%s\n' "$cur" | grep -qF -- "$marker" || return 0
  new="$(printf '%s\n' "$cur" | grep -vF -- "$marker" || true)"
  printf '%s' "${new:+$new$'\n'}" | crontab - \
    || { echo "FEHLER: crontab schreiben fehlgeschlagen" >&2; return 1; }
  if crontab -l 2>/dev/null | grep -qF -- "$marker"; then
    echo "FEHLER: Crontab-Eintrag '$marker' nach dem Entfernen noch vorhanden" >&2; return 1
  fi
  echo "   Crontab: Eintrag '$marker' entfernt"
}

# Cron-Zeile mit Marker, wie deploy.sh sie eintraegt. janitor.sh/backup.sh
# finden ihr Checkout selbst (Skript-Verzeichnis), das `cd` setzt nur das
# Arbeitsverzeichnis und den Log-Pfad.
lumen_cron_line() { # janitor|backup REPO_DIR
  local repo="${2%/}"
  case "$1" in
    janitor) printf '%s' "*/5 * * * * cd ${repo} && bash deployment/janitor.sh >> ${repo}/janitor.log 2>&1 # lumen:janitor" ;;
    backup)  printf '%s' "45 2 * * * cd ${repo} && bash deployment/backup.sh >> ${repo}/backup.log 2>&1 # lumen:backup" ;;
    *) echo "FEHLER: lumen_cron_line: unbekannter Job '$1'" >&2; return 1 ;;
  esac
}

# Probelauf des Janitors nach dem Deploy (Ausgabe nach LOGDATEI). Laeuft
# gerade ein Janitor (Cron), wartet janitor.sh bis JANITOR_LOCK_WAIT
# (Default 300 s) auf den Lock; Exit 75 = weiterhin gehalten (Shell-Lock
# oder Postgres-Advisory-Lock) -> uebersprungen, kein Fehler. Bricht den
# Deploy nie ab (Exit 0); JANITOR_SCRIPT ueberschreibbar (Tests). Ohne
# geerbtes REPO_DIR, damit der Probelauf die Cron-Umgebung nachstellt.
janitor_probe() {
  local log="$1" rc=0
  env -u REPO_DIR JANITOR_LOCK_WAIT="${JANITOR_LOCK_WAIT:-300}" \
    bash "${JANITOR_SCRIPT:-deployment/janitor.sh}" >>"$log" 2>&1 || rc=$?
  case "$rc" in
    0)  echo "   Janitor-Probelauf OK ($log)" ;;
    75) echo "   Janitor-Probelauf uebersprungen (Lock) — ein anderer Janitor laeuft noch, $log pruefen" ;;
    *)  echo "   WARN: Janitor-Probelauf fehlgeschlagen (rc=$rc) — $log pruefen" ;;
  esac
  return 0
}

# N9: lumen-redis laeuft ohne Volume (tmpfs /data, --save ""). Das Redis-Image
# deklariert VOLUME /data, und Compose reicht beim Neuanlegen (`up -d`) das
# Volume des alten Containers an /data weiter (getestet mit Compose v5) — auch
# mit tmpfs darueber bliebe das alte Volume lumen_lumen-redis-data "in use".
# Haengt am Container noch ein Volume, wird er vor dem `up -d` entfernt; dann
# legt Compose ihn ohne Erbe neu an. Idempotent, ohne Container no-op.
# CONTAINER = Docker-Containername (`docker inspect`), SERVICE = Compose-Dienst
# (`compose rm`), danach der Compose-Befehl. Ausgabe erst in eine Variable:
# ein frueh beendetes `grep -q` in der Pipe liesse docker unter pipefail in
# SIGPIPE laufen und den Treffer verschlucken.
redis_drop_volume_container() { # CONTAINER SERVICE COMPOSE-BEFEHL...
  local container="$1" service="$2" mounts
  shift 2
  mounts="$(docker inspect -f '{{range .Mounts}}{{.Type}} {{end}}' "$container" 2>/dev/null)" || return 0
  if grep -qw volume <<<"$mounts"; then
    echo "   $container haengt noch an einem Volume -> Container wird neu angelegt"
    "$@" rm -sf "$service"
  fi
}

# Caddy-Block ersetzen (deploy.sh, Schritt 5). Neue Datei erst als Kopie
# bauen und mit dem Cluster-Caddy-Image validieren — eine kaputte Live-Datei
# wuerde beim naechsten Caddy-Restart (Reboot, Deploy eines anderen Projekts)
# ALLE Sites des VPS mitreissen. Danach per `cat >` IN PLACE schreiben: der
# Caddyfile ist als Einzeldatei gemountet, ein `mv` (neue Inode) saehe der
# Container nicht.
# Der eingefuegte Inhalt (infra/caddy/lumen.caddyfile, ueberschreibbar per
# CADDY_BLOCK_FILE) steht zwischen "# --- Lumen BEGIN ---" und
# "# --- Lumen END ---" und wird genau dort ersetzt -> idempotent, auch mit
# mehreren Top-Level-Bloecken. Altformat (bis 2026-11, nur "# --- Lumen ---"):
# Domain-Block, Marker und alle aufgelaufenen Kopien des Kopfkommentars
# ("# Lumen · light ..." bis zur ersten Nicht-Kommentarzeile) einmalig
# entfernen, neuer Block ans Ende. Von den Sicherungen ${CADDYFILE}.bak.<ts>
# bleiben die CADDY_BAK_KEEP (Default 5) neuesten.
swap_caddy_block() {
  local new="${CADDYFILE}.lumen-new"
  cp "$CADDYFILE" "${CADDYFILE}.bak.$(date +%Y%m%d-%H%M%S)"
  _caddy_prune_bak
  if ! python3 - "$CADDYFILE" "$DOMAIN" "${CADDY_BLOCK_FILE:-infra/caddy/lumen.caddyfile}" "$new" <<'PY'
import sys
caddyfile, domain, blockfile, target = sys.argv[1:5]
BEGIN, END, OLD = "# --- Lumen BEGIN ---", "# --- Lumen END ---", "# --- Lumen ---"
lines = open(caddyfile, encoding="utf-8").read().splitlines(keepends=True)
block = open(blockfile, encoding="utf-8").read().rstrip("\n") + "\n"
insert = BEGIN + "\n" + block + END + "\n"
marks = [i for i, l in enumerate(lines) if l.strip() in (BEGIN, END)]
kinds = [lines[i].strip() for i in marks]
if marks:
    if kinds != [BEGIN, END]:
        sys.exit("FEHLER: Caddyfile: Lumen-Marker kaputt (%s) — von Hand reparieren" % ", ".join(kinds))
    b, e = marks
    text = "".join(lines[:b]) + insert + "".join(lines[e + 1:])
else:
    out, i, n = [], 0, len(lines)
    while i < n:
        s = lines[i]
        if s.startswith(domain + " {"):
            depth = s.count("{") - s.count("}"); i += 1
            while i < n and depth > 0:
                depth += lines[i].count("{") - lines[i].count("}"); i += 1
            continue  # ganzen Block ueberspringen
        if s.strip() == OLD:
            i += 1
            continue
        if s.startswith("# Lumen · light"):
            # Kopfkommentar einer Alt-Einfuegung bis zur ersten Nicht-Kommentarzeile
            while i < n and lines[i].startswith("#"):
                i += 1
            continue
        out.append(s); i += 1
    rest = "".join(out).rstrip()
    text = (rest + "\n\n" if rest else "") + insert
open(target, "w", encoding="utf-8").write(text)
PY
  then
    rm -f -- "$new"
    echo "FEHLER: neuer Caddyfile nicht erzeugbar — Live-Datei unveraendert"; return 1
  fi
  local image env_args=()
  image="$(docker inspect -f '{{.Config.Image}}' "$CADDY_CONTAINER")"
  [ -f "$CADDY_ENV" ] && env_args=(--env-file "$CADDY_ENV")
  if ! docker run --rm "${env_args[@]}" -v "$new:/etc/caddy/Caddyfile:ro" "$image" \
       caddy validate --config /etc/caddy/Caddyfile >/dev/null; then
    echo "FEHLER: neuer Caddyfile ungueltig — Live-Datei unveraendert ($new)"; return 1
  fi
  cat "$new" > "$CADDYFILE"; rm -f "$new"
  # Der Cluster-Caddy hat `admin off` -> `caddy reload` (Admin-API) geht NICHT.
  # Konfig wird per Container-Restart geladen (kurzer Blip fuer alle Sites).
  docker restart "$CADDY_CONTAINER" >/dev/null
  echo "   Lumen-Block ersetzt, validiert, Caddy neu gestartet."
}

# Nur die CADDY_BAK_KEEP neuesten ${CADDYFILE}.bak.YYYYMMDD-HHMMSS behalten
# (der Zeitstempel im Namen sortiert chronologisch).
_caddy_prune_bak() {
  local keep="${CADDY_BAK_KEEP:-5}" f i=0
  [[ "$keep" =~ ^[1-9][0-9]*$ ]] || keep=5
  while IFS= read -r f; do
    i=$((i + 1))
    [ "$i" -le "$keep" ] || rm -f -- "$f"
  done < <(find "$(dirname "$CADDYFILE")" -maxdepth 1 -type f -regextype posix-extended \
             -regex ".*/$(basename "$CADDYFILE")\\.bak\\.[0-9]{8}-[0-9]{6}" | LC_ALL=C sort -r)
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

# --- Offline-Tokens nur fuer die Desktop-App (N9, Spec M6) ---------------
#   kc_scope_uuid REALM NAME          UUID eines Client-Scopes (leer = fehlt)
#   kc_ensure_desktop_client [REALM]  lumen-desktop anlegen oder angleichen
#   kc_ensure_offline_rule [REALM]    offline_access in default-roles-REALM,
#                                     Client-Scope offline_access weg von jedem
#                                     Client ausser lumen-desktop und aus den
#                                     Realm-Standard-Scopes, danach Assert
#   kc_assert_offline_rule [REALM]    Exit 1 bei jeder Abweichung
# Sollwerte aus der Prod-Realm-JSON (REALM_JSON ueberschreibbar).
KC_DESKTOP_KEYS=(clientId name description enabled publicClient standardFlowEnabled implicitFlowEnabled
                 directAccessGrantsEnabled serviceAccountsEnabled frontchannelLogout protocol
                 redirectUris webOrigins attributes)

kc_scope_uuid() {
  "${KCADM[@]}" get client-scopes -r "$1" --fields id,name </dev/null \
    | python3 -c 'import json,sys;print(next((s["id"] for s in json.load(sys.stdin) if s["name"]==sys.argv[1]),""))' "$2"
}

# Liste der Client-Scope-UUIDs eines Clients (KIND = default|optional).
_kc_client_scope_ids() { # realm clientUuid kind
  "${KCADM[@]}" get "clients/$2/$3-client-scopes" -r "$1" </dev/null \
    | python3 -c 'import json,sys;[print(s["id"]) for s in json.load(sys.stdin)]'
}

kc_ensure_desktop_client() {
  local realm="${1:-lumen}" id sid mid
  id="$(kc_client_uuid "$realm" lumen-desktop)"
  if [ -z "$id" ]; then
    id="$(realm_client_json lumen-desktop "${KC_DESKTOP_KEYS[@]}" protocolMappers \
            defaultClientScopes optionalClientScopes \
          | "${KCADM[@]}" create clients -r "$realm" -f - -i | tr -d '\r')"
    [ -n "$id" ] || { echo "FEHLER: Client lumen-desktop nicht anlegbar" >&2; return 1; }
    echo "   Client lumen-desktop angelegt"
  else
    realm_client_json lumen-desktop "${KC_DESKTOP_KEYS[@]}" \
      | "${KCADM[@]}" update "clients/$id" -r "$realm" --merge -f -
    echo "   Client lumen-desktop angeglichen"
  fi
  # Audience-Mapper (included.custom.audience, siehe lumen-frontend): fehlt er,
  # anlegen, sonst die Konfiguration aus der Realm-JSON setzen.
  mid="$("${KCADM[@]}" get "clients/$id/protocol-mappers/models" -r "$realm" </dev/null \
    | python3 -c "import json,sys;print(next((m['id'] for m in json.load(sys.stdin) if m['name']=='audience-lumen-api'),''))")"
  if [ -z "$mid" ]; then
    realm_client_json lumen-desktop protocolMappers \
      | python3 -c "import json,sys;print(json.dumps(next(m for m in json.load(sys.stdin)['protocolMappers'] if m['name']=='audience-lumen-api')))" \
      | "${KCADM[@]}" create "clients/$id/protocol-mappers/models" -r "$realm" -f -
  else
    realm_client_json lumen-desktop protocolMappers \
      | python3 -c "import json,sys;m=next(m for m in json.load(sys.stdin)['protocolMappers'] if m['name']=='audience-lumen-api');m['id']=sys.argv[1];print(json.dumps(m))" "$mid" \
      | "${KCADM[@]}" update "clients/$id/protocol-mappers/models/$mid" -r "$realm" -f -
  fi
  # offline_access nur als optionaler Scope (App fordert ihn mit scope= an).
  sid="$(kc_scope_uuid "$realm" offline_access)"
  [ -n "$sid" ] || { echo "FEHLER: Client-Scope offline_access fehlt im Realm $realm" >&2; return 1; }
  if _kc_client_scope_ids "$realm" "$id" default | grep -qx -- "$sid"; then
    "${KCADM[@]}" delete "clients/$id/default-client-scopes/$sid" -r "$realm" </dev/null
  fi
  if ! _kc_client_scope_ids "$realm" "$id" optional | grep -qx -- "$sid"; then
    "${KCADM[@]}" update "clients/$id/optional-client-scopes/$sid" -r "$realm" </dev/null
    echo "   lumen-desktop: optionaler Client-Scope offline_access gesetzt"
  fi
}

kc_ensure_offline_rule() {
  local realm="${1:-lumen}" sid kind cid
  # Rolle offline_access in den Default-Rollen, sonst bekommt niemand ein
  # Offline-Token (auch lumen-desktop nicht). Wer eines bekommt, entscheidet
  # allein der Client-Scope offline_access: nur lumen-desktop hat ihn.
  "${KCADM[@]}" add-roles -r "$realm" --rname "default-roles-$realm" --rolename offline_access </dev/null
  sid="$(kc_scope_uuid "$realm" offline_access)"
  [ -n "$sid" ] || { echo "FEHLER: Client-Scope offline_access fehlt im Realm $realm" >&2; return 1; }
  # Realm-Standard-Scopes: sonst erbt jeder kuenftig angelegte Client den Scope.
  for kind in default-optional default-default; do
    if "${KCADM[@]}" get "realms/$realm/$kind-client-scopes" </dev/null \
         | python3 -c 'import json,sys;sys.exit(0 if any(s["id"]==sys.argv[1] for s in json.load(sys.stdin)) else 1)' "$sid"; then
      "${KCADM[@]}" delete "realms/$realm/$kind-client-scopes/$sid" </dev/null
      echo "   Realm $realm: offline_access aus $kind-client-scopes entfernt"
    fi
  done
  # Jeder Client ausser lumen-desktop (auch account-console, account,
  # security-admin-console, admin-cli, lumen-frontend): Scope weg. Bearer-only
  # Clients (realm-management, broker) stellen keine Tokens aus; KC verbietet
  # Aenderungen an realm-management (403) -> ausgenommen.
  "${KCADM[@]}" get clients -r "$realm" --fields id,clientId,bearerOnly,defaultClientScopes,optionalClientScopes </dev/null \
    | python3 -c '
import json, sys
for c in json.load(sys.stdin):
    if c["clientId"] == "lumen-desktop" or c.get("bearerOnly", False):
        continue
    for kind, key in (("default", "defaultClientScopes"), ("optional", "optionalClientScopes")):
        if "offline_access" in (c.get(key) or []):
            print(c["id"], kind, c["clientId"])
' | while read -r cid kind name; do
    if "${KCADM[@]}" delete "clients/$cid/$kind-client-scopes/$sid" -r "$realm" </dev/null; then
      echo "   $name: Client-Scope offline_access ($kind) entfernt"
    else
      echo "FEHLER: $name: Client-Scope offline_access ($kind) nicht entfernbar" >&2
    fi
  done
  kc_assert_offline_rule "$realm"
}

kc_assert_offline_rule() {
  local realm="${1:-lumen}" did
  did="$(kc_client_uuid "$realm" lumen-desktop)"
  KC_A_REALM="$("${KCADM[@]}" get "realms/$realm" </dev/null)" \
  KC_A_ROLES="$("${KCADM[@]}" get "roles/default-roles-$realm/composites/realm" -r "$realm" </dev/null)" \
  KC_A_RDD="$("${KCADM[@]}" get "realms/$realm/default-default-client-scopes" </dev/null)" \
  KC_A_RDO="$("${KCADM[@]}" get "realms/$realm/default-optional-client-scopes" </dev/null)" \
  KC_A_CLIENTS="$("${KCADM[@]}" get clients -r "$realm" --fields id,clientId,bearerOnly,defaultClientScopes,optionalClientScopes </dev/null)" \
  KC_A_D="$(if [ -n "$did" ]; then "${KCADM[@]}" get "clients/$did" -r "$realm" </dev/null; else echo null; fi)" \
  KC_A_DD="$(if [ -n "$did" ]; then "${KCADM[@]}" get "clients/$did/default-client-scopes" -r "$realm" </dev/null; else echo null; fi)" \
  KC_A_DO="$(if [ -n "$did" ]; then "${KCADM[@]}" get "clients/$did/optional-client-scopes" -r "$realm" </dev/null; else echo null; fi)" \
  python3 - "${REALM_JSON:-infra/keycloak/lumen-realm.prod.json}" <<'PY'
import json, os, sys
want = json.load(open(sys.argv[1]))
g = {k: json.loads(os.environ["KC_A_" + k]) for k in ("REALM", "ROLES", "RDD", "RDO", "CLIENTS", "D", "DD", "DO")}
names = lambda xs: {x["name"] for x in (xs or [])}
bad = []
for k in ("offlineSessionIdleTimeout", "offlineSessionMaxLifespanEnabled", "offlineSessionMaxLifespan"):
    if g["REALM"].get(k) != want[k]:
        bad.append("Realm %s=%r (soll %r)" % (k, g["REALM"].get(k), want[k]))
if "offline_access" not in names(g["ROLES"]):
    bad.append("offline_access fehlt in den Default-Rollen")
if "offline_access" in names(g["RDD"]) | names(g["RDO"]):
    bad.append("offline_access in den Realm-Standard-Client-Scopes")
ids = [c.get("clientId") for c in g["CLIENTS"]]
if "lumen-frontend" not in ids:
    bad.append("lumen-frontend fehlt")
for c in g["CLIENTS"]:
    if "defaultClientScopes" not in c or "optionalClientScopes" not in c:
        bad.append("%s: Scope-Listen nicht lesbar" % c.get("clientId"))
        continue
    if c.get("bearerOnly", False):
        continue  # stellt keine Tokens aus
    if c["clientId"] != "lumen-desktop" and "offline_access" in c["defaultClientScopes"] + c["optionalClientScopes"]:
        bad.append("%s hat den Client-Scope offline_access" % c["clientId"])
d = g["D"]
if d is None:
    bad.append("lumen-desktop fehlt")
else:
    wd = next(c for c in want["clients"] if c["clientId"] == "lumen-desktop")
    # Sicherheitsinvarianten fest, nicht aus der JSON.
    must = {"enabled": True, "publicClient": True, "standardFlowEnabled": True, "implicitFlowEnabled": False,
            "directAccessGrantsEnabled": False, "serviceAccountsEnabled": False, "bearerOnly": False}
    bad += ["lumen-desktop %s=%r" % (k, d.get(k)) for k, v in must.items() if d.get(k, False) != v]
    attrs = d.get("attributes") or {}
    if attrs.get("pkce.code.challenge.method") != "S256":
        bad.append("lumen-desktop ohne PKCE S256")
    for k in ("oauth2.device.authorization.grant.enabled", "standard.token.exchange.enabled",
              "oidc.ciba.grant.enabled"):
        if attrs.get(k) == "true":
            bad.append("lumen-desktop %s=true" % k)
    if sorted(d.get("redirectUris") or []) != sorted(wd["redirectUris"]):
        bad.append("lumen-desktop redirectUris=%r" % d.get("redirectUris"))
    if d.get("webOrigins"):
        bad.append("lumen-desktop webOrigins=%r" % d.get("webOrigins"))
    if not any(m.get("protocolMapper") == "oidc-audience-mapper"
               and m.get("config", {}).get("included.custom.audience") == "lumen-api"
               and m.get("config", {}).get("access.token.claim") == "true"
               for m in d.get("protocolMappers") or []):
        bad.append("lumen-desktop ohne Audience-Mapper lumen-api")
    if "offline_access" not in names(g["DO"]):
        bad.append("lumen-desktop ohne optionalen Client-Scope offline_access")
    if "offline_access" in names(g["DD"]):
        bad.append("lumen-desktop hat offline_access als Default-Scope")
if bad:
    sys.exit("FEHLER: Offline-Regel/lumen-desktop weicht ab: " + "; ".join(bad))
print("   Offline-Regel ok: Client-Scope offline_access nur an lumen-desktop (PKCE S256, kein ROPC),"
      " nicht in den Realm-Standard-Scopes")
PY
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

# Effektive Admins des Realms (stdout: gepruefte User-IDs, eine pro Zeile,
# sortiert, ohne Dubletten).
#   kc_effective_admin_ids [REALM] [AUDIENCE]   (Defaults lumen, lumen-api)
# Wie das Backend (_has_admin_role in backend/app/auth.py) Admin erkennt und
# Keycloak die Rollen ins Token schreibt:
#   - Saat = Realm-Rolle admin + Client-Rolle admin des EIGENEN API-Clients
#     (clientId == AUDIENCE = KEYCLOAK_AUDIENCE). Gibt es diesen Client oder
#     seine Rolle admin nicht, entfaellt diese Saat (Hinweis auf stderr).
#     admin-Rollen anderer Clients zaehlen nicht (wie im Backend).
#   - Rollen R = Saat + alle Composite-Rollen (Realm- und Client-Rollen,
#     transitiv), die eine Rolle aus R enthalten
#   - User mit direkter Zuweisung einer Rolle aus R
#   - Mitglieder von Gruppen mit einer Rolle aus R, rekursiv inkl. aller
#     Untergruppen (Untergruppen erben die Rollen der Eltern)
# Die Aufloesung laeuft komplett in Python (kcadm per subprocess, Argumente
# als Liste, kein Shell-Parsing). Fail-closed (Exit != 0, FEHLER auf stderr):
# kcadm-Fehler, kein JSON, keine Liste, ungueltige ID oder Rollenname, Rolle
# admin fehlt, AUDIENCE-Client mehrfach vorhanden, oder eine Liste hat
# >= KC_PAGE_MAX (1000) Eintraege (koennte abgeschnitten sein).
kc_effective_admin_ids() {
  python3 - "${1:-lumen}" "${2:-lumen-api}" "${KCADM[@]}" <<'PY'
import json, os, re, subprocess, sys

realm, audience, kcadm = sys.argv[1], sys.argv[2], sys.argv[3:]
MAX = int(os.environ.get("KC_PAGE_MAX") or 1000)
ID = re.compile(r"[A-Za-z0-9-]{1,64}")
ROLE_NAME = re.compile(r"[A-Za-z0-9_.:@-]{1,255}")


def fail(msg):
    sys.exit("FEHLER: Admin-Aufloesung: " + msg)


def get(path):
    args = kcadm + ["get", path, "-r", realm, "-q", "first=0", "-q", "max=%d" % MAX]
    try:
        p = subprocess.run(args, stdin=subprocess.DEVNULL, capture_output=True, timeout=120)
    except (OSError, subprocess.SubprocessError) as exc:
        fail("kcadm get %s: %s" % (path, exc))
    if p.returncode != 0:
        err = p.stderr.decode("utf-8", "replace").strip().replace("\n", " ")[:300]
        fail("kcadm get %s fehlgeschlagen (rc=%d): %s" % (path, p.returncode, err))
    try:
        data = json.loads(p.stdout)
    except ValueError as exc:
        fail("kcadm get %s: kein JSON: %s" % (path, exc))
    if not isinstance(data, list):
        fail("kcadm get %s: Liste erwartet" % path)
    if len(data) >= MAX:
        fail("kcadm get %s: %d Eintraege = Seitenlimit, Liste evtl. abgeschnitten" % (path, len(data)))
    return data


def ident(obj, what):
    v = obj.get("id") if isinstance(obj, dict) else None
    if not isinstance(v, str) or not ID.fullmatch(v):
        fail("ungueltige ID (%s): %r" % (what, v))
    return v


roles = {}       # Rollen-ID -> Pfad-Praefix fuer users/groups
names = {}       # Rollen-ID -> Anzeigename
composites = []  # IDs der Composite-Rollen
for r in get("roles"):
    rid = ident(r, "Realm-Rolle")
    roles[rid] = ("roles", r.get("name"))
    names[rid] = str(r.get("name"))
    if r.get("composite"):
        composites.append(rid)
admin = [rid for rid, (_, n) in roles.items() if n == "admin"]
if len(admin) != 1:
    fail("Realm-Rolle admin fehlt")
aud_clients = 0
for c in get("clients"):
    cid = ident(c, "Client")
    own = isinstance(c, dict) and c.get("clientId") == audience
    aud_clients += own
    for r in get("clients/%s/roles" % cid):
        rid = ident(r, "Client-Rolle")
        roles[rid] = ("clients/%s/roles" % cid, r.get("name"))
        names[rid] = "%s/%s" % (c.get("clientId") or cid, r.get("name"))
        if r.get("composite"):
            composites.append(rid)
        if own and r.get("name") == "admin":
            admin.append(rid)
if aud_clients > 1:
    fail("Client %r (KEYCLOAK_AUDIENCE) %d-mal vorhanden" % (audience, aud_clients))
if aud_clients == 0:
    print("   Admin-Aufloesung: Client %r (KEYCLOAK_AUDIENCE) fehlt, nur Realm-Rolle admin" % audience,
          file=sys.stderr)
elif len(admin) == 1:
    print("   Admin-Aufloesung: Client %r ohne Rolle admin, nur Realm-Rolle admin" % audience,
          file=sys.stderr)
children = {rid: {ident(x, "Composite-Bestandteil") for x in get("roles-by-id/%s/composites" % rid)}
            for rid in composites}

# Transitive Huelle: jede Composite-Rolle, die eine Rolle aus R enthaelt.
eff = set(admin)
changed = True
while changed:
    changed = False
    for parent, kids in children.items():
        if parent not in eff and kids & eff:
            eff.add(parent)
            changed = True

users, groups = set(), set()
for rid in sorted(eff):
    prefix, name = roles[rid]
    if not isinstance(name, str) or not ROLE_NAME.fullmatch(name):
        fail("Rollenname nicht verwendbar: %r" % (name,))
    base = "%s/%s" % (prefix, name)
    users |= {ident(u, "User") for u in get(base + "/users")}
    groups |= {ident(g, "Gruppe") for g in get(base + "/groups")}

seen, stack = set(), sorted(groups)
while stack:
    gid = stack.pop()
    if gid in seen:
        continue
    seen.add(gid)
    users |= {ident(u, "User") for u in get("groups/%s/members" % gid)}
    stack.extend(ident(g, "Untergruppe") for g in get("groups/%s/children" % gid))

print("   Admin-Aufloesung: Rollen %s, %d Gruppe(n), %d User"
      % (", ".join(sorted(names[r] for r in eff)), len(seen), len(users)), file=sys.stderr)
for uid in sorted(users):
    print(uid)
PY
}

# Effektive Admins (kc_effective_admin_ids: Realm-Rolle admin und Client-Rolle
# admin des AUDIENCE-Clients, direkt, ueber Gruppen und Composite-Rollen) ohne OTP-Credential bekommen die Required Action
# CONFIGURE_TOTP. Ab der Einrichtung verlangt der Default-Browser-Flow
# (Conditional OTP, "user configured") das OTP bei jedem Login. Bestehende
# Required Actions bleiben erhalten. Fail-closed: jeder Fehler (Aufloesung,
# kcadm, JSON, ungueltige ID, Update) = Exit != 0 mit FEHLER. Die Shell sieht
# nur gepruefte IDs, nie Usernamen.
kc_require_admin_otp() { # [REALM] [AUDIENCE]
  local realm="${1:-lumen}" audience="${2:-lumen-api}" ids uid user creds msg upd rc=0
  ids="$(kc_effective_admin_ids "$realm" "$audience")" \
    || { echo "FEHLER: Admins (Realm-Rolle admin, effektiv) nicht aufloesbar" >&2; return 1; }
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

