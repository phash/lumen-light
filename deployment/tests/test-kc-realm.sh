#!/usr/bin/env bash
# Tests fuer die Keycloak-Haertung: infra/keycloak/lumen-realm.prod.json wird
# in ein echtes Keycloak (gleiche Version wie Prod) importiert, danach laufen
# die kcadm-Funktionen aus deployment/lib/ops.sh dagegen (wie deploy.sh
# Schritt 6): kein Client mit ROPC, admin-cli-Haertung bei Drift,
# Offline-Regel (nur lumen-desktop bekommt Offline-Tokens, echter Login per
# Auth-Code + PKCE, kein ROPC), OTP-Pflicht fuer Admins, kcadm-Logout.
#   bash deployment/tests/test-kc-realm.sh      (braucht Docker, ~3-4 min)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
IMAGE="${KC_TEST_IMAGE:-quay.io/keycloak/keycloak:26.8.1}"
docker info >/dev/null 2>&1 || { echo "skip docker nicht verfuegbar"; exit 0; }
cd "$ROOT"
# shellcheck source=../lib/ops.sh disable=SC1091 # CI ruft shellcheck ohne -x
. deployment/lib/ops.sh
FAIL=0
eq() { if [ "$2" == "$3" ]; then echo "ok   $1"; else echo "FAIL $1: erwartet [$3], bekommen [$2]"; FAIL=1; fi; }
KC="lumen-test-kc-$$"
trap 'docker rm -f "$KC" >/dev/null 2>&1 || true' EXIT

docker run -d --name "$KC" -p 127.0.0.1::8080 -e KC_BOOTSTRAP_ADMIN_USERNAME=admin -e KC_BOOTSTRAP_ADMIN_PASSWORD=admin \
  -e KC_HTTP_RELATIVE_PATH=/auth \
  -v "$ROOT/infra/keycloak/lumen-realm.prod.json:/opt/keycloak/data/import/lumen-realm.json:ro" \
  "$IMAGE" start-dev --import-realm >/dev/null

KCADM=(docker exec -i "$KC" /opt/keycloak/bin/kcadm.sh)
# shellcheck disable=SC2034 # von lib/ops.sh (kc_logout) genutzt
KC_CONTAINER="$KC"
login() {
  docker exec -e KC_CLI_PASSWORD=admin "$KC" /opt/keycloak/bin/kcadm.sh config credentials \
    --server http://localhost:8080/auth --realm master --user admin >/dev/null 2>&1
}
for _ in $(seq 1 90); do login && break; sleep 2; done
login || { echo "FAIL Keycloak nicht bereit"; docker logs "$KC" | tail -30; exit 1; }
echo "ok   Keycloak mit Prod-Realm gestartet"

# --- Realm-Werte aus der Prod-JSON sind angekommen (Import akzeptiert sie) ---
REALM="$("${KCADM[@]}" get realms/lumen </dev/null)"
val() { printf '%s' "$REALM" | python3 -c "import json,sys;print(json.dumps(json.load(sys.stdin).get('$1')))"; }
eq "revokeRefreshToken" "$(val revokeRefreshToken)" true
eq "refreshTokenMaxReuse" "$(val refreshTokenMaxReuse)" 0
eq "failureFactor" "$(val failureFactor)" 8
eq "registrationAllowed bleibt an (Produktentscheidung)" "$(val registrationAllowed)" true
POL="$(val passwordPolicy)"
case "$POL" in *"maxLength(128)"*) echo "ok   passwordPolicy maxLength(128)";; *) echo "FAIL passwordPolicy ohne maxLength: $POL"; FAIL=1;; esac
case "$POL" in *"notEmail"*) echo "ok   passwordPolicy notEmail";; *) echo "FAIL passwordPolicy ohne notEmail: $POL"; FAIL=1;; esac

# --- Frisch importiert: kein Client erlaubt ROPC (auch nicht admin-cli) ---
if kc_assert_no_ropc lumen >/dev/null 2>&1; then echo "ok   Import: kein Client mit ROPC"
else echo "FAIL Import: Client mit ROPC"; kc_assert_no_ropc lumen || true; FAIL=1; fi

