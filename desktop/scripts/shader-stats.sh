#!/usr/bin/env bash
# STATS (N4-Plan „How tests run“): Befehlszahl, SIMD-Breiten und
# Spills/Fills des Develop-Fragment-Shaders (`fs_main`) auf Intel (anv),
# Variante `mask-effect`: des Masken-Passes (`fs_mask`, N4 Task 10),
# Variante `detail-cache`: des Detail-Cache-Passes (`fs_detail`, N5 Task 3),
# Variante `denoise`: der fuenf Entrauschen-Pipelines (`fs_h1`, `fs_h`, `fs_v1`,
# `fs_v`, `fs_compose`, N5 Task 6).
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):
#   scripts/shader-stats.sh <variante> [<variante> ...]
# Je Variante ein eigener Testprozess (`tests/shader_stats.rs`, ignoriert),
# der genau eine Pipeline baut; ohne Shader-Cache, damit Mesa neu
# uebersetzt und mit INTEL_DEBUG=fs die Statistik ausgibt. Varianten laufen
# nacheinander in der angegebenen Reihenfolge.
set -euo pipefail

if [ "$#" -lt 1 ]; then
    echo "Aufruf: scripts/shader-stats.sh <variante> [<variante> ...]" >&2
    exit 2
fi

DESKTOP="$(cd "$(dirname "$0")/.." && pwd)"
cd "$DESKTOP"
LOG="$(mktemp)"
trap 'rm -f "$LOG"' EXIT

for variante in "$@"; do
    if ! MESA_SHADER_CACHE_DISABLE=true INTEL_DEBUG=fs LUMEN_SHADER_VARIANT="$variante" \
        cargo test --release -p lumen-gpu --test shader_stats -- --ignored --test-threads=1 \
        >"$LOG" 2>&1; then
        tail -40 "$LOG" >&2
        echo "[stats] $variante: Test fehlgeschlagen" >&2
        exit 1
    fi
    echo "[stats] Variante $variante:"
    if ! grep -E 'SIMD(8|16|32) shader:' "$LOG"; then
        echo "[stats] $variante: keine INTEL_DEBUG=fs-Ausgabe (kein Intel-Treiber?)" >&2
        exit 1
    fi
done
