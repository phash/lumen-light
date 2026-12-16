#!/usr/bin/env bash
# BENCH5 (N4-Plan „How tests run“): 5 Gate-Laeufe von lumen-bench
# (`--gate testbox --runs 5`) auf dem Z6III-NEF, danach je Gate der
# schlechteste und der mittlere Wert der 5 Laeufe; seit N4 Task 10 auch die
# Diagnose-Serien edit_maskpass/heavy_maskpass und mask_passes je Serie.
# Seit N5 Task 8 die Gates detail_p95, denoise_drag_ms, denoise_proxy_ms,
# die Vorpass-Diagnose denoise_pass_*, bearbeitbar mit Rauschschaetzung
# (noise_estimate_proxy_ms) und denoise_passes/detail_passes je Serie.
# Seit N6 Task 21 zusaetzlich G9/G9e/G9b aus /tmp/n6-catalog-bench-*.json.
# Seit N8 Task 10 export_ms, export_web_ms, export_bg_core_p95 und die
# Export-Schritte (Decode, Rauschmodell, Rendern, Verkleinern, Kodieren,
# Schreiben) der Vorgabe Voll.
# Seit N7 Task 16 die Lupen-Gates prefetch_render_ms, zoom_tile_ms,
# zoom_tile_denoise_ms, sharpness_ms, sharpness_overlay_ms und die
# Bericht-Werte prefetch_render_denoise_ms, sharpness_tile_ms, Overlay
# Kanten/Heatmap.
#
# Messregel (Manuel 2026-12-07, G11 = Option 3): vor der Serie Vorbedingung
# „ruhige testbox“ (scripts/ruhige-testbox.sh: kein fremder Slot, PSI cpu
# avg300 < 5 %, bis 30 min warten, sonst UNGUELTIG mit Exit 3, nicht rot).
# Ein roter Einzellauf (Exit != 0) wird sofort einmal wiederholt und zaehlt
# nur rot, wenn auch die Wiederholung rot ist; der erste Lauf bleibt als
# /tmp/n5-bench-rot-<i>.json erhalten, beide Werte stehen in der Ausgabe
# (und gehoeren ins Ledger).
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):  scripts/bench5.sh
# Ergebnisdateien: /tmp/n5-bench-<i>.json (zaehlend) und
# /tmp/n5-bench-rot-<i>.json (wiederholte rote Laeufe), zu Beginn geloescht.
# Ein roter Lauf bricht nicht ab: jeder Exit-Code wird ausgegeben. Exit-Code
# des Skripts: 0 = alle Laeufe gruen (ggf. nach Wiederholung), 1 = mindestens
# ein Lauf auch in der Wiederholung rot (Review r1 EB-8), 3 = UNGUELTIG.
set -u

DESKTOP="$(cd "$(dirname "$0")/.." && pwd)"
cd "$DESKTOP" || exit 2
NEF="../tests-fixtures/raw-samples/Nikon_Z6III_lossless.NEF"
RUNS=5
# shellcheck source=desktop/scripts/ruhige-testbox.sh
. "$DESKTOP/scripts/ruhige-testbox.sh"

rm -f /tmp/n5-bench-*.json

cargo build --release -p lumen-bench || exit 1
ruhige_testbox bench5 || exit $?

lauf() {
    LUMEN_REQUIRE_FIXTURES=1 cargo run --release -p lumen-bench -- \
        --gate testbox --runs 5 --out "$1" "$NEF"
}

rot=0
for i in $(seq 1 "$RUNS"); do
    lauf "/tmp/n5-bench-$i.json"
    rc=$?
    echo "[bench5] Lauf $i: exit $rc"
    if [ "$rc" -ne 0 ]; then
        mv -f "/tmp/n5-bench-$i.json" "/tmp/n5-bench-rot-$i.json" 2>/dev/null
        lauf "/tmp/n5-bench-$i.json"
        rc=$?
        echo "[bench5] Lauf $i Wiederholung: exit $rc ($([ "$rc" -eq 0 ] && echo 'gruen, erster Lauf zaehlt nicht' || echo 'wieder rot, zaehlt rot'))"
        if [ "$rc" -ne 0 ]; then
            rot=$((rot + 1))
        fi
    fi
done

python3 -I - /tmp/n5-bench-[0-9]*.json <<'PY'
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
             "editable_ms", "noise_estimate_proxy_ms",
             "export_ms", "export_web_ms", "export_bg_core_p95",
             "prefetch_render_ms", "prefetch_render_denoise_ms", "zoom_tile_ms",
             "zoom_tile_denoise_ms", "sharpness_ms", "sharpness_tile_ms",
             "sharpness_overlay_ms", "sharpness_overlay_edges_ms",
             "sharpness_overlay_heat_ms"]:
    zeile(gate, [l.get(gate) for l in laeufe])

exporte = [(l.get("export") or {}).get("full") or {} for l in laeufe]
for schritt in ["decode_ms", "noise_ms", "render_ms", "resize_ms", "encode_ms", "write_ms"]:
    zeile(f"export voll {schritt}", [e.get(schritt) for e in exporte])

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

# Wiederholte rote Einzellaeufe (erster Versuch) mit ihren Gate-Werten.
python3 -I - /tmp/n5-bench-rot-*.json <<'PY'
import json
import os
import sys

for pfad in sys.argv[1:]:
    if not os.path.exists(pfad):
        continue
    with open(pfad, encoding="utf-8") as f:
        l = json.load(f)
    g = l.get("gate") or {}
    werte = " ".join(
        f"{k}={l.get(k):.2f}" for k in ["core_p95_ms", "edit_p95_ms", "heavy_p95_ms",
                                       "heavy_drag_p95_ms", "detail_p95_ms", "denoise_drag_ms",
                                       "denoise_proxy_ms", "editable_ms"]
        if isinstance(l.get(k), (int, float))
    )
    print(f"[bench5] wiederholt {os.path.basename(pfad)}: Fehler={g.get('failures')} {werte}")
PY

# N6 Task 21: G9/G9e/G9b (Editor-Frames bei laufendem Hintergrund-Renderer) aus den
# letzten Katalog-Laeufen (`scripts/bench-catalog.sh`), falls vorhanden.
python3 -I - /tmp/n6-catalog-bench-[0-9]*.json <<'PY'
import json
import os
import sys

pfade = [p for p in sys.argv[1:] if os.path.exists(p)]
if not pfade:
    print("[bench5] G9/G9e/G9b: keine /tmp/n6-catalog-bench-*.json (scripts/bench-catalog.sh)")
    sys.exit(0)
for name in ["bg_core_p95", "bg_edit_p95", "bg_frame_latency_p95"]:
    werte = []
    for p in pfade:
        with open(p, encoding="utf-8") as f:
            e = (json.load(f).get("gates") or {}).get(name) or {}
        werte.append(e.get("value"))
    da = [w for w in werte if w is not None]
    roh = " ".join("fehlt" if w is None else f"{w:.2f}" for w in werte)
    if da:
        print(f"[bench5] {name}: schlechtester {max(da):.2f} ms, Mittel {sum(da) / len(da):.2f} ms ({roh})")
    else:
        print(f"[bench5] {name}: fehlt ({roh})")
PY

if [ "$rot" -gt 0 ]; then
    echo "[bench5] ROT: $rot von $RUNS Laeufen auch in der Wiederholung rot"
    exit 1
fi
echo "[bench5] alle $RUNS Laeufe gruen"
exit 0
