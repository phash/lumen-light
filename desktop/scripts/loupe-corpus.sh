#!/usr/bin/env bash
# Lupen-Daten fuer `LUMEN_DIAG=loupe` (Spec N7 „Leistung“, Plan Task 16
# Schritt 5). Idempotent: vorhandene Dateien bleiben, fehlende entstehen.
#
#   $LUMEN_BENCH_DATA/loupe/   41 NEF-Dateien loupe-NN-<Korpusname>, echte
#                              Kopien auf der lokalen SSD (der Korpus auf der
#                              USB-Platte /srv/tbdata kostet 0,3-1 s Lesezeit
#                              je NEF und macht loupe_live_ms unvergleichbar)
#
# Der Korpus hat nur drei NEF, die LibRaw dekodiert (Z6III lossless, D7100,
# 1 S2; HE/HE* sind kein Ziel): die 41 Dateien wechseln reihum zwischen ihnen.
# 41 = `LOUPE_MIN_FILES` in app/lumen/src/diag.rs (2 x 20 Blaettern vorwaerts
# ohne Umlauf plus Startbild; Test `loupe_korpus_reicht_fuer_alle_schritte`
# prueft COUNT). Vorhandene 20er-Ordner werden ergaenzt.
# Jede Kopie bekommt 8 Byte hinter dem TIFF-Ende angehaengt (Nummer), damit
# jede Datei einen eigenen Inhalts-Hash und damit eigene Vorschaubilder hat
# (A70: Vorschaubild-Schluessel nach dem Hash); LibRaw liest nur ueber
# Offsets im TIFF und ignoriert angehaengte Bytes.
#
# Nie auf tmpfs (Speicherdruck auf testbox): liegt der Ordner auf tmpfs,
# bricht das Skript ab.
#
# Aufruf (aus beliebigem Ordner):
#   scripts/loupe-corpus.sh             anlegen
#   scripts/loupe-corpus.sh --dry-run   nur die Schritte zeigen (Exit 0)
# Umgebung: LUMEN_BENCH_DATA (Standard ~/work/lumen-bench-data),
#           LUMEN_CORPUS_DIR (Standard <repo>/tests-fixtures/raw-samples).
set -euo pipefail

DRY=0
case "${1:-}" in
    "") ;;
    --dry-run) DRY=1 ;;
    *)
        echo "Aufruf: scripts/loupe-corpus.sh [--dry-run]" >&2
        exit 2
        ;;
esac

REPO="$(cd "$(dirname "$0")/../.." && pwd)"
BD="${LUMEN_BENCH_DATA:-$HOME/work/lumen-bench-data}"
CORPUS="${LUMEN_CORPUS_DIR:-$REPO/tests-fixtures/raw-samples}"
FILES=(Nikon_Z6III_lossless.NEF Nikon_D7100.NEF Nikon_1_S2_portrait.NEF)
COUNT=41
DIR="$BD/loupe"

log() { echo "[loupe-corpus] $*"; }

abbruch() {
    if [ "$DRY" = 1 ]; then
        log "WUERDE ABBRECHEN: $*"
        exit 0
    fi
    log "FEHLER: $*" >&2
    exit 1
}

for f in "${FILES[@]}"; do
    [ -f "$CORPUS/$f" ] || abbruch "Korpus-Datei fehlt: $CORPUS/$f (scripts/fetch-test-images.sh)"
done

if [ "$DRY" = 0 ]; then
    mkdir -p "$DIR"
fi
fs="$(stat -f -c %T "$(if [ -d "$DIR" ]; then echo "$DIR"; else dirname "$BD"; fi)")"
[ "$fs" = tmpfs ] && abbruch "$DIR liegt auf tmpfs (Speicherdruck), anderen LUMEN_BENCH_DATA waehlen"

neu=0
for ((i = 0; i < COUNT; i++)); do
    src="${FILES[$((i % ${#FILES[@]}))]}"
    ziel="$DIR/$(printf 'loupe-%02d-%s' "$((i + 1))" "$src")"
    [ -f "$ziel" ] && continue
    if [ "$DRY" = 1 ]; then
        log "WUERDE KOPIEREN: $src -> $ziel"
        continue
    fi
    tmp="$ziel.tmp"
    cp "$CORPUS/$src" "$tmp"
    printf 'LUMN%04d' "$((i + 1))" >>"$tmp"
    mv "$tmp" "$ziel"
    neu=$((neu + 1))
done

if [ "$DRY" = 0 ]; then
    n="$(find "$DIR" -maxdepth 1 -name 'loupe-*.NEF' -type f | wc -l)"
    [ "$n" -eq "$COUNT" ] || abbruch "$DIR: $n statt $COUNT Dateien"
    log "$DIR: $COUNT Dateien ($neu neu), $(du -sh "$DIR" | cut -f1)"
fi
