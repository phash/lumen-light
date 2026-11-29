#!/usr/bin/env bash
# Laedt den kuratierten RAW-Test-Korpus aus tests-fixtures/manifest.json
# nach tests-fixtures/raw-samples/. Die Files sind NICHT im Repo (zu gross).
#
# Aufruf:
#   bash scripts/fetch-test-images.sh
#
# Idempotent: vorhandene Dateien werden uebersprungen, wenn der sha256 passt.
# Jeder Eintrag im Manifest MUSS einen sha256 haben (LibRaw parst diese
# Dateien in CI -> Integritaet vor Verwendung pruefen). Download landet erst
# in einer Temp-Datei und wird nur bei passendem Hash an Ort und Stelle bewegt.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MANIFEST="$ROOT/tests-fixtures/manifest.json"
TARGET="$ROOT/tests-fixtures/raw-samples"

if [[ ! -f "$MANIFEST" ]]; then
    echo "FEHLER: Manifest nicht gefunden: $MANIFEST" >&2
    exit 1
fi
# Entscheidung F4: Auf testbox liegt der Korpus auf der USB-Platte (/srv/tbdata,
# `nofail` gemountet), nie auf der Systemplatte. Fehlt die Platte, bricht das
# Skript ab statt still auf die Systemplatte zu laden.
#   LUMEN_CORPUS_DIR  Korpus-Verzeichnis; raw-samples wird zum Symlink darauf
#                     (ci.sh setzt es auf testbox, tb-ci-Checkouts haben sonst
#                     nach `git clean -x` ein frisches raw-samples).
#   LUMEN_TBDATA      Wurzel der Datenplatte (Default /srv/tbdata, fuer Tests).
#   LUMEN_FETCH_HOSTNAME  ersetzt `hostname` (fuer Tests).
TBDATA="$(readlink -m "${LUMEN_TBDATA:-/srv/tbdata}")"
HOST="${LUMEN_FETCH_HOSTNAME:-$(hostname)}"
under_tbdata() { [[ "$1" == "$TBDATA"/* ]]; }
require_mounted() {
    if ! mountpoint -q "$TBDATA"; then
        echo "FEHLER: $TBDATA nicht gemountet (Korpus-Ziel $1)" >&2
        exit 1
    fi
}

if [[ -n "${LUMEN_CORPUS_DIR:-}" ]]; then
    CORPUS="$(readlink -m "$LUMEN_CORPUS_DIR")"
    if [[ "$HOST" == testbox ]] && ! under_tbdata "$CORPUS"; then
        echo "FEHLER: LUMEN_CORPUS_DIR=$CORPUS liegt nicht unter $TBDATA (Entscheidung F4)" >&2
        exit 1
    fi
    if [[ -L "$TARGET" ]]; then
        if [[ "$(readlink -m "$TARGET")" != "$CORPUS" ]]; then
            echo "FEHLER: $TARGET zeigt auf $(readlink -m "$TARGET"), erwartet LUMEN_CORPUS_DIR=$CORPUS" >&2
            exit 1
        fi
    elif [[ -e "$TARGET" ]]; then
        echo "FEHLER: $TARGET ist ein Verzeichnis auf der Systemplatte, erwartet Symlink auf $CORPUS." >&2
        echo "        Inhalt nach $CORPUS verschieben und $TARGET entfernen." >&2
        exit 1
    fi
    under_tbdata "$CORPUS" && require_mounted "$CORPUS"
    mkdir -p "$CORPUS"
    [[ -L "$TARGET" ]] || ln -s "$CORPUS" "$TARGET"
fi

if [[ -L "$TARGET" ]]; then
    REAL="$(readlink -m "$TARGET")"
    under_tbdata "$REAL" && require_mounted "$REAL"
    if [[ ! -d "$REAL" ]]; then
        echo "FEHLER: Korpus-Ziel $REAL fehlt ($TARGET ist ein toter Symlink)" >&2
        exit 1
    fi
    if [[ "$HOST" == testbox ]] && ! under_tbdata "$REAL"; then
        echo "FEHLER: $TARGET zeigt auf $REAL, nicht unter $TBDATA (Entscheidung F4)" >&2
        exit 1
    fi
elif [[ "$HOST" == testbox ]]; then
    if [[ -e "$TARGET" ]]; then
        echo "FEHLER: $TARGET ist ein Verzeichnis auf der Systemplatte (testbox, Entscheidung F4)." >&2
    else
        echo "FEHLER: kein Korpus-Ziel auf testbox (Entscheidung F4)." >&2
    fi
    echo "        LUMEN_CORPUS_DIR=$TBDATA/archive/work/lumen-raw-samples setzen (ci.sh tut das)" >&2
    echo "        oder $TARGET als Symlink dorthin anlegen." >&2
    exit 1
fi
mkdir -p "$TARGET"

# Pfade per argv, nicht in den Python-Quelltext interpoliert.
python3 -I - "$MANIFEST" "$TARGET" <<'PY'
import hashlib, json, os, re, sys, tempfile, urllib.request

manifest_path, target = sys.argv[1], sys.argv[2]

with open(manifest_path) as f:
    manifest = json.load(f)


def sha256_of(path):
    h = hashlib.sha256()
    with open(path, 'rb') as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()


failed = []
for s in manifest['samples']:
    name = s['filename']
    want = str(s.get('sha256', '')).lower()
    if not re.fullmatch(r'[0-9a-f]{64}', want):
        print(f'  FAIL {name}: sha256 fehlt/ungueltig im Manifest')
        failed.append(name)
        continue
    if os.path.basename(name) != name:
        print(f'  FAIL {name}: ungueltiger Dateiname')
        failed.append(name)
        continue
    out = os.path.join(target, name)
    if os.path.exists(out):
        if sha256_of(out) == want:
            print(f'  OK  {name} (sha256 ok)')
            continue
        print(f'  re-download {name} (sha256 passt nicht)')
    print(f'  v   {name} ({s["approxSizeMb"]} MB)')
    fd, tmp = tempfile.mkstemp(dir=target, prefix='.dl-', suffix='.part')
    os.close(fd)
    try:
        with urllib.request.urlopen(s['url'], timeout=120) as r, open(tmp, 'wb') as fh:
            while True:
                chunk = r.read(1024 * 1024)
                if not chunk:
                    break
                fh.write(chunk)
        got = sha256_of(tmp)
        if got != want:
            raise ValueError(f'sha256 stimmt nicht (erwartet {want}, erhalten {got})')
        os.replace(tmp, out)
        print(f'  OK  {name} ({os.path.getsize(out)//1024//1024} MB, sha256 ok)')
    except Exception as e:
        print(f'  FAIL {name}: {e}')
        failed.append(name)
        if os.path.exists(tmp):
            os.unlink(tmp)

if failed:
    print(f'\nFEHLGESCHLAGEN: {failed}', file=sys.stderr)
    sys.exit(2)
print('\nAlle Samples in', target)
PY