# --- Offline-Regel (N9): offline_access nur fuer lumen-desktop ---
eq "offlineSessionIdleTimeout 30 Tage" "$(val offlineSessionIdleTimeout)" 2592000
eq "offlineSessionMaxLifespanEnabled" "$(val offlineSessionMaxLifespanEnabled)" true
eq "offlineSessionMaxLifespan 90 Tage" "$(val offlineSessionMaxLifespan)" 7776000
eq "Client lumen-desktop existiert" "$([ -n "$(kc_client_uuid lumen lumen-desktop)" ] && echo ja || echo nein)" ja
# Keycloak 26.8 haengt beim Import offline_access an die Realm-Standard-Scopes
# und an alle eingebauten Clients (account, account-console, admin-cli, ...);
# per Teil-Realm-JSON nicht abstellbar. Wie in deploy.sh raeumt
# kc_ensure_offline_rule das direkt nach dem Import auf.
if kc_assert_offline_rule lumen >/dev/null 2>&1; then echo "info Import allein erfuellt die Offline-Regel"
else echo "info Import allein: $(kc_assert_offline_rule lumen 2>&1 | head -c 400)"; fi
if kc_ensure_offline_rule lumen >/dev/null 2>&1 && kc_assert_offline_rule lumen >/dev/null 2>&1; then
  echo "ok   Import + kc_ensure_offline_rule: Offline-Regel und lumen-desktop wie gewollt"
else echo "FAIL Import + kc_ensure_offline_rule"; kc_assert_offline_rule lumen || true; FAIL=1; fi
HPORT="$(docker port "$KC" 8080/tcp | head -1 | sed 's/.*://')"
BASE="http://127.0.0.1:$HPORT/auth"
WEB_REDIRECT="https://lumen.mr-development.de/callback"
APP_REDIRECT="http://127.0.0.1:$(( 20000 + RANDOM % 40000 ))/callback"
UPW="Desk-Test-2026-$$"
"${KCADM[@]}" create users -r lumen -s username=desk@test.invalid -s email=desk@test.invalid \
  -s firstName=Desk -s lastName=Test -s enabled=true -s emailVerified=true </dev/null >/dev/null
"${KCADM[@]}" set-password -r lumen --username desk@test.invalid --new-password "$UPW" </dev/null
flow() { python3 "$HERE/kc_flow.py" login "$BASE" lumen "$1" "$2" desk@test.invalid "$UPW" "$3"; }
no_offline() { # Label Ergebnis: alles ausser typ=Offline ist richtig
  case "$2" in typ=Offline|"") echo "FAIL $1: [$2]"; FAIL=1;; *) echo "ok   $1 ($2)";; esac
}
ACCOUNT_REDIRECT="$BASE/realms/lumen/account/"
check_tokens() { # Suffix
  eq "lumen-frontend ohne offline_access: normaler Refresh-Token$1" \
    "$(flow lumen-frontend "$WEB_REDIRECT" "openid")" "typ=Refresh"
  eq "lumen-frontend bekommt kein Offline-Token$1" \
    "$(flow lumen-frontend "$WEB_REDIRECT" "openid offline_access")" "error=invalid_scope"
  eq "account-console ohne offline_access: normaler Refresh-Token$1" \
    "$(flow account-console "$ACCOUNT_REDIRECT" "openid")" "typ=Refresh"
  no_offline "account-console bekommt kein Offline-Token$1" \
    "$(flow account-console "$ACCOUNT_REDIRECT" "openid offline_access")"
  eq "lumen-desktop bekommt Offline-Token$1" \
    "$(flow lumen-desktop "$APP_REDIRECT" "openid offline_access")" "typ=Offline"
}
check_tokens ""

