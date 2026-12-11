#!/usr/bin/env bash
# N6 Task 17: Kamera-Import-Tests mit vollem Dateisystem (`platte_voll`
# darf damit nicht SKIPpen) und Pflicht-Korpus.
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):
#   scripts/n6-card-tests.sh
set -euo pipefail

hier="$(cd "$(dirname "$0")" && pwd)"
"$hier/n6-loopfs.sh" up
trap '"$hier/n6-loopfs.sh" down' EXIT

LUMEN_TEST_FULL_FS=/tmp/n6-loop/mnt LUMEN_REQUIRE_FIXTURES=1 \
    cargo test --release -p lumen-catalog --test card_import
