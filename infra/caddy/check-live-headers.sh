#!/usr/bin/env bash
# Vergleicht die Live-Security-Header mit infra/caddy/security_headers.snippet.caddy
# (Security-Audit 2026-11: Header-Drift zwischen Repo und Cluster-Caddy).
#
# Aufruf: infra/caddy/check-live-headers.sh [URL ...]
#   Default-URLs: https://lumen.mr-development.de/ und .../library
# Exit 0 = alle Header wie im Snippet, 1 = Drift, 2 = Aufruf-/Netzfehler.
# Nach jedem Deploy (oder als Cron) laufen lassen.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
snippet="$here/security_headers.snippet.caddy"
[ "$#" -gt 0 ] || set -- "https://lumen.mr-development.de/" "https://lumen.mr-development.de/library"

# Soll-Zeilen zwischen den Markern: `Name "Wert"` bzw. `-Name` (= muss fehlen).
expected="$(sed -n '/# BEGIN security_headers/,/# END security_headers/p' "$snippet" \
  | sed 's/^[[:space:]]*//' | grep -E '^(-?[A-Za-z][A-Za-z-]*)( "|$)' || true)"
[ -n "$expected" ] || { echo "FEHLER: keine Header im Snippet gefunden"; exit 2; }

drift=0
for url in "$@"; do
  if ! live="$(curl -sS -o /dev/null -D - --max-time 15 "$url" | tr -d '\r')"; then
    echo "FEHLER: $url nicht erreichbar"; exit 2
  fi
  while IFS= read -r line; do
    if [[ "$line" == -* ]]; then
      name="${line#-}"
      if grep -qi "^${name}:" <<<"$live"; then
        echo "DRIFT $url: $name sollte fehlen, ist $(grep -i "^${name}:" <<<"$live" | head -n1)"
        drift=1
      fi
      continue
    fi
    name="${line%% *}"
    want="${line#* }"; want="${want#\"}"; want="${want%\"}"
    got="$(grep -i "^${name}:" <<<"$live" | head -n1 | sed 's/^[^:]*:[[:space:]]*//' || true)"
    if [ "$got" != "$want" ]; then
      echo "DRIFT $url: $name ist '${got:-<fehlt>}', Soll '$want'"
      drift=1
    fi
  done <<<"$expected"
done

if [ "$drift" -ne 0 ]; then exit 1; fi
echo "Security-Header wie im Snippet ($# URL(s))"
