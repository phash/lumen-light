#!/usr/bin/env bash
# Tests fuer den F4-Schutz in scripts/fetch-test-images.sh (Korpus auf testbox nur unter /srv/tbdata).
#   bash scripts/tests/test-fetch-test-images.sh
# Laeuft ohne Netz: das Manifest der Test-Kopie ist leer, es geht nur um die Zielpruefung.
# LUMEN_FETCH_HOSTNAME und LUMEN_TBDATA ersetzen hostname bzw. /srv/tbdata.
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
SCRIPT="$HERE/../fetch-test-images.sh"
T="$(mktemp -d)"
SHM=""
# shellcheck disable=SC2317  # per trap aufgerufen
cleanup() {
    rm -rf "$T"
    if [ -n "$SHM" ]; then rm -rf "$SHM"; fi
}
trap cleanup EXIT
FAIL=0

# Frische Repo-Kopie mit leerem Manifest.
repo() {
    local r="$T/$1"
    mkdir -p "$r/scripts" "$r/tests-fixtures"
    cp "$SCRIPT" "$r/scripts/fetch-test-images.sh"
    echo '{"samples": []}' >"$r/tests-fixtures/manifest.json"
    echo "$r"
}
indent() { while IFS= read -r line; do printf '     %s\n' "$line"; done <<<"$1"; }
# run <name> <exit 0|fail> <muster in der Ausgabe oder ""> -- env...
run() {
    local name="$1" want="$2" pat="$3" r="$4"
    shift 4
    local out rc
    out="$(env "$@" bash "$r/scripts/fetch-test-images.sh" 2>&1)"
    rc=$?
    if [ "$want" = ok ] && [ $rc -ne 0 ]; then
        echo "FAIL $name: Exit $rc, erwartet 0"; indent "$out"; FAIL=1; return
    fi
    if [ "$want" = fail ] && [ $rc -eq 0 ]; then
        echo "FAIL $name: Exit 0, erwartet Fehler"; indent "$out"; FAIL=1; return
    fi
    if [ -n "$pat" ] && ! grep -q -- "$pat" <<<"$out"; then
        echo "FAIL $name: Ausgabe ohne [$pat]"; indent "$out"; FAIL=1; return
    fi
    echo "ok   $name"
}

# Nicht gemountetes Daten-Wurzelverzeichnis (ein normales Temp-Verzeichnis ist kein Mountpoint).
NOMOUNT="$T/tbdata"
mkdir -p "$NOMOUNT/archive/work/korpus"

# 1. Ausserhalb von testbox: einfaches Verzeichnis bleibt erlaubt.
r="$(repo a)"
run "anderer_rechner_einfaches_verzeichnis" ok "" "$r" LUMEN_FETCH_HOSTNAME=cachytop LUMEN_TBDATA="$NOMOUNT"
if [ ! -d "$r/tests-fixtures/raw-samples" ] || [ -L "$r/tests-fixtures/raw-samples" ]; then
    echo "FAIL anderer_rechner: raw-samples kein Verzeichnis"; FAIL=1
fi

# 2. testbox, raw-samples fehlt, kein LUMEN_CORPUS_DIR -> Fehler statt Download auf die Systemplatte.
r="$(repo b)"
run "testbox_ohne_korpusziel_bricht_ab" fail "LUMEN_CORPUS_DIR" "$r" LUMEN_FETCH_HOSTNAME=testbox LUMEN_TBDATA="$NOMOUNT"
if [ -e "$r/tests-fixtures/raw-samples" ]; then
    echo "FAIL testbox_ohne_korpusziel: raw-samples wurde angelegt"; FAIL=1
fi

# 3. testbox, raw-samples ist ein einfaches Verzeichnis (tb-ci-Fall) -> Fehler.
r="$(repo c)"
mkdir -p "$r/tests-fixtures/raw-samples"
run "testbox_einfaches_verzeichnis_bricht_ab" fail "Systemplatte" "$r" LUMEN_FETCH_HOSTNAME=testbox LUMEN_TBDATA="$NOMOUNT"

# 4. testbox, einfaches Verzeichnis auch mit LUMEN_CORPUS_DIR -> Fehler (nicht still daneben laden).
r="$(repo d)"
mkdir -p "$r/tests-fixtures/raw-samples"
run "testbox_einfaches_verzeichnis_mit_korpus_dir_bricht_ab" fail "Systemplatte" "$r" \
    LUMEN_FETCH_HOSTNAME=testbox LUMEN_TBDATA="$NOMOUNT" LUMEN_CORPUS_DIR="$NOMOUNT/archive/work/korpus"

