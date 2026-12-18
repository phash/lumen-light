#!/usr/bin/env bash
# N7-Plan Task 1: baut den Wegwerf-Spike spikes/n7-viewwindow (eigener
# Workspace, nicht in make ci) in Release und startet ihn.
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):
#   scripts/n7-measure.sh <prefetch|tile|peak|sharp> <datei>
#   scripts/n7-measure.sh tile ../tests-fixtures/raw-samples/Nikon_Z6III_lossless.NEF
# Zusaetzliche Modi des Spikes:
#   scripts/n7-measure.sh parity ../tests-fixtures/raw-samples/Nikon_D7100.NEF
#   scripts/n7-measure.sh calib ../tests-fixtures/raw-samples
#   scripts/n7-measure.sh noisecheck ../tests-fixtures/raw-samples (SHARP/BLURRY mit Rauschen)
#   scripts/n7-measure.sh jpegcheck ../tests-fixtures/raw-samples (Kantenanteil RAW gegen JPEG Q90)
#   scripts/n7-measure.sh tilecheck ../tests-fixtures/raw-samples/Nikon_D7100.NEF (Kachel = Vollmaske)
#   scripts/n7-measure.sh shot ../tests-fixtures/raw-samples/<datei>
# Pfade gelten relativ zu desktop/. Ergebnis-JSON n7-<modus>.json im
# aktuellen Verzeichnis (desktop/), Bildschirmfotos (shot) unter
# spikes/n7-viewwindow/out/. Ohne inkrementellen Build und ohne Debuginfo
# (Platte). Kalibrierwerte per N7_K_EDGE, N7_SIGMA_FLOOR,
# N7_MIN_EDGE_FRACTION, N7_HEAT_LO, N7_HEAT_HI.
# N7_SPIKE_BIN = fertiges Binary (Reference auf CachyTop: per scp geholt,
# kein Bauen dort).
set -euo pipefail

if [ "$#" -ne 2 ]; then
    echo "Aufruf: scripts/n7-measure.sh <prefetch|tile|peak|sharp|parity|calib|noisecheck|jpegcheck|tilecheck|shot> <datei>" >&2
    exit 2
fi
case "$1" in
    prefetch | tile | peak | sharp | parity | calib | noisecheck | jpegcheck | tilecheck | shot) ;;
    *)
        echo "[n7-measure] unbekannter Modus: $1" >&2
        exit 2
        ;;
esac

DESKTOP="$(cd "$(dirname "$0")/.." && pwd)"
cd "$DESKTOP"
if [ -n "${N7_SPIKE_BIN:-}" ]; then
    exec "$N7_SPIKE_BIN" "$1" "$2"
fi
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_RELEASE_DEBUG=0
cargo build --release --quiet --manifest-path spikes/n7-viewwindow/Cargo.toml
exec spikes/n7-viewwindow/target/release/n7-viewwindow "$1" "$2"
