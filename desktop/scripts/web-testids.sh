#!/usr/bin/env bash
# Web-Test-IDs der Bibliothek (Spec N6 „Barrierefreiheit“): sammelt alle
# `data-testid`- und `testId`-Literale und -Vorlagen aus frontend/src/library
# und frontend/src/pages/Library.tsx in
# desktop/app/lumen/tests/fixtures/web-testids.txt (eine Zeile je ID, Vorlagen
# mit `${…}` unveraendert, sortiert). `tests/ui_ids.rs` prueft die Liste
# „Übernommen aus dem Web“ der Spec dagegen.
#   web-testids.sh          Liste neu schreiben
#   web-testids.sh --check  nur vergleichen (diff, Exit 1 bei Drift; ci.sh)
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
out="$root/desktop/app/lumen/tests/fixtures/web-testids.txt"

gen() {
    (
        cd "$root"
        grep -ohE '(data-testid|testId)=("[^"]*"|\{`[^`]*`\}|\{"[^"]*"\})' \
            frontend/src/library/*.ts frontend/src/library/*.tsx \
            frontend/src/pages/Library.tsx |
            sed -E 's/^(data-testid|testId)=//; s/^\{(.*)\}$/\1/; s/^[`"]//; s/[`"]$//' |
            LC_ALL=C sort -u
    )
}

case "${1:-}" in
--check)
    if ! diff -u "$out" <(gen); then
        echo "web-testids.sh: $out veraltet, neu schreiben mit desktop/scripts/web-testids.sh" >&2
        exit 1
    fi
    ;;
"")
    gen >"$out"
    ;;
*)
    echo "Aufruf: $0 [--check]" >&2
    exit 2
    ;;
esac
