#!/usr/bin/env bash
# N6 Task 17: Kamera-Import-Tests mit vollem Dateisystem (`platte_voll`
# darf damit nicht SKIPpen) und Pflicht-Korpus; dazu der Export-Test
# `platte_voll_temp_weg` (Review r1 EB-11).
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):
#   scripts/n6-card-tests.sh
set -euo pipefail

hier="$(cd "$(dirname "$0")" && pwd)"
basis="$("$hier/n6-loopfs.sh" up)"
trap '"$hier/n6-loopfs.sh" down "$basis"' EXIT

LUMEN_TEST_FULL_FS="$basis/mnt" LUMEN_REQUIRE_FIXTURES=1 \
    cargo test --release -p lumen-catalog --test card_import
LUMEN_TEST_FULL_FS="$basis/mnt" LUMEN_REQUIRE_FULL_FS=1 \
    cargo test --release -p lumen-export --test write -- platte_voll_temp_weg