# Drift wie Prod vor N9: lumen-desktop fehlt, offline_access nicht in den
# Default-Rollen, lumen-frontend, account-console und die Realm-Standard-Scopes
# haben den optionalen Scope offline_access.
"${KCADM[@]}" delete "clients/$(kc_client_uuid lumen lumen-desktop)" -r lumen </dev/null
"${KCADM[@]}" remove-roles -r lumen --rname default-roles-lumen --rolename offline_access </dev/null
OSID="$(kc_scope_uuid lumen offline_access)"
"${KCADM[@]}" update "clients/$(kc_client_uuid lumen lumen-frontend)/optional-client-scopes/$OSID" -r lumen </dev/null
"${KCADM[@]}" update "clients/$(kc_client_uuid lumen account-console)/optional-client-scopes/$OSID" -r lumen </dev/null
"${KCADM[@]}" update "realms/lumen/default-optional-client-scopes/$OSID" </dev/null
if kc_assert_offline_rule lumen >/dev/null 2>&1; then echo "FAIL Drift: Offline-Regel haette anschlagen muessen"; FAIL=1
else echo "ok   Drift: Offline-Regel schlaegt an"; fi
kc_ensure_desktop_client lumen >/dev/null
kc_ensure_offline_rule lumen >/dev/null
if kc_assert_offline_rule lumen >/dev/null 2>&1; then echo "ok   nach kc_ensure_*: Offline-Regel erfuellt (Neuanlage)"
else echo "FAIL nach kc_ensure_*: Offline-Regel"; kc_assert_offline_rule lumen || true; FAIL=1; fi
check_tokens " (nach Neuanlage)"
# Drift am bestehenden Client: ROPC an, PKCE weg, Device-Grant an, Audience-Mapper weg, Scope weg.
DCID="$(kc_client_uuid lumen lumen-desktop)"
"${KCADM[@]}" update "clients/$DCID" -r lumen -s directAccessGrantsEnabled=true \
  -s 'attributes."pkce.code.challenge.method"=' \
  -s 'attributes."oauth2.device.authorization.grant.enabled"=true' </dev/null
DMID="$("${KCADM[@]}" get "clients/$DCID/protocol-mappers/models" -r lumen </dev/null \
  | python3 -c "import json,sys;print(next(m['id'] for m in json.load(sys.stdin) if m['name']=='audience-lumen-api'))")"
"${KCADM[@]}" delete "clients/$DCID/protocol-mappers/models/$DMID" -r lumen </dev/null
"${KCADM[@]}" delete "clients/$DCID/optional-client-scopes/$OSID" -r lumen </dev/null
if kc_assert_offline_rule lumen >/dev/null 2>&1; then echo "FAIL Drift lumen-desktop: haette anschlagen muessen"; FAIL=1
else echo "ok   Drift lumen-desktop: Pruefung schlaegt an"; fi
kc_ensure_desktop_client lumen >/dev/null
kc_ensure_offline_rule lumen >/dev/null
if kc_assert_offline_rule lumen >/dev/null 2>&1 && kc_assert_no_ropc lumen >/dev/null 2>&1; then
  echo "ok   nach kc_ensure_*: lumen-desktop wieder wie gewollt (Aktualisierung)"
else echo "FAIL nach kc_ensure_* (Aktualisierung)"; kc_assert_offline_rule lumen || true; FAIL=1; fi
eq "genau ein Client lumen-desktop" "$("${KCADM[@]}" get clients -r lumen -q clientId=lumen-desktop --fields id </dev/null \
  | python3 -c 'import json,sys;print(len(json.load(sys.stdin)))')" 1
check_tokens " (nach Aktualisierung)"

# --- Drift wie im heutigen Prod (admin-cli mit ROPC): Check schlaegt an,
# kc_harden_admin_cli behebt es ---
ACLI="$("${KCADM[@]}" get clients -r lumen -q clientId=admin-cli --fields id --format csv --noquotes </dev/null | tr -d '\r')"
"${KCADM[@]}" update "clients/$ACLI" -r lumen -s directAccessGrantsEnabled=true </dev/null
if kc_assert_no_ropc lumen >/dev/null 2>&1; then echo "FAIL Drift: Check haette anschlagen muessen"; FAIL=1
else echo "ok   Drift: Check schlaegt an"; fi
kc_harden_admin_cli lumen >/dev/null
if kc_assert_no_ropc lumen >/dev/null 2>&1; then echo "ok   nach kc_harden_admin_cli kein ROPC"
else echo "FAIL nach kc_harden_admin_cli weiter ROPC"; FAIL=1; fi
# Echter Token-Request: admin-cli lehnt den Password-Grant jetzt ab.
CODE="$(docker exec "$KC" bash -c 'exec 3<>/dev/tcp/127.0.0.1/8080; body="grant_type=password&client_id=admin-cli&username=x&password=y";
  printf "POST /auth/realms/lumen/protocol/openid-connect/token HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: ${#body}\r\nConnection: close\r\n\r\n%s" "$body" >&3; cat <&3' \
  | grep -o '"error":"[a-z_]*"' | head -1)"
