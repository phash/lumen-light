#!/usr/bin/env bash
# A/B-Messung (N5 Task 3b): mehrere fertig gebaute lumen-bench-Binaries
# abwechselnd in derselben Sitzung (`--gate testbox --runs 5`), damit
# Takt-/Waermelage und Hintergrundlast beide Staende gleich treffen.
# Danach je Binary core_p95/edit_p95/heavy_p95/heavy_drag_p95 (schlechtester,
# Mittel, Einzelwerte) und die Zahl der Laeufe mit core_p95 > 7,5 ms.
# Stderr-Zeilen `[dump] ...` (nur in Mess-Builds) landen in
# /tmp/n5-ab-<name>-<i>.log.
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):
#   scripts/bench-ab.sh <runden> <name>=<binary> [<name>=<binary> ...]
# Ergebnisdateien: /tmp/n5-ab-<name>-<i>.json (werden zu Beginn geloescht).
set -u

if [ "$#" -lt 2 ]; then
    echo "Aufruf: scripts/bench-ab.sh <runden> <name>=<binary> ..." >&2
    exit 2
fi

DESKTOP="$(cd "$(dirname "$0")/.." && pwd)"
cd "$DESKTOP" || exit 2
NEF="../tests-fixtures/raw-samples/Nikon_Z6III_lossless.NEF"
runden="$1"
shift

rm -f /tmp/n5-ab-*.json /tmp/n5-ab-*.log

for i in $(seq 1 "$runden"); do
    for paar in "$@"; do
        name="${paar%%=*}"
        bin="${paar#*=}"
        LUMEN_REQUIRE_FIXTURES=1 "$bin" --gate testbox --runs 5 \
            --out "/tmp/n5-ab-$name-$i.json" "$NEF" 2>"/tmp/n5-ab-$name-$i.log"
        echo "[bench-ab] Runde $i $name: exit $?"
    done
done

namen=()
for paar in "$@"; do
    namen+=("${paar%%=*}")
done

python3 -I - "${namen[@]}" <<'PY'
import glob
import json
import sys

for name in sys.argv[1:]:
    pfade = sorted(glob.glob(f"/tmp/n5-ab-{name}-*.json"),
                   key=lambda p: int(p.rsplit("-", 1)[1].split(".")[0]))
    laeufe = []
    for pfad in pfade:
        with open(pfad, encoding="utf-8") as f:
            laeufe.append(json.load(f))
    for gate in ["core_p95_ms", "edit_p95_ms", "heavy_p95_ms", "heavy_drag_p95_ms"]:
        werte = [l.get(gate) for l in laeufe if l.get(gate) is not None]
        if not werte:
            print(f"[bench-ab] {name} {gate}: fehlt")
            continue
        roh = " ".join(f"{w:.2f}" for w in werte)
        print(f"[bench-ab] {name} {gate}: n {len(werte)}, schlechtester {max(werte):.2f}, "
              f"Mittel {sum(werte) / len(werte):.3f} ({roh})")
    core = [l.get("core_p95_ms") for l in laeufe if l.get("core_p95_ms") is not None]
    hoch = sum(1 for w in core if w > 7.5)
    print(f"[bench-ab] {name} core_p95 > 7,5 ms: {hoch} von {len(core)}")
    bestanden = [str((l.get("gate") or {}).get("passed")) for l in laeufe]
    print(f"[bench-ab] {name} bestanden: {' '.join(bestanden)}")
PY
