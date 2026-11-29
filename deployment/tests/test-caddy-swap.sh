#!/usr/bin/env bash
# Tests fuer swap_caddy_block (deployment/lib/ops.sh): Lumen-Block im
# Cluster-Caddyfile ersetzen, idempotent ueber beliebig viele Deploys,
# fremde Sites unangetastet, Altformat (ohne BEGIN/END-Marker) wird einmal
# bereinigt, .bak-Dateien begrenzt. docker ist ein Fake im PATH
# (inspect/run validate/restart).
#   bash deployment/tests/test-caddy-swap.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
# shellcheck source=../lib/ops.sh
. "$HERE/../lib/ops.sh"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
FAIL=0
eq() { if [ "$2" == "$3" ]; then echo "ok   $1"; else echo "FAIL $1: erwartet [$3], bekommen [$2]"; FAIL=1; fi; }

mkdir -p "$T/bin" "$T/caddy"
cat > "$T/bin/docker" <<EOF
#!/usr/bin/env bash
printf '%s\n' "\$*" >> "$T/docker.argv"
case "\$1" in
  inspect) echo "caddy:2" ;;
  run)     [ "\${FAKE_VALIDATE_FAIL:-0}" = 1 ] && exit 1; exit 0 ;;
  restart) exit 0 ;;
  *)       echo "fake docker: unerwartet: \$*" >&2; exit 2 ;;
esac
EOF
chmod +x "$T/bin/docker"
PATH="$T/bin:$PATH"

export CADDYFILE="$T/caddy/Caddyfile" CADDY_CONTAINER=caddy-proxy CADDY_ENV="$T/caddy/.env"
export DOMAIN=lumen.mr-development.de CADDY_BLOCK_FILE="$ROOT/infra/caddy/lumen.caddyfile"

FOREIGN_HEAD='{
    admin off
}

(security_headers) {
    header X-Foo bar
}

# Fremdes Projekt
andere.example.org {
    reverse_proxy andere:80
}'
FOREIGN_TAIL='# Spaeter angehaengtes Projekt
spaeter.example.org {
    respond "hi"
}'
printf '%s\n' "$FOREIGN_HEAD" > "$CADDYFILE"

swap() { (cd "$ROOT" && swap_caddy_block) >/dev/null; }

swap; cp "$CADDYFILE" "$T/run1"
swap; cp "$CADDYFILE" "$T/run2"
swap
if cmp -s "$T/run1" "$T/run2" && cmp -s "$T/run2" "$CADDYFILE"; then
  echo "ok   zweiter und dritter Lauf byte-gleich zum ersten"
else
  echo "FAIL Lauf 1/2/3 unterschiedlich"; { diff "$T/run1" "$CADDYFILE" || true; } | head -20; FAIL=1
