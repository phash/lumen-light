#!/usr/bin/env bash
# BENCH5 (N4-Plan „How tests run“): 5 Gate-Laeufe von lumen-bench
# (`--gate testbox --runs 5`) auf dem Z6III-NEF, danach je Gate der
# schlechteste und der mittlere Wert der 5 Laeufe; seit N4 Task 10 auch die
# Diagnose-Serien edit_maskpass/heavy_maskpass und mask_passes je Serie.
# Seit N5 Task 8 die Gates detail_p95, denoise_drag_ms, denoise_proxy_ms,
# die Vorpass-Diagnose denoise_pass_*, bearbeitbar mit Rauschschaetzung
# (noise_estimate_proxy_ms) und denoise_passes/detail_passes je Serie.
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):  scripts/bench5.sh
# Ergebnisdateien: /tmp/n5-bench-<i>.json (werden zu Beginn geloescht).
# Ein roter Lauf bricht nicht ab: jeder Exit-Code wird ausgegeben.
set -u

DESKTOP="$(cd "$(dirname "$0")/.." && pwd)"
cd "$DESKTOP" || exit 2
NEF="../tests-fixtures/raw-samples/Nikon_Z6III_lossless.NEF"
RUNS=5

rm -f /tmp/n5-bench-*.json

for i in $(seq 1 "$RUNS"); do
    LUMEN_REQUIRE_FIXTURES=1 cargo run --release -p lumen-bench -- \
        --gate testbox --runs 5 --out "/tmp/n5-bench-$i.json" "$NEF"
    echo "[bench5] Lauf $i: exit $?"
done

python3 -I - /tmp/n5-bench-*.json <<'PY'
import json
import sys

laeufe = []
for pfad in sys.argv[1:]:
    with open(pfad, encoding="utf-8") as f:
        laeufe.append(json.load(f))
print(f"[bench5] {len(laeufe)} Ergebnisdateien")


def zeile(name, werte):
    da = [w for w in werte if w is not None]
    roh = " ".join("fehlt" if w is None else f"{w:.2f}" for w in werte)
    if not da:
        print(f"[bench5] {name}: fehlt in allen Laeufen ({roh})")
        return
    fehlt = len(werte) - len(da)
    zusatz = f", {fehlt}x fehlt" if fehlt else ""
    print(
        f"[bench5] {name}: schlechtester {max(da):.2f} ms, "
        f"Mittel {sum(da) / len(da):.2f} ms ({roh}{zusatz})"
    )


for gate in ["core_p95_ms", "edit_p95_ms", "heavy_p95_ms", "heavy_drag_p95_ms",
             "detail_p95_ms", "denoise_drag_ms", "denoise_proxy_ms", "drag_p95_ms",
             "edit_maskpass_p95_ms", "heavy_maskpass_p95_ms",
             "denoise_pass_proxy_ms", "denoise_pass_drag_ms",
             "editable_ms", "noise_estimate_proxy_ms"]:
    zeile(gate, [l.get(gate) for l in laeufe])

frames = [l.get("frame") or {} for l in laeufe]
zeile("core gpu_wall_ms_p50", [f.get("gpu_wall_ms_p50") for f in frames])
zeile("drag gpu_wall_ms_p50", [f.get("drag_wall_ms_p50") for f in frames])
for serie in ["edit", "heavy", "heavy_drag", "edit_maskpass", "heavy_maskpass",
              "detail", "denoise_proxy", "denoise_drag"]:
    bloecke = [f.get(serie) or {} for f in frames]
    zeile(f"{serie} gpu_wall_ms_p50", [b.get("wall_ms_p50") for b in bloecke])
    for zaehler in ["mask_passes", "denoise_passes", "detail_passes"]:
        paesse = " ".join(str(b.get(zaehler, "fehlt")) for b in bloecke)
        print(f"[bench5] {serie} {zaehler}: {paesse}")
    varianten = sorted({str(b.get("variant")) for b in bloecke})
    fehler = sorted({b["error"] for b in bloecke if b.get("error")})
    print(f"[bench5] {serie} Variante: {', '.join(varianten)}" + (f"; Grund: {'; '.join(fehler)}" if fehler else ""))
for i, l in enumerate(laeufe, 1):
    g = l.get("gate") or {}
    print(f"[bench5] Lauf {i}: bestanden={g.get('passed')} Fehler={g.get('failures')}")
PY
