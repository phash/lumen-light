#!/usr/bin/env bash
# Erzeugt die Erwartungsdatei fuer lumen-raw `tests/read_meta.rs` (`wie_exiftool`)
# mit `exiftool -j -n` ueber jede Korpus-Datei aus tests-fixtures/manifest.json.
# Nur bei einer Korpus-Aenderung neu erzeugen (auf testbox, Korpus vollstaendig).
#
# Aufruf (aus desktop/): scripts/exiftool-meta.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIR="$ROOT/tests-fixtures/raw-samples"
OUT="$ROOT/desktop/crates/lumen-raw/tests/fixtures/exiftool-meta.json"

command -v exiftool >/dev/null || { echo "FEHLER: exiftool fehlt (libimage-exiftool-perl)" >&2; exit 1; }

mapfile -t NAMES < <(python3 -c 'import json,sys; [print(s["filename"]) for s in json.load(open(sys.argv[1]))["samples"]]' "$ROOT/tests-fixtures/manifest.json")
FILES=()
for n in "${NAMES[@]}"; do
    if [[ ! -f "$DIR/$n" ]]; then
        echo "FEHLER: Korpus-Datei fehlt: $DIR/$n" >&2
        exit 1
    fi
    FILES+=("$DIR/$n")
done

VER="$(exiftool -ver)"
exiftool -j -n -FileName -Make -Model -LensModel -Lens -ISO -FNumber -ExposureTime \
    -DateTimeOriginal -ImageWidth -ImageHeight -ImageSize -Orientation -FocalLength "${FILES[@]}" |
    python3 -c '
import json, sys
ver = sys.argv[1]
rows = json.load(sys.stdin)
for r in rows:
    r.pop("SourceFile", None)
rows.sort(key=lambda r: r["FileName"])
json.dump({"exiftool": ver, "files": rows}, sys.stdout, indent=1, sort_keys=True, ensure_ascii=False)
print()
' "$VER" > "$OUT"
echo "exiftool $VER: ${#FILES[@]} Dateien -> $OUT"