eq "ROPC mit admin-cli -> unauthorized_client" "$CODE" '"error":"unauthorized_client"'

# --- OTP-Pflicht fuer Realm-Rolle admin ---
"${KCADM[@]}" create users -r lumen -s username=chef@test.invalid -s email=chef@test.invalid \
  -s enabled=true -s 'requiredActions=["VERIFY_EMAIL"]' </dev/null >/dev/null 2>&1
"${KCADM[@]}" create users -r lumen -s username=nutzer@test.invalid -s email=nutzer@test.invalid \
  -s enabled=true </dev/null >/dev/null 2>&1
"${KCADM[@]}" create users -r lumen -s username=chef2@test.invalid -s email=chef2@test.invalid \
  -s enabled=true </dev/null >/dev/null 2>&1
"${KCADM[@]}" add-roles -r lumen --uusername chef@test.invalid --rolename admin </dev/null
"${KCADM[@]}" add-roles -r lumen --uusername chef2@test.invalid --rolename admin </dev/null
kc_require_admin_otp lumen >/dev/null
kc_require_admin_otp lumen >/dev/null
ra() { "${KCADM[@]}" get users -r lumen -q "username=$1" --fields requiredActions </dev/null \
  | python3 -c 'import json,sys;print(",".join(sorted(json.load(sys.stdin)[0].get("requiredActions",[]))))'; }
eq "Admin bekommt CONFIGURE_TOTP (bestehende Actions bleiben, keine Dublette)" "$(ra chef@test.invalid)" "CONFIGURE_TOTP,VERIFY_EMAIL"
eq "Normaler Nutzer bleibt ohne OTP-Pflicht" "$(ra nutzer@test.invalid)" ""
eq "Admin ohne Required Actions bekommt genau CONFIGURE_TOTP" "$(ra chef2@test.invalid)" "CONFIGURE_TOTP"

