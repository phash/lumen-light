#!/usr/bin/env bash
# Katalog-Gates G1-G10 (Spec N6 „Messung auf testbox“, Plan Task 21): 5 Laeufe
# von `lumen-bench catalog --gate testbox` (voller Umfang, G5 mit 5 000
# Bildern), danach je Gate der schlechteste und der mittlere Wert (wie
# bench5.sh). Vorher `scripts/catalog-corpus.sh`.
#
# Messregel (Manuel 2026-12-07, G11 = Option 3, gilt fuer alle
# bench-catalog-Serien): vor der Serie Vorbedingung „ruhige testbox“
# (scripts/ruhige-testbox.sh: kein fremder Slot, PSI cpu avg300 < 5 %, bis
# 30 min warten, sonst UNGUELTIG mit Exit 3, nicht rot). Ein roter
# Einzellauf wird sofort einmal wiederholt und zaehlt nur rot, wenn auch die
# Wiederholung rot ist; der erste Lauf bleibt als
# /tmp/n6-catalog-bench-rot-<i>.json erhalten, beide Werte stehen in der
# Ausgabe (und gehoeren ins Ledger).
#
# Aufruf (auf testbox ueber tb-run, aus desktop/):
#   scripts/bench-catalog.sh [profil]        Profil Standard testbox
# Ergebnisdateien: /tmp/n6-catalog-bench-<i>.json (zaehlend) und
# /tmp/n6-catalog-bench-rot-<i>.json, zu Beginn geloescht.
# `$LUMEN_BENCH_DATA/target/` wird nach jedem Lauf und beim Abbruch geleert.
# Ein roter Lauf bricht nicht ab: jeder Exit-Code wird ausgegeben. Exit-Code
# des Skripts: 0 = alle Laeufe gruen (ggf. nach Wiederholung), 1 = mindestens
# ein Lauf auch in der Wiederholung rot (Review r1 EB-8), 3 = UNGUELTIG.
set -u

DESKTOP="$(cd "$(dirname "$0")/.." && pwd)"
cd "$DESKTOP" || exit 2
PROFIL="${1:-testbox}"
RUNS=5
BD="${LUMEN_BENCH_DATA:-$HOME/work/lumen-bench-data}"
# shellcheck source=desktop/scripts/ruhige-testbox.sh
. "$DESKTOP/scripts/ruhige-testbox.sh"

leeren() {
    if [ -d "$BD/target" ]; then
        find "$BD/target" -mindepth 1 -delete
    fi
}
trap leeren EXIT
# Abbruch beendet das Skript (ein Trap ohne exit liesse die Schleife
# weiterlaufen: so lief nach `kill` eine Wiederholung parallel zu bench5.sh).
trap 'exit 143' TERM
trap 'exit 130' INT

rm -f /tmp/n6-catalog-bench-*.json
cargo build --release -p lumen -p lumen-bench || exit 1
ruhige_testbox bench-catalog || exit $?

lauf() {
    cargo run --release -p lumen-bench -- catalog --gate "$PROFIL" --out "$1"
}

rot=0
for i in $(seq 1 "$RUNS"); do
    lauf "/tmp/n6-catalog-bench-$i.json"
    rc=$?
    echo "[bench-catalog] Lauf $i: exit $rc"
    leeren
    if [ "$rc" -ne 0 ]; then
        mv -f "/tmp/n6-catalog-bench-$i.json" "/tmp/n6-catalog-bench-rot-$i.json" 2>/dev/null
        lauf "/tmp/n6-catalog-bench-$i.json"
        rc=$?
        echo "[bench-catalog] Lauf $i Wiederholung: exit $rc ($([ "$rc" -eq 0 ] && echo 'gruen, erster Lauf zaehlt nicht' || echo 'wieder rot, zaehlt rot'))"
        leeren
        if [ "$rc" -ne 0 ]; then
            rot=$((rot + 1))
        fi
    fi
done

python3 -I - /tmp/n6-catalog-bench-[0-9]*.json <<'PY'
import json
import sys

laeufe = []
for pfad in sys.argv[1:]:
    with open(pfad, encoding="utf-8") as f:
        laeufe.append(json.load(f))
print(f"[bench-catalog] {len(laeufe)} Ergebnisdateien")
if not laeufe:
    sys.exit(0)

namen = list((laeufe[0].get("gates") or {}).keys())
for name in namen:
    eintraege = [(l.get("gates") or {}).get(name) or {} for l in laeufe]
    werte = [e.get("value") for e in eintraege]
    da = [w for w in werte if w is not None]
    roh = " ".join("fehlt" if w is None else f"{w:.2f}" for w in werte)
    e0 = eintraege[0]
    # G6 auf testbox nur Bericht (Manuel 2026-12-08, G6 Runde 4 = A).
    bericht = bool(e0.get("report_only"))
    art = "Bericht" if bericht else ("hart" if e0.get("hard") else "Warnung")
    if not da:
        print(f"[bench-catalog] {name} ({art}, Grenze {e0.get('limit')}): fehlt ({roh})")
        continue
    # Untergrenzen (G6): dort ist der kleinste Wert der schlechteste.
    schlecht = min(da) if e0.get("at_least") else max(da)
    ok = all(e.get("ok") or e.get("skipped") for e in eintraege)
    urteil = "nur Bericht" if bericht else ("gruen" if ok else "ROT")
    print(
        f"[bench-catalog] {name} ({art}, Grenze {e0.get('limit')}): schlechtester {schlecht:.2f}, "
        f"Mittel {sum(da) / len(da):.2f} ({roh}) {urteil}"
    )
