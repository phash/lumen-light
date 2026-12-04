#!/usr/bin/env bash
# N5-Plan Task 1: baut den Wegwerf-Spike spikes/n5-denoise (eigener
# Workspace, nicht in make ci) in Release und startet ihn.
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):
#   scripts/n5-spike.sh <perf|quality|raw|factors|cmp|sigma-raw> [argumente ...]
#   scripts/n5-spike.sh perf ../tests-fixtures/raw-samples/Nikon_Z6III_lossless.NEF
#   scripts/n5-spike.sh quality --baseline | --sigma | --levels | --grid --xy <dB>
#   scripts/n5-spike.sh raw --iso <dateien ...> | raw <datei> <ordner>
#   scripts/n5-spike.sh sigma-raw <dateien ...>   (Runde 2: Schwachtextur-sigma)
# Pfade gelten relativ zu desktop/. Ohne inkrementellen Build und ohne
# Debuginfo (Platte, N3: 60 GB target/).
set -euo pipefail

if [ "$#" -lt 1 ]; then
    echo "Aufruf: scripts/n5-spike.sh <perf|quality|raw|factors|cmp|sigma-raw> [argumente ...]" >&2
    exit 2
fi
case "$1" in
    perf | quality | raw | factors | cmp | sigma-raw) ;;
    *)
        echo "[n5-spike] unbekannter Modus: $1" >&2
        exit 2
        ;;
esac

DESKTOP="$(cd "$(dirname "$0")/.." && pwd)"
cd "$DESKTOP"
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_RELEASE_DEBUG=0
cargo build --release --quiet --manifest-path spikes/n5-denoise/Cargo.toml
exec spikes/n5-denoise/target/release/n5-denoise "$@"