# --- Effektive Admins: Gruppe (inkl. Untergruppe), Composite-Rollen ---
mkuser() { "${KCADM[@]}" create users -r lumen -s "username=$1" -s "email=$1" -s enabled=true -i </dev/null | tr -d '\r'; }
join() { "${KCADM[@]}" update "users/$1/groups/$2" -r lumen -s realm=lumen -s "userId=$1" -s "groupId=$2" -n </dev/null >/dev/null; }
U_GRP="$(mkuser gruppe@test.invalid)"; U_SUB="$(mkuser untergruppe@test.invalid)"
U_COMP="$(mkuser composite@test.invalid)"; U_CGRP="$(mkuser compgruppe@test.invalid)"
U_CLI="$(mkuser clientrolle@test.invalid)"; U_NO="$(mkuser keinadmin@test.invalid)"
G_OPS="$("${KCADM[@]}" create groups -r lumen -s name=ops -i </dev/null | tr -d '\r')"
G_SUB="$("${KCADM[@]}" create "groups/$G_OPS/children" -r lumen -s name=nacht -i </dev/null | tr -d '\r')"
"${KCADM[@]}" add-roles -r lumen --gid "$G_OPS" --rolename admin </dev/null >/dev/null
join "$U_GRP" "$G_OPS"; join "$U_SUB" "$G_SUB"
# Realm-Composite superadmin enthaelt admin; Gruppe leitung hat superadmin.
"${KCADM[@]}" create roles -r lumen -s name=superadmin </dev/null >/dev/null
"${KCADM[@]}" add-roles -r lumen --rname superadmin --rolename admin </dev/null >/dev/null
"${KCADM[@]}" add-roles -r lumen --uusername composite@test.invalid --rolename superadmin </dev/null >/dev/null
G_LEIT="$("${KCADM[@]}" create groups -r lumen -s name=leitung -i </dev/null | tr -d '\r')"
"${KCADM[@]}" add-roles -r lumen --gid "$G_LEIT" --rolename superadmin </dev/null >/dev/null
join "$U_CGRP" "$G_LEIT"
# Client-Rolle (Composite) im Client lumen-frontend, enthaelt superadmin.
FCID="$(kc_client_uuid lumen lumen-frontend)"
"${KCADM[@]}" create "clients/$FCID/roles" -r lumen -s name=betrieb </dev/null >/dev/null
CROLE="$("${KCADM[@]}" get "clients/$FCID/roles/betrieb" -r lumen --fields id --format csv --noquotes </dev/null | tr -d '\r')"
"${KCADM[@]}" add-roles -r lumen --rid "$CROLE" --rolename superadmin </dev/null >/dev/null
"${KCADM[@]}" add-roles -r lumen --uusername clientrolle@test.invalid --cclientid lumen-frontend --rolename betrieb </dev/null >/dev/null
# Gruppe ohne admin: Mitglied bleibt aussen vor.
G_NO="$("${KCADM[@]}" create groups -r lumen -s name=fotografen -i </dev/null | tr -d '\r')"
join "$U_NO" "$G_NO"
# Client-Rolle admin des API-Clients (clientId == KEYCLOAK_AUDIENCE) zaehlt
# wie im Backend; admin an einem fremden Client nicht.
U_AUD="$(mkuser apiadmin@test.invalid)"; U_AUDG="$(mkuser apigruppe@test.invalid)"
U_FREMD="$(mkuser fremdadmin@test.invalid)"
ACID="$("${KCADM[@]}" create clients -r lumen -s clientId=lumen-api -s bearerOnly=true \
  -s directAccessGrantsEnabled=false -i </dev/null | tr -d '\r')"
"${KCADM[@]}" create "clients/$ACID/roles" -r lumen -s name=admin </dev/null >/dev/null
"${KCADM[@]}" add-roles -r lumen --uusername apiadmin@test.invalid --cclientid lumen-api --rolename admin </dev/null >/dev/null
G_API="$("${KCADM[@]}" create groups -r lumen -s name=api-betrieb -i </dev/null | tr -d '\r')"
G_APISUB="$("${KCADM[@]}" create "groups/$G_API/children" -r lumen -s name=api-nacht -i </dev/null | tr -d '\r')"
"${KCADM[@]}" add-roles -r lumen --gid "$G_API" --cclientid lumen-api --rolename admin </dev/null >/dev/null
join "$U_AUDG" "$G_APISUB"
"${KCADM[@]}" create "clients/$FCID/roles" -r lumen -s name=admin </dev/null >/dev/null
"${KCADM[@]}" add-roles -r lumen --uusername fremdadmin@test.invalid --cclientid lumen-frontend --rolename admin </dev/null >/dev/null
EFF="$(kc_effective_admin_ids lumen lumen-api 2>/dev/null || echo FEHLER)"
has() { if printf '%s\n' "$EFF" | grep -qx -- "$1"; then echo ja; else echo nein; fi; }
eq "effektiv: Gruppenmitglied" "$(has "$U_GRP")" ja
eq "effektiv: Untergruppen-Mitglied" "$(has "$U_SUB")" ja
eq "effektiv: Halter der Composite-Rolle" "$(has "$U_COMP")" ja
eq "effektiv: Gruppe mit Composite-Rolle" "$(has "$U_CGRP")" ja
eq "effektiv: Client-Composite-Rolle" "$(has "$U_CLI")" ja
eq "effektiv: Gruppe ohne admin nicht" "$(has "$U_NO")" nein
eq "effektiv: Client-Rolle admin von lumen-api" "$(has "$U_AUD")" ja
eq "effektiv: Untergruppe mit Client-Rolle admin von lumen-api" "$(has "$U_AUDG")" ja
eq "effektiv: admin am fremden Client nicht" "$(has "$U_FREMD")" nein
kc_require_admin_otp lumen lumen-api >/dev/null
for u in gruppe untergruppe composite compgruppe clientrolle apiadmin apigruppe; do
  eq "OTP-Pflicht: $u" "$(ra "$u@test.invalid")" "CONFIGURE_TOTP"