fi
eq "Lumen-Kopfkommentar genau einmal" "$(grep -c '^# Lumen · light' "$CADDYFILE")" 1
eq "Lumen-Domain-Block genau einmal" "$(grep -c "^$DOMAIN {" "$CADDYFILE")" 1
eq "BEGIN-Marker genau einmal" "$(grep -c '^# --- Lumen BEGIN ---$' "$CADDYFILE")" 1
eq "END-Marker genau einmal" "$(grep -c '^# --- Lumen END ---$' "$CADDYFILE")" 1
eq "fremder Teil davor unveraendert" "$(head -n "$(printf '%s\n' "$FOREIGN_HEAD" | wc -l)" "$CADDYFILE")" "$FOREIGN_HEAD"

# Fremde Site NACH dem Lumen-Block (anderes Projekt hat spaeter angehaengt):
# bleibt stehen, Lumen wird an seiner Stelle ersetzt.
printf '\n%s\n' "$FOREIGN_TAIL" >> "$CADDYFILE"
cp "$CADDYFILE" "$T/with-tail"
swap
if cmp -s "$T/with-tail" "$CADDYFILE"; then echo "ok   fremde Site danach bleibt, Datei unveraendert"
else echo "FAIL fremde Site danach"; { diff "$T/with-tail" "$CADDYFILE" || true; } | head -20; FAIL=1; fi

# Altformat (bis 2026-11): "# --- Lumen ---" + Kopfkommentar, nach drei
# Deploys mit drei Kopien des Kopfkommentars (nur der Domain-Block wurde
# ersetzt). Ein Lauf bereinigt das auf den sauberen Stand.
{
  printf '%s\n' "$FOREIGN_HEAD"
  for _ in 1 2; do
    printf '\n'
    sed -n '1,/^$/p' "$CADDY_BLOCK_FILE" | sed '$d'
  done
  printf '\n# --- Lumen ---\n'
  cat "$CADDY_BLOCK_FILE"
} > "$CADDYFILE"
eq "Altformat-Fixture: drei Kopfkommentare" "$(grep -c '^# Lumen · light' "$CADDYFILE")" 3
swap
if cmp -s "$T/run1" "$CADDYFILE"; then echo "ok   Altformat -> sauberer Stand (= Lauf 1)"
else echo "FAIL Altformat nicht bereinigt"; { diff "$T/run1" "$CADDYFILE" || true; } | head -30; FAIL=1; fi

# Ungueltiger Caddyfile laut validate: Live-Datei bleibt unveraendert.
cp "$CADDYFILE" "$T/before-invalid"
if (cd "$ROOT" && FAKE_VALIDATE_FAIL=1 swap_caddy_block) >/dev/null 2>&1; then
  echo "FAIL validate-Fehler haette rc != 0 liefern muessen"; FAIL=1
else echo "ok   validate-Fehler -> rc != 0"; fi
if cmp -s "$T/before-invalid" "$CADDYFILE"; then echo "ok   validate-Fehler: Live-Datei unveraendert"
else echo "FAIL validate-Fehler: Live-Datei veraendert"; FAIL=1; fi

# BEGIN ohne END (Handarbeit kaputt): Abbruch statt Rest der Datei zu loeschen.
printf '%s\n# --- Lumen BEGIN ---\nlumen.mr-development.de {\n}\n%s\n' "$FOREIGN_HEAD" "$FOREIGN_TAIL" > "$CADDYFILE"
cp "$CADDYFILE" "$T/before-broken"
if swap 2>/dev/null; then echo "FAIL BEGIN ohne END haette abbrechen muessen"; FAIL=1
else echo "ok   BEGIN ohne END -> Abbruch"; fi
if cmp -s "$T/before-broken" "$CADDYFILE"; then echo "ok   BEGIN ohne END: Live-Datei unveraendert"
else echo "FAIL BEGIN ohne END: Live-Datei veraendert"; FAIL=1; fi

# .bak-Dateien: hoechstens CADDY_BAK_KEEP (Default 5) bleiben.
rm -f "$CADDYFILE".bak.*
for i in 1 2 3 4 5 6 7; do touch -d "-$i days" "$CADDYFILE.bak.2026010$i-000000"; done
printf '%s\n' "$FOREIGN_HEAD" > "$CADDYFILE"
swap
eq "hoechstens 5 .bak-Dateien" "$(find "$T/caddy" -maxdepth 1 -name 'Caddyfile.bak.*' | wc -l | tr -d ' ')" 5
eq "neueste .bak-Datei ist von heute" \
  "$(find "$T/caddy" -maxdepth 1 -name "Caddyfile.bak.$(date +%Y%m%d)-*" | wc -l | tr -d ' ')" 1
eq "keine .lumen-new-Reste" "$(find "$T/caddy" -maxdepth 1 -name '*.lumen-new' | wc -l | tr -d ' ')" 0

[ "$FAIL" = 0 ] && echo "ALLE TESTS OK" || { echo "TESTS FEHLGESCHLAGEN"; exit 1; }
