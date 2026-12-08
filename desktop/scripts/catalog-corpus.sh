#!/usr/bin/env bash
# Bench-Daten fuer `lumen-bench catalog` (Spec N6 „Messung auf testbox“,
# Plan Task 21). Idempotent: vorhandene Dateien bleiben, fehlende entstehen.
#
#   $LUMEN_BENCH_DATA/src/        12 Korpus-Dateien (11 RAW + gradient.jpg),
#                                 einmal kopiert (Hardlinks gehen nicht ueber
#                                 Dateisysteme, der Korpus liegt auf /srv/tbdata)
#   $LUMEN_BENCH_DATA/tree/       10 000 Hardlinks in 50 Ordnern
#                                 JJJJ/JJJJ-MM-TT/ (200 je Ordner); die ersten
#                                 5 000 = tree/2024 (G1, G5), alle = G1b/G2/G4
#   $LUMEN_BENCH_DATA/quick/      1 000 Hardlinks in quick/2024/ (G5 --quick)
#   $LUMEN_BENCH_DATA/card/DCIM/100NIKON/
#                                 80 echte Kopien der ~25-MB-Datei (2 GB, G6)
#   $LUMEN_BENCH_DATA/target/     Ziel des Kamera-Imports (bleibt leer)
#
# Nie auf tmpfs (Speicherdruck auf testbox, Exit 137): liegt der Ordner auf
# tmpfs, bricht das Skript ab.
#
# Aufruf (aus beliebigem Ordner):
#   scripts/catalog-corpus.sh             anlegen
#   scripts/catalog-corpus.sh --dry-run   nur die Schritte zeigen (Exit 0)
# Umgebung: LUMEN_BENCH_DATA (Standard ~/work/lumen-bench-data),
#           LUMEN_CORPUS_DIR (Standard <repo>/tests-fixtures/raw-samples).
set -euo pipefail

DRY=0
case "${1:-}" in
    "") ;;
    --dry-run) DRY=1 ;;
    *)
        echo "Aufruf: scripts/catalog-corpus.sh [--dry-run]" >&2
        exit 2
        ;;
esac

REPO="$(cd "$(dirname "$0")/../.." && pwd)"
BD="${LUMEN_BENCH_DATA:-$HOME/work/lumen-bench-data}"
CORPUS="${LUMEN_CORPUS_DIR:-$REPO/tests-fixtures/raw-samples}"
JPEG="$REPO/tests-fixtures/test-samples/gradient.jpg"
CARD_FILE="Sony_A7M3.ARW"
FILES=(
    Canon_EOS_600D.CR2 Canon_EOS_R.CR3 Fujifilm_X-Pro1.RAF Nikon_1_S2_portrait.NEF
    Nikon_D7100.NEF Nikon_Z6III_HE.NEF Nikon_Z6III_HEstar.NEF Nikon_Z6III_lossless.NEF
    Olympus_E-M5.ORF Panasonic_DC-G9.RW2 Sony_A7M3.ARW
)
TREE_FILES=10000
PER_FOLDER=200
QUICK_FILES=1000
CARD_COPIES=80

log() { echo "[catalog-corpus] $*"; }

abbruch() {
    if [ "$DRY" = 1 ]; then
        log "WUERDE ABBRECHEN: $*"
        exit 0
    fi
    log "FEHLER: $*" >&2
    exit 1
}

# Dateisystem des naechsten existierenden Vorfahren.
fs_typ() {
    local p="$1"
    while [ ! -e "$p" ]; do
        p="$(dirname "$p")"
    done
    stat -f -c %T "$p"
}

log "Bench-Daten: $BD"
log "Korpus: $CORPUS"
typ="$(fs_typ "$BD")"
log "Dateisystem: $typ"
if [ "$typ" = tmpfs ]; then
    abbruch "$BD liegt auf tmpfs (nie tmpfs, Spec A67)"
fi

# Quellnamen in Reihenfolge: 11 RAW + gradient.jpg.
NAMES=("${FILES[@]}" gradient.jpg)
src_ok() {
    local n
    for n in "${NAMES[@]}"; do
        [ -s "$BD/src/$n" ] || return 1
    done
}