done
eq "OTP-Pflicht: keinadmin bleibt frei" "$(ra keinadmin@test.invalid)" ""
eq "OTP-Pflicht: fremdadmin bleibt frei" "$(ra fremdadmin@test.invalid)" ""
# Browser-Flow verlangt OTP, sobald konfiguriert: Default-Flow (KC 26.8)
# "Browser - Conditional 2FA" mit "user configured"; OTP ist dort die einzige
# aktive Alternative (WebAuthn/Recovery-Codes DISABLED) und damit Pflicht.
FLOW="$("${KCADM[@]}" get authentication/flows/browser/executions -r lumen </dev/null)"
HAS_OTP="$(printf '%s' "$FLOW" | python3 -c '
import json, sys
e = json.load(sys.stdin)
cond = any(x.get("providerId") == "conditional-user-configured" and x.get("level") == 2 for x in e)
otp = any(x.get("providerId") == "auth-otp-form" and x.get("requirement") in ("REQUIRED", "ALTERNATIVE") for x in e)
print(cond and otp)')"
eq "Browser-Flow hat Conditional OTP" "$HAS_OTP" True
[ "$HAS_OTP" = True ] || printf '%s' "$FLOW" | python3 -c 'import json,sys;[print("     ", x.get("level"), x.get("providerId") or x.get("displayName"), x.get("requirement")) for x in json.load(sys.stdin)]'

# --- kcadm-Logout: Master-Session serverseitig beendet + Datei weg ---
RT="$(docker exec "$KC" sh -c 'cat "$HOME/.keycloak/kcadm.config"' | python3 -c '
import json, sys
c = json.load(sys.stdin)
print(next(iter(next(iter(c["endpoints"].values())).values()))["refreshToken"])')"
# Refresh-Grant (admin-cli, public) mit dem gespeicherten Token; Body per stdin.
refresh_error() {
  printf 'grant_type=refresh_token&client_id=admin-cli&refresh_token=%s' "$1" \
    | docker exec -i "$KC" bash -c 'body="$(cat)"; exec 3<>/dev/tcp/127.0.0.1/8080
  printf "POST /auth/realms/master/protocol/openid-connect/token HTTP/1.1\r\nHost: localhost:8080\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: ${#body}\r\nConnection: close\r\n\r\n%s" "$body" >&3; cat <&3' \
    | tee -a "$KC_HTTP_LOG" | grep -o '"error":"[a-z_]*"\|"access_token"' | head -1
}
KC_HTTP_LOG="$(mktemp)"
eq "vor Logout: Refresh-Token gueltig" "$(refresh_error "$RT")" '"access_token"'
LOGOUT_OUT="$(kc_logout)"
eq "kc_logout meldet serverseitigen Logout" "$(printf '%s\n' "$LOGOUT_OUT" | grep -c 'serverseitig beendet')" 1
eq "nach Logout: Refresh-Token ungueltig" "$(refresh_error "$RT")" '"error":"invalid_grant"'
[ "$FAIL" = 0 ] || grep -o '"error_description":"[^"]*"' "$KC_HTTP_LOG" | sed 's/^/     /'
rm -f "$KC_HTTP_LOG"
if "${KCADM[@]}" get realms/lumen </dev/null >/dev/null 2>&1; then echo "FAIL kcadm nach Logout noch angemeldet"; FAIL=1
else echo "ok   kcadm nach Logout abgemeldet"; fi

if [ "$FAIL" = 0 ]; then echo "ALLE TESTS OK"; else echo "TESTS FEHLGESCHLAGEN"; exit 1; fi
