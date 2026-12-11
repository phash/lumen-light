#!/usr/bin/env bash
# N6-Plan Task 1: baut den Wegwerf-Spike spikes/n6-catalog (eigener
# Workspace, nicht in make ci) in Release und startet ihn.
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):
#   scripts/n6-spike.sh <insert|query|thumbs|grid> [--runs N]
# Bench-Daten: LUMEN_BENCH_DATA (Standard ~/work/lumen-bench-data), Quelle
# LUMEN_CORPUS_DIR (Standard ../tests-fixtures/raw-samples). Ohne
# inkrementellen Build und ohne Debuginfo (Platte, N3: 60 GB target/).
set -euo pipefail

if [ "$#" -lt 1 ]; then
    echo "Aufruf: scripts/n6-spike.sh <insert|query|thumbs|grid> [--runs N]" >&2
    exit 2
fi
case "$1" in
    insert | query | thumbs | grid) ;;
    *)
        echo "[n6-spike] unbekannter Modus: $1" >&2
        exit 2
        ;;
esac

DESKTOP="$(cd "$(dirname "$0")/.." && pwd)"
cd "$DESKTOP"
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_RELEASE_DEBUG=0
cargo build --release --quiet --manifest-path spikes/n6-catalog/Cargo.toml
exec spikes/n6-catalog/target/release/n6-catalog "$@"
