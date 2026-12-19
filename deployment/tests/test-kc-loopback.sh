#!/usr/bin/env bash
# Loopback-Redirect der Desktop-App (RFC 8252 §7.3) gegen Keycloak 26.8:
# infra/keycloak/lumen-realm.json (Dev-Realm) wird importiert, danach muss der
# Authorize-Request von lumen-desktop mit http://127.0.0.1:<beliebiger Port>/callback
# angenommen werden; fremde Hosts, Pfade und localhost nicht.
#   bash deployment/tests/test-kc-loopback.sh                 (braucht Docker, ~1 min)
#   LUMEN_KC_LOOPBACK_PROBE=1 bash deployment/tests/test-kc-loopback.sh
#       probiert die Kandidaten-Formen nacheinander und druckt das Ergebnis
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
IMAGE="${KC_TEST_IMAGE:-quay.io/keycloak/keycloak:26.8.1}"
docker info >/dev/null 2>&1 || { echo "skip docker nicht verfuegbar"; exit 0; }
cd "$ROOT"
FAIL=0
eq() { if [ "$2" == "$3" ]; then echo "ok   $1"; else echo "FAIL $1: erwartet [$3], bekommen [$2]"; FAIL=1; fi; }
KC="lumen-test-kc-loop-$$"
trap 'docker rm -f "$KC" >/dev/null 2>&1 || true' EXIT

docker run -d --name "$KC" -p 127.0.0.1::8080 \
  -e KC_BOOTSTRAP_ADMIN_USERNAME=admin -e KC_BOOTSTRAP_ADMIN_PASSWORD=admin \
  -e KC_HTTP_RELATIVE_PATH=/auth \
  -v "$ROOT/infra/keycloak/lumen-realm.json:/opt/keycloak/data/import/lumen-realm.json:ro" \
  "$IMAGE" start-dev --import-realm >/dev/null
KCADM=(docker exec -i "$KC" /opt/keycloak/bin/kcadm.sh)
login() {
  docker exec -e KC_CLI_PASSWORD=admin "$KC" /opt/keycloak/bin/kcadm.sh config credentials \
    --server http://localhost:8080/auth --realm master --user admin >/dev/null 2>&1
}
for _ in $(seq 1 90); do login && break; sleep 2; done
login || { echo "FAIL Keycloak nicht bereit"; docker logs "$KC" | tail -30; exit 1; }
HPORT="$(docker port "$KC" 8080/tcp | head -1 | sed 's/.*://')"
BASE="http://127.0.0.1:$HPORT/auth"
echo "ok   Keycloak mit Dev-Realm gestartet ($BASE)"

authz() { python3 "$HERE/kc_flow.py" authorize "$BASE" lumen "$1" "$2"; }
rport() { echo $(( 20000 + RANDOM % 40000 )); }

if [ "${LUMEN_KC_LOOPBACK_PROBE:-0}" = 1 ]; then
  CID="$("${KCADM[@]}" get clients -r lumen -q clientId=lumen-desktop --fields id --format csv --noquotes </dev/null | tr -d '\r')"
  if [ -z "$CID" ]; then
    CID="$("${KCADM[@]}" create clients -r lumen -s clientId=lumen-desktop -s publicClient=true \
      -s standardFlowEnabled=true -s directAccessGrantsEnabled=false -i </dev/null | tr -d '\r')"
  fi
  for form in 'http://127.0.0.1/callback' 'http://127.0.0.1:*/callback' 'http://127.0.0.1/*' 'http://127.0.0.1:*/*'; do
    printf '{"redirectUris":["%s"]}' "$form" | "${KCADM[@]}" update "clients/$CID" -r lumen -f -
    p1="$(rport)"; p2="$(rport)"
    echo "PROBE $form"
    echo "      :$p1/callback -> $(authz lumen-desktop "http://127.0.0.1:$p1/callback")"
    echo "      :$p2/callback -> $(authz lumen-desktop "http://127.0.0.1:$p2/callback")"
    echo "      ohne Port     -> $(authz lumen-desktop "http://127.0.0.1/callback")"
    echo "      :$p1/anders   -> $(authz lumen-desktop "http://127.0.0.1:$p1/anders")"
  done
  exit 0
fi

# --- Client-Form aus der Dev-Realm-JSON ---
for p in "$(rport)" "$(rport)" 53682 65535 1024; do
  eq "loopback 127.0.0.1:$p/callback angenommen" "$(authz lumen-desktop "http://127.0.0.1:$p/callback")" accepted
done
P="$(rport)"
reject() {
  local got; got="$(authz lumen-desktop "$2")"
  case "$got" in rejected*) echo "ok   $1 abgelehnt";; *) echo "FAIL $1: $got"; FAIL=1;; esac
}
reject "anderer Pfad" "http://127.0.0.1:$P/anders"
reject "Pfad-Praefix" "http://127.0.0.1:$P/callbackx"
reject "localhost statt 127.0.0.1" "http://localhost:$P/callback"
reject "fremder Host" "http://evil.example:$P/callback"
reject "Host mit 127.0.0.1-Praefix" "http://127.0.0.1.evil.example:$P/callback"
reject "Userinfo-Trick" "http://127.0.0.1:$P@evil.example/callback"
reject "IPv6-Loopback (nicht registriert)" "http://[::1]:$P/callback"

# ROPC fuer lumen-desktop aus: Password-Grant -> unauthorized_client
ROPC="$(python3 - "$BASE" <<'PY'
import json, sys, urllib.error, urllib.parse, urllib.request
body = urllib.parse.urlencode({"grant_type": "password", "client_id": "lumen-desktop",
                               "username": "x", "password": "y"}).encode()
try:
    r = urllib.request.urlopen(sys.argv[1] + "/realms/lumen/protocol/openid-connect/token", body, timeout=20)
except urllib.error.HTTPError as e:
    r = e
print(json.loads(r.read()).get("error"))
PY
)"
eq "ROPC mit lumen-desktop -> unauthorized_client" "$ROPC" unauthorized_client

if [ "$FAIL" = 0 ]; then echo "ALLE TESTS OK"; else echo "TESTS FEHLGESCHLAGEN"; exit 1; fi