# 5. testbox, LUMEN_CORPUS_DIR ausserhalb von tbdata -> Fehler.
r="$(repo e)"
mkdir -p "$T/woanders"
run "testbox_korpus_dir_ausserhalb_bricht_ab" fail "nicht unter" "$r" \
    LUMEN_FETCH_HOSTNAME=testbox LUMEN_TBDATA="$NOMOUNT" LUMEN_CORPUS_DIR="$T/woanders"

# 6. testbox, LUMEN_CORPUS_DIR unter tbdata, Platte nicht gemountet -> Fehler, kein Symlink.
r="$(repo f)"
run "testbox_platte_fehlt_bricht_ab" fail "nicht gemountet" "$r" \
    LUMEN_FETCH_HOSTNAME=testbox LUMEN_TBDATA="$NOMOUNT" LUMEN_CORPUS_DIR="$NOMOUNT/archive/work/korpus"
if [ -e "$r/tests-fixtures/raw-samples" ] || [ -L "$r/tests-fixtures/raw-samples" ]; then
    echo "FAIL testbox_platte_fehlt: raw-samples wurde angelegt"; FAIL=1
fi

# 7. Symlink auf ein Ziel unter tbdata bei fehlender Platte -> Fehler (auch ohne testbox-Namen).
r="$(repo g)"
ln -s "$NOMOUNT/archive/work/korpus" "$r/tests-fixtures/raw-samples"
run "symlink_platte_fehlt_bricht_ab" fail "nicht gemountet" "$r" LUMEN_FETCH_HOSTNAME=cachytop LUMEN_TBDATA="$NOMOUNT"

# 8./9. Positivfaelle brauchen einen echten Mountpoint: /dev/shm (tmpfs), sonst SKIP.
if mountpoint -q /dev/shm && [ -w /dev/shm ]; then
    SHM="$(mktemp -d /dev/shm/lumen-fetch-test.XXXXXX)"
    # mktemp-Verzeichnis selbst ist kein Mountpoint -> LUMEN_TBDATA=/dev/shm, Korpus darunter.
    KORPUS="$SHM/korpus"
    r="$(repo h)"
    run "testbox_korpus_dir_legt_symlink_an" ok "" "$r" \
        LUMEN_FETCH_HOSTNAME=testbox LUMEN_TBDATA=/dev/shm LUMEN_CORPUS_DIR="$KORPUS"
    if [ "$(readlink "$r/tests-fixtures/raw-samples")" != "$KORPUS" ] || [ ! -d "$KORPUS" ]; then
        echo "FAIL testbox_korpus_dir_legt_symlink_an: Symlink/Ziel fehlt"; FAIL=1
    fi
    # Zweiter Lauf (Symlink existiert, zeigt aufs selbe Ziel) bleibt gruen.
    run "testbox_korpus_dir_zweiter_lauf" ok "" "$r" \
        LUMEN_FETCH_HOSTNAME=testbox LUMEN_TBDATA=/dev/shm LUMEN_CORPUS_DIR="$KORPUS"
    # Symlink auf ein anderes Ziel als LUMEN_CORPUS_DIR -> Fehler.
    mkdir -p "$SHM/anders"
    run "testbox_symlink_anderes_ziel_bricht_ab" fail "zeigt auf" "$r" \
        LUMEN_FETCH_HOSTNAME=testbox LUMEN_TBDATA=/dev/shm LUMEN_CORPUS_DIR="$SHM/anders"
    # Handangelegter Symlink unter tbdata ohne LUMEN_CORPUS_DIR (~/work-Checkout) bleibt erlaubt.
    r="$(repo i)"
    ln -s "$KORPUS" "$r/tests-fixtures/raw-samples"
    run "testbox_symlink_ohne_korpus_dir" ok "" "$r" LUMEN_FETCH_HOSTNAME=testbox LUMEN_TBDATA=/dev/shm
else
    echo "SKIP Positivfaelle (/dev/shm kein beschreibbarer Mountpoint)"
fi

if [ $FAIL -eq 0 ]; then echo "alle Faelle ok"; fi
exit $FAIL
