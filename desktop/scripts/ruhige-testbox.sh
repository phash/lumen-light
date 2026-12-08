#!/usr/bin/env bash
# Vorbedingung „ruhige testbox“ fuer Messserien (Manuel 2026-12-07, G11 =
# Option 3; gilt fuer scripts/bench5.sh und scripts/bench-catalog.sh):
# vor dem Start einer Serie
#   - belegt kein anderer tb-run-Slot die testbox (der eigene Slot `TB_SLOT`
#     zaehlt nicht) und
#   - ist der CPU-Druck PSI `some avg300` < 5 %.
# Ist die testbox nicht ruhig, wird alle 30 s erneut geprueft, hoechstens
# 30 min; danach ist die Serie UNGUELTIG (nicht rot): Exit 3.
#
# Nutzung: `source scripts/ruhige-testbox.sh; ruhige_testbox <tag> || exit $?`
# oder direkt `scripts/ruhige-testbox.sh <tag>` (Exit 0 ruhig, 3 ungueltig).
# Umgebung (nur fuer Tests der Skripte): LUMEN_QUIET_MAX_WAIT_S (1800),
# LUMEN_QUIET_POLL_S (30), LUMEN_QUIET_PSI_MAX (5), TB_RUN_DIR (/run/testbox),
# LUMEN_QUIET_PSI_FILE (/proc/pressure/cpu).

# Belegte fremde Slots, eine Zeile je Slot („<n>: <label>“).
fremde_slots() {
    local dir="${TB_RUN_DIR:-/run/testbox}/slots" lock n
    [ -d "$dir" ] || return 0
    for lock in "$dir"/*.lock; do
        [ -e "$lock" ] || continue
        n="$(basename "$lock" .lock)"
        [ "$n" = "${TB_SLOT:-}" ] && continue
        if ! flock -n "$lock" true 2>/dev/null && [ -f "$dir/$n.info" ]; then
            echo "$n: $(sed -n 's/^label=//p' "$dir/$n.info" | head -1)"
        fi
    done
}

# PSI cpu `some avg300` in Prozent (leer, wenn nicht lesbar).
psi_avg300() {
    awk '/^some/ { for (i = 2; i <= NF; i++) if ($i ~ /^avg300=/) { sub("avg300=", "", $i); print $i } }' \
        "${LUMEN_QUIET_PSI_FILE:-/proc/pressure/cpu}" 2>/dev/null
}

ruhige_testbox() {
    local tag="${1:-messung}"
    local max="${LUMEN_QUIET_MAX_WAIT_S:-1800}" poll="${LUMEN_QUIET_POLL_S:-30}"
    local grenze="${LUMEN_QUIET_PSI_MAX:-5}"
    local start now belegt psi
    start="$(date +%s)"
    while :; do
        belegt="$(fremde_slots)"
        psi="$(psi_avg300)"
        if [ -z "$belegt" ] && [ -n "$psi" ] &&
            awk -v p="$psi" -v g="$grenze" 'BEGIN { exit !(p < g) }'; then
            echo "[$tag] testbox ruhig: keine fremden Slots, PSI cpu avg300 ${psi} % (< ${grenze} %)"
            return 0
        fi
        now="$(date +%s)"
        if [ $((now - start)) -ge "$max" ]; then
            echo "[$tag] UNGUELTIG: testbox nach ${max} s nicht ruhig (PSI cpu avg300 ${psi:-unlesbar} %, fremde Slots: ${belegt:-keine}); Serie nicht gestartet, zaehlt nicht als rot"
            return 3
        fi
        echo "[$tag] warte auf ruhige testbox (PSI cpu avg300 ${psi:-unlesbar} %, fremde Slots: $(echo "${belegt:-keine}" | tr '\n' ';'))"
        sleep "$poll"
    done
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
    set -u
    ruhige_testbox "${1:-messung}"
    exit $?
fi