if src_ok; then
    log "src/: 12 Dateien vorhanden"
else
    log "src/: kopiere ${#FILES[@]} Korpus-Dateien aus $CORPUS und $JPEG"
    for n in "${FILES[@]}"; do
        [ -s "$CORPUS/$n" ] || abbruch "$CORPUS/$n fehlt (Korpus nicht gemountet?)"
    done
    [ -s "$JPEG" ] || abbruch "$JPEG fehlt"
    if [ "$DRY" = 0 ]; then
        mkdir -p "$BD/src"
        for n in "${FILES[@]}"; do
            [ -s "$BD/src/$n" ] || cp "$CORPUS/$n" "$BD/src/$n"
        done
        [ -s "$BD/src/gradient.jpg" ] || cp "$JPEG" "$BD/src/gradient.jpg"
    fi
fi

# Hardlink i (1-basiert) unter $1: Ordner (i-1)/200, Jahr 2024 fuer die
# ersten 25 Ordner, Datum JJJJ-01-TT, Quelle zyklisch ueber die 12 Dateien.
links() {
    local ziel="$1" anzahl="$2" i k jahr tag src ext ordner
    for ((i = 1; i <= anzahl; i++)); do
        k=$(((i - 1) / PER_FOLDER))
        if [ "$k" -lt 25 ]; then jahr=2024; else jahr=2025; fi
        tag=$((k % 25 + 1))
        src="${NAMES[$(((i - 1) % ${#NAMES[@]}))]}"
        ext="${src##*.}"
        ordner="$ziel/$jahr/$(printf '%s-01-%02d' "$jahr" "$tag")"
        [ -d "$ordner" ] || mkdir -p "$ordner"
        [ -e "$ordner/$(printf 'DSC_%05d' "$i").$ext" ] ||
            ln "$BD/src/$src" "$ordner/$(printf 'DSC_%05d' "$i").$ext"
    done
}

zaehle() {
    if [ -d "$1" ]; then
        find "$1" -type f | wc -l
    else
        echo 0
    fi
}

for satz in "tree $TREE_FILES" "quick $QUICK_FILES"; do
    read -r name anzahl <<<"$satz"
    da="$(zaehle "$BD/$name")"
    if [ "$da" = "$anzahl" ]; then
        log "$name/: $anzahl Hardlinks vorhanden"
    else
        log "$name/: lege $anzahl Hardlinks in $((anzahl / PER_FOLDER)) Ordnern an (vorhanden: $da)"
        [ "$DRY" = 1 ] || links "$BD/$name" "$anzahl"
    fi
done

karte="$BD/card/DCIM/100NIKON"
groesse_soll=0
if [ -s "$BD/src/$CARD_FILE" ]; then
    groesse_soll="$(stat -c %s "$BD/src/$CARD_FILE")"
fi
fehlend=0
for ((i = 1; i <= CARD_COPIES; i++)); do
    f="$karte/$(printf 'DSC_%04d' "$i").ARW"
    if [ ! -f "$f" ] || [ "$(stat -c %s "$f")" != "$groesse_soll" ]; then
        fehlend=$((fehlend + 1))
    fi
done
if [ "$fehlend" = 0 ]; then
    log "card/DCIM/100NIKON/: $CARD_COPIES Kopien vorhanden"
else
    log "card/DCIM/100NIKON/: kopiere $fehlend von $CARD_COPIES Kopien von src/$CARD_FILE"
    if [ "$DRY" = 0 ]; then
        mkdir -p "$karte"
        for ((i = 1; i <= CARD_COPIES; i++)); do
            f="$karte/$(printf 'DSC_%04d' "$i").ARW"
            if [ ! -f "$f" ] || [ "$(stat -c %s "$f")" != "$groesse_soll" ]; then
                cp "$BD/src/$CARD_FILE" "$f"
            fi
        done
    fi
fi

log "target/: Ziel des Kamera-Imports ($BD/target)"
[ "$DRY" = 1 ] || mkdir -p "$BD/target"
if [ "$DRY" = 1 ]; then
    log "Trockenlauf: nichts angelegt"
else
    log "fertig: $(du -sh "$BD" | cut -f1) in $BD"
fi
