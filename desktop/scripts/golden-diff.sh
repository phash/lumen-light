#!/usr/bin/env bash
# Vergleicht zwei Golden-Tabellen (Ausgabe von `cargo test -p lumen-gpu
# --test goldens -- --nocapture`) Zeile fuer Zeile (N4 Task 10).
#
# Aufruf: scripts/golden-diff.sh <alt.txt> <neu.txt>
# Am besten die Ausgabe von `--test goldens` allein; sonst zaehlt je
# (Fixture, Set) die erste Tabellenzeile.
# Je Zeile (Fixture, Set): max |d| alt -> neu und mittl. dE2000 alt -> neu.
# Exit 1, wenn eine Zeile fehlt oder dazukommt oder max |d| um mehr als
# 1/255 von der alten Tabelle abweicht. Am Ende die groesste Aenderung von
# max |d| und mittl. dE2000.
set -euo pipefail

if [ "$#" -ne 2 ]; then
    echo "Aufruf: scripts/golden-diff.sh <alt.txt> <neu.txt>" >&2
    exit 2
fi

python3 -I - "$1" "$2" <<'PY'
import sys


def tabelle(pfad):
    zeilen = {}
    with open(pfad, encoding="utf-8") as f:
        for z in f:
            teile = [t.strip() for t in z.strip().split("|")]
            # | Fixture | Set | max | Pixel > 2 | mittl. dE | max dE | [FAIL]
            if len(teile) < 8 or not teile[3].isdigit():
                continue
            # Erste Tabelle gewinnt: in einer Gesamtausgabe drucken spaetere
            # Tests (proxy_parity) Zeilen mit denselben Namen.
            zeilen.setdefault((teile[1], teile[2]), (int(teile[3]), float(teile[5]), float(teile[6])))
    return zeilen


alt, neu = tabelle(sys.argv[1]), tabelle(sys.argv[2])
fehler = 0
for k in sorted(set(alt) - set(neu)):
    print(f"[golden-diff] FEHLT in neu: {k[0]} {k[1]}")
    fehler += 1
for k in sorted(set(neu) - set(alt)):
    print(f"[golden-diff] NEU: {k[0]} {k[1]}")
    fehler += 1
max_dd = 0
max_dde = 0.0
for k in sorted(set(alt) & set(neu)):
    (ma, da, xa), (mn, dn, xn) = alt[k], neu[k]
    dd = mn - ma
    dde = dn - da
    max_dd = max(max_dd, abs(dd))
    max_dde = max(max_dde, abs(dde))
    marke = ""
    if abs(dd) > 1:
        marke = " FAIL"
        fehler += 1
    if dd != 0 or abs(dde) >= 0.00005 or marke:
        print(
            f"[golden-diff] {k[0]} {k[1]}: max {ma} -> {mn}, "
            f"mittl. dE {da:.4f} -> {dn:.4f} ({dde:+.4f}), max dE {xa:.3f} -> {xn:.3f}{marke}"
        )
print(
    f"[golden-diff] {len(set(alt) & set(neu))} Zeilen verglichen, "
    f"groesste Aenderung max |d| {max_dd}/255, mittl. dE {max_dde:.4f}, Fehler {fehler}"
)
sys.exit(1 if fehler else 0)
PY