# G9-Diagnose (gleicher Lauf): Saetze ohne Hintergrund, mit 60-Hz-Takt,
# Grundsatz unter Last.
def g9(l, *pfad):
    v = ((l.get("per_run") or [{}])[0].get("details") or {}).get("g9") or {}
    for k in pfad:
        v = (v or {}).get(k) if isinstance(v, dict) else None
    return v


for pfad in [("edit_alone_core_p95",), ("edit_alone_paced_core_p95",),
             ("base_alone_core_p95",), ("base_alone_paced_core_p95",),
             ("base_under_load", "core_p95"), ("edit_under_load_paced", "core_p95"),
             ("edit_under_load_paced", "wall_p95")]:
    werte = [g9(l, *pfad) for l in laeufe]
    da = [w for w in werte if w is not None]
    roh = " ".join("fehlt" if w is None else f"{w:.2f}" for w in werte)
    if da:
        print(f"[bench-catalog] G9-Diagnose {'.'.join(pfad)}: schlechtester {max(da):.2f}, "
              f"Mittel {sum(da) / len(da):.2f} ({roh})")
# G9-Last je Serie (Review Task 21): gerenderte und abgelehnte Auftraege des
# Hintergrund-Renderers, Dauer; zeigt, wie viel Last „unter Last“ war.
for i, l in enumerate(laeufe, 1):
    for serie in ("edit_under_load", "base_under_load", "edit_under_load_paced"):
        s = g9(l, serie) or {}
        print(
            f"[bench-catalog] G9-Last Lauf {i} {serie}: gerendert {s.get('jobs_rendered')} "
            f"(Kanten {s.get('job_edges')}), abgelehnt {s.get('jobs_rejected')}, "
            f"{s.get('seconds')} s, {s.get('frames')} Frames"
        )
# G3/G3b-Einordnung (Review Task 21): Messwerte und Vorlauf-Kacheln.
for i, l in enumerate(laeufe, 1):
    d = (l.get("per_run") or [{}])[0].get("details") or {}
    grid = d.get("app_grid") or {}
    cold = d.get("app_cold") or {}
    print(
        f"[bench-catalog] G3/G3b Lauf {i}: G3 {cold.get('samples_visible')} Kacheln gemessen, "
        f"{cold.get('prefetched_visible')} schon mit Textur sichtbar; G3b {grid.get('samples_cached')} "
        f"Anforderungen, {grid.get('prefetched_visible')} Kacheln schon mit Textur sichtbar"
    )
# G6 absolut und Vergleichskopien je Lauf (testbox: nur Bericht, Manuel
# 2026-12-08).
for i, l in enumerate(laeufe, 1):
    d = ((l.get("per_run") or [{}])[0].get("details") or {}).get("g6") or {}
    print(
        f"[bench-catalog] G6 Lauf {i}: Lumen {d.get('card_copy_mb_s')} MB/s, Vergleich davor "
        f"{d.get('baseline_before_mb_s')} / danach {d.get('baseline_after_mb_s')} MB/s, "
        f"Anteil {d.get('card_copy_pct_of_baseline')} %"
    )
for i, l in enumerate(laeufe, 1):
    print(
        f"[bench-catalog] Lauf {i}: bestanden={l.get('passed')} Fehler={l.get('failures')} "
        f"Warnungen={l.get('warnings')} Berichte={l.get('reports')} "
        f"Messfehler={l.get('measurement_errors')}"
    )
PY

# Wiederholte rote Einzellaeufe (erster Versuch) mit ihren Gate-Werten.
python3 -I - /tmp/n6-catalog-bench-rot-*.json <<'PY'
import json
import os
import sys

for pfad in sys.argv[1:]:
    if not os.path.exists(pfad):
        continue
    with open(pfad, encoding="utf-8") as f:
        l = json.load(f)
    werte = " ".join(
        f"{k}={(e or {}).get('value')}" for k, e in (l.get("gates") or {}).items()
    )
    print(f"[bench-catalog] wiederholt {os.path.basename(pfad)}: Fehler={l.get('failures')} {werte}")
PY

if [ "$rot" -gt 0 ]; then
    echo "[bench-catalog] ROT: $rot von $RUNS Laeufen auch in der Wiederholung rot"
    exit 1
fi
echo "[bench-catalog] alle $RUNS Laeufe gruen"
exit 0
