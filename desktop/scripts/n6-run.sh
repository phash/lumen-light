#!/usr/bin/env bash
# N6-Plan „How tests run“: Exit-Status-treuer Lauf mit langer Ausgabe.
# Volle Ausgabe nach /tmp/n6-<name>.txt, auf der Konsole die letzten 30
# Zeilen; Exit-Status = der des Befehls (pipefail), nie der von tail.
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):
#   scripts/n6-run.sh <name> <befehl> [argumente ...]
set -uo pipefail

if [ "$#" -lt 2 ]; then
    echo "Aufruf: scripts/n6-run.sh <name> <befehl> [argumente ...]" >&2
    exit 2
fi

name="$1"
shift
case "$name" in
    *[!A-Za-z0-9_-]*)
        echo "[n6-run] ungueltiger Name: $name" >&2
        exit 2
        ;;
esac

"$@" 2>&1 | tee "/tmp/n6-$name.txt" | tail -n 30
status="${PIPESTATUS[0]}"
echo "[n6-run] $name: exit $status (Ausgabe /tmp/n6-$name.txt)"
exit "$status"
