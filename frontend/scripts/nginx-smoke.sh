#!/usr/bin/env bash
# Smoke-Test fuer frontend/nginx.conf (Security-Audit 2026-11, Hinweise Web).
#
# Startet das Prod-nginx-Image mit der Repo-Konfiguration plus einen Stub-
# Upstream (Aliase lumen-api/lumen-keycloak) in einem eigenen Docker-Netz und
# prueft das Verhalten von aussen:
#   - nginx -t
#   - /lumen-images (Garage, seit N9 weg) -> 404, kein SPA-Fallback
#   - /downloads/ (Releases-Ordner, N9): 404 ohne Datei, 200 mit Datei,
#     releases.json no-cache, Installer immutable, kein Listing, nur GET
#   - /api -> relativer Redirect (kein interner Port, kein http://)
#   - Server-Header/Fehlerseite ohne Versionsnummer
#   - X-Forwarded-For: Upstream sieht genau EINE Client-IP
#   - Query-Strings landen nicht im Access-Log
#   - prerenderte HTML-Seiten (/marketplace, /datenschutz) mit no-cache,
#     /assets/ weiter immutable (nach Deploy kein Verweis auf alte Hashes)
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
echo "<html>MARKETPLACE</html>" > "$work/html/marketplace.html"
echo "<html>DATENSCHUTZ</html>" > "$work/html/datenschutz.html"
mkdir -p "$work/html/assets"
echo "console.log(1)" > "$work/html/assets/index-abc123.js"
# Releases-Ordner: startet leer (Zustand nach N9), Dateien kommen spaeter.
mkdir -p "$work/releases"
cat > "$work/stub.conf" <<'EOF'
server {
    listen 4100;
    listen 8080;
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

# Garage ist seit N9 weg: kein Upstream lumen-garage mehr in der Konfig.
check "nginx.conf: kein lumen-garage-Upstream" lacks "$(cat "$frontend/nginx.conf")" "lumen-garage"

echo "==> nginx -t ($image)"
docker run --rm -v "$frontend/nginx.conf:/etc/nginx/conf.d/default.conf:ro" "$image" nginx -t

docker network create "$id" >/dev/null
docker run -d --name "$id-stub" --network "$id" \
  --network-alias lumen-api --network-alias lumen-keycloak \
  -v "$work/stub.conf:/etc/nginx/conf.d/default.conf:ro" "$image" >/dev/null
docker run -d --name "$id-web" --network "$id" -p 127.0.0.1::8080 \
  -v "$frontend/nginx.conf:/etc/nginx/conf.d/default.conf:ro" \
  -v "$work/html:/usr/share/nginx/html:ro" \
  -v "$work/releases:/srv/releases:ro" "$image" >/dev/null
port="$(docker port "$id-web" 8080/tcp | head -n1 | sed 's/.*://')"
base="http://127.0.0.1:$port"
for _ in $(seq 1 50); do
  curl -fs "$base/" >/dev/null 2>&1 && break
  sleep 0.2
done

code_of() { curl -s -o /dev/null -w '%{http_code}' "$@"; }

for path in /lumen-images /lumen-images/ /lumen-images/u/x.jpg /lumen-imagesX; do
  code="$(code_of "$base$path")"
  check "$path -> 404 (code: $code)" eq "$code" "404"
  body="$(curl -s "$base$path")"
  check "$path -> kein SPA-Fallback" lacks "$body" "SPA-INDEX"
done

# Download-Seite: leerer Releases-Ordner.
code="$(code_of "$base/downloads/releases.json")"
check "/downloads/releases.json ohne Datei -> 404 (code: $code)" eq "$code" "404"
body="$(curl -s "$base/downloads/releases.json")"
check "/downloads/releases.json ohne Datei -> kein SPA-Fallback" lacks "$body" "SPA-INDEX"
code="$(code_of "$base/downloads/")"
check "/downloads/ -> 404, kein Listing (code: $code)" eq "$code" "404"

# Dateien nachtraeglich ablegen (Bind-Mount, wie N10-Builds auf dem Host).
echo '{"releases":[]}' > "$work/releases/releases.json"
echo "INSTALLER" > "$work/releases/lumen-0.1.0-x86_64.AppImage"
chmod 644 "$work/releases/releases.json" "$work/releases/lumen-0.1.0-x86_64.AppImage"
code="$(code_of "$base/downloads/releases.json")"
check "/downloads/releases.json mit Datei -> 200 (code: $code)" eq "$code" "200"
body="$(curl -s "$base/downloads/releases.json")"
check "/downloads/releases.json liefert die Datei (body: $body)" eq "$body" '{"releases":[]}'
ct="$(curl -s -o /dev/null -w '%header{content-type}' "$base/downloads/releases.json")"
check "/downloads/releases.json als JSON (Content-Type: $ct)" starts "$ct" "application/json"
body="$(curl -s "$base/downloads/lumen-0.1.0-x86_64.AppImage")"
check "/downloads/<installer> liefert die Datei (body: $body)" eq "$body" "INSTALLER"
code="$(code_of "$base/downloads/lumen-9.9.9.exe")"
check "/downloads/<fehlt> -> 404 (code: $code)" eq "$code" "404"
body="$(curl -s --path-as-is "$base/downloads/../../etc/passwd")"
check "/downloads/../../etc/passwd -> kein Ausbruch aus dem Releases-Ordner" lacks "$body" "root:"
code="$(code_of -X POST "$base/downloads/releases.json")"
check "POST /downloads/releases.json -> 403 (code: $code)" eq "$code" "403"

loc="$(curl -s -o /dev/null -w '%header{location}' "$base/api")"
check "/api -> relativer Redirect auf /api/ (Location: $loc)" eq "$loc" "/api/"

# Alle Cache-Control-Header (expires + add_header ergeben zwei), kommagetrennt.
cc() { curl -s -o /dev/null -D - "$base$1" | tr -d '\r' | sed -n 's/^[Cc]ache-[Cc]ontrol: //p' | paste -sd ',' -; }
body="$(curl -s "$base/marketplace")"
check "/marketplace -> prerenderte Seite (body: $body)" eq "$body" "<html>MARKETPLACE</html>"
for page in /marketplace /datenschutz; do
  c="$(cc "$page")"
  check "$page: Cache-Control no-cache (Cache-Control: $c)" has "$c" "no-cache"
done
c="$(cc /assets/index-abc123.js)"
check "/assets/: Cache-Control immutable (Cache-Control: $c)" has "$c" "immutable"
c="$(cc /assets/index-abc123.js)"
check "/assets/: kein no-cache (Cache-Control: $c)" lacks "$c" "no-cache"
c="$(cc /)"
check "/ (index.html): no-cache (Cache-Control: $c)" has "$c" "no-cache"
c="$(cc /downloads/releases.json)"
check "/downloads/releases.json: Cache-Control no-cache (Cache-Control: $c)" eq "$c" "no-cache"
c="$(cc /downloads/lumen-0.1.0-x86_64.AppImage)"
check "/downloads/<installer>: lang + immutable (Cache-Control: $c)" eq "$c" "public, max-age=31536000, immutable"
# Sandbox-CSP + nosniff auf Releases (Datei und 404), damit nichts als Dokument laeuft.
hdr() { curl -s -o /dev/null -D - "$base$1" | tr -d '\r' | sed -n "s/^$2: //Ip" | head -n1; }
for path in /downloads/releases.json /downloads/lumen-0.1.0-x86_64.AppImage /downloads/fehlt.exe; do
  h="$(hdr "$path" Content-Security-Policy)"
  check "$path: Sandbox-CSP (CSP: $h)" eq "$h" "default-src 'none'; sandbox"
  h="$(hdr "$path" X-Content-Type-Options)"
  check "$path: nosniff ($h)" eq "$h" "nosniff"
done

server="$(curl -s -o /dev/null -w '%header{server}' "$base/")"
check "Server-Header ohne Version (Server: $server)" eq "$server" "nginx"

body="$(curl -s "$base/x.php")"
check "Fehlerseite ohne Versionsnummer" lacks "$body" 'nginx/[0-9]'

body="$(curl -s -H 'X-Forwarded-For: 6.6.6.6, 203.0.113.7' "$base/api/v1/ping")"
check "API sieht genau eine Client-IP (body: $body)" eq "$body" "upstream=4100 xff=203.0.113.7"

body="$(curl -s -H 'X-Forwarded-For: 6.6.6.6, 198.51.100.9' "$base/auth/realms/lumen")"
check "Keycloak sieht genau eine Client-IP (body: $body)" eq "$body" "upstream=8080 xff=198.51.100.9"

# Query-Strings (z. B. OIDC-Callback ?code=...) nie im Access-Log.
curl -s -o /dev/null "$base/callback?code=GEHEIMCODE&state=x"
curl -s -o /dev/null "$base/api/v1/ping?token=GEHEIMQUERY"

sleep 0.3
logs="$(docker logs "$id-web" 2>&1)"
check "Access-Log ohne Query (Callback)" lacks "$logs" GEHEIMCODE
check "Access-Log ohne Query (API)" lacks "$logs" GEHEIMQUERY
check "Access-Log enthaelt den Pfad" has "$logs" "/api/v1/ping"

if [ "$fail" -ne 0 ]; then
  echo "--- nginx-Log ---"; echo "$logs" | tail -n 30
  exit 1
fi
echo "nginx-smoke: alle Pruefungen gruen"
