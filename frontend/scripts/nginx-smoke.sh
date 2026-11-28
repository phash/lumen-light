#!/usr/bin/env bash
# Smoke-Test fuer frontend/nginx.conf (Security-Audit 2026-11, Hinweise Web).
#
# Startet das Prod-nginx-Image mit der Repo-Konfiguration plus einen Stub-
# Upstream (Aliase lumen-api/lumen-keycloak/lumen-garage) in einem eigenen
# Docker-Netz und prueft das Verhalten von aussen:
#   - nginx -t
#   - /lumen-imagesX landet im SPA-Fallback, nicht bei Garage
#   - /api -> relativer Redirect (kein interner Port, kein http://)
#   - Server-Header/Fehlerseite ohne Versionsnummer
#   - X-Forwarded-For: Upstream sieht genau EINE Client-IP
#   - Pre-Signed-Signaturen (Query) landen nicht im Access-Log
#   - S3-Pfad nur GET/POST
# Braucht Docker. Aufruf aus beliebigem Verzeichnis:
#   frontend/scripts/nginx-smoke.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
frontend="$(dirname "$here")"
image="$(sed -n 's/^FROM \(nginxinc\/nginx-unprivileged:[^ ]*\).*/\1/p' "$frontend/Dockerfile")"
[ -n "$image" ] || { echo "FEHLER: nginx-Image nicht im Dockerfile gefunden"; exit 2; }

id="lumen-nginx-smoke-$$"
work="$(mktemp -d)"
cleanup() {
  docker rm -f "$id-web" "$id-stub" >/dev/null 2>&1 || true
  docker network rm "$id" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

mkdir -p "$work/html"
echo "SPA-INDEX" > "$work/html/index.html"
cat > "$work/stub.conf" <<'EOF'
server {
    listen 4100;
    listen 8080;
    listen 3900;
    default_type text/plain;
    location / {
        return 200 "upstream=$server_port xff=$http_x_forwarded_for\n";
    }
}
EOF

fail=0
# check <beschreibung> <kommando...>: Kommando-Exit 0 = ok.
check() {
  local desc="$1"; shift
  if "$@"; then echo "ok   $desc"; else echo "FAIL $desc"; fail=1; fi
}
eq() { [ "$1" = "$2" ]; }
starts() { [[ "$1" == "$2"* ]]; }
has() { grep -q -- "$2" <<<"$1"; }
lacks() { ! grep -q -- "$2" <<<"$1"; }

echo "==> nginx -t ($image)"
docker run --rm -v "$frontend/nginx.conf:/etc/nginx/conf.d/default.conf:ro" "$image" nginx -t

docker network create "$id" >/dev/null
docker run -d --name "$id-stub" --network "$id" \
  --network-alias lumen-api --network-alias lumen-keycloak --network-alias lumen-garage \
  -v "$work/stub.conf:/etc/nginx/conf.d/default.conf:ro" "$image" >/dev/null
docker run -d --name "$id-web" --network "$id" -p 127.0.0.1::8080 \
  -v "$frontend/nginx.conf:/etc/nginx/conf.d/default.conf:ro" \
  -v "$work/html:/usr/share/nginx/html:ro" "$image" >/dev/null
port="$(docker port "$id-web" 8080/tcp | head -n1 | sed 's/.*://')"
base="http://127.0.0.1:$port"
for _ in $(seq 1 50); do
  curl -fs "$base/" >/dev/null 2>&1 && break
  sleep 0.2
done

body="$(curl -s "$base/lumen-imagesX")"
check "/lumen-imagesX -> SPA statt Garage (body: $body)" eq "$body" "SPA-INDEX"

body="$(curl -s "$base/lumen-images")"
check "/lumen-images -> Garage (body: $body)" starts "$body" "upstream=3900"

body="$(curl -s "$base/lumen-images/u/x.jpg?X-Amz-Signature=GEHEIMSIGNATUR")"
check "/lumen-images/... -> Garage (body: $body)" starts "$body" "upstream=3900"

code="$(curl -s -o /dev/null -w '%{http_code}' -X PUT "$base/lumen-images/u/x.jpg")"
check "PUT /lumen-images/... -> 403 (code: $code)" eq "$code" "403"

loc="$(curl -s -o /dev/null -w '%header{location}' "$base/api")"
check "/api -> relativer Redirect auf /api/ (Location: $loc)" eq "$loc" "/api/"

server="$(curl -s -o /dev/null -w '%header{server}' "$base/")"
check "Server-Header ohne Version (Server: $server)" eq "$server" "nginx"

body="$(curl -s "$base/x.php")"
check "Fehlerseite ohne Versionsnummer" lacks "$body" 'nginx/[0-9]'

body="$(curl -s -H 'X-Forwarded-For: 6.6.6.6, 203.0.113.7' "$base/api/v1/ping")"
check "API sieht genau eine Client-IP (body: $body)" eq "$body" "upstream=4100 xff=203.0.113.7"

body="$(curl -s -H 'X-Forwarded-For: 6.6.6.6, 198.51.100.9' "$base/auth/realms/lumen")"
check "Keycloak sieht genau eine Client-IP (body: $body)" eq "$body" "upstream=8080 xff=198.51.100.9"

sleep 0.3
logs="$(docker logs "$id-web" 2>&1)"
check "Access-Log ohne Query-Signatur" lacks "$logs" GEHEIMSIGNATUR
check "Access-Log enthaelt den Pfad" has "$logs" "/lumen-images/u/x.jpg"

if [ "$fail" -ne 0 ]; then
  echo "--- nginx-Log ---"; echo "$logs" | tail -n 30
  exit 1
fi
echo "nginx-smoke: alle Pruefungen gruen"
