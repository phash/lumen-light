#!/usr/bin/env bash
# Erzeugt aus packaging/icons/lumen.svg die PNGs (16..512) und lumen.ico.
# Werkzeuge: rsvg-convert (librsvg2-bin) und Python 3 mit Pillow (python3-pil).
set -euo pipefail

DIR="$(cd "$(dirname "$0")/../packaging/icons" && pwd)"

command -v rsvg-convert >/dev/null || { echo "rsvg-convert fehlt (apt install librsvg2-bin)" >&2; exit 1; }
python3 -c 'import PIL' 2>/dev/null || { echo "Pillow fehlt (apt install python3-pil)" >&2; exit 1; }

for n in 16 32 48 64 128 256 512; do
    rsvg-convert -w "$n" -h "$n" "$DIR/lumen.svg" -o "$DIR/lumen-$n.png"
done

# Pillow verkleinert aus dem groessten Bild; deshalb die 256er als Quelle und
# alle Groessen ueber `sizes` (die kleinen Stufen kommen aus der 256er-PNG).
python3 - "$DIR" <<'PY'
import sys
from PIL import Image
d = sys.argv[1]
img = Image.open(f"{d}/lumen-256.png").convert("RGBA")
sizes = [(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
img.save(f"{d}/lumen.ico", format="ICO", sizes=sizes)
PY
echo "Icons in $DIR geschrieben"
