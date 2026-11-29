#!/usr/bin/env bash
# Cross-Build fuer Windows (x86_64-pc-windows-msvc) per cargo-xwin und
# Zusammenstellen von desktop/.win-test/share/ fuer `tb-win run`.
#
# Voraussetzungen (testbox): cargo-xwin, clang-cl/lld-link/llvm-lib
# (Pakete clang-21 lld-21 llvm-21), `rustup target add x86_64-pc-windows-msvc`.
# cargo-xwin laedt beim ersten Lauf MSVC-CRT + Windows-SDK (Lizenz wird
# damit akzeptiert) nach ~/.cache/cargo-xwin.
#
# Aufruf (aus beliebigem Verzeichnis):  desktop/scripts/build-windows.sh
# Danach:  tb-win run lumen <repo>/desktop/.win-test --until install-result.txt --timeout 30
#
# share/repo/ spiegelt die Repo-Wurzel (LUMEN_REPO_ROOT in install.bat): Korpus
# (alle Manifest-Dateien, sonst schlagen die Tests mit LUMEN_REQUIRE_FIXTURES=1
# fehl), Goldens, lumen-core-Beilagen und die insta-Snapshots von lumen-gpu.
set -euo pipefail

TARGET=x86_64-pc-windows-msvc
DESKTOP="$(cd "$(dirname "$0")/.." && pwd)"
REPO="$(cd "$DESKTOP/.." && pwd)"
SHARE="$DESKTOP/.win-test/share"

# clang-cl & Co. liegen bei Ubuntu nur unter /usr/lib/llvm-<n>/bin.
for d in /usr/lib/llvm-21/bin /usr/lib/llvm-20/bin /usr/lib/llvm-19/bin; do
    if [ -x "$d/clang-cl" ]; then
        export PATH="$d:$PATH"
        break
    fi
done
command -v clang-cl >/dev/null || { echo "clang-cl fehlt" >&2; exit 1; }
command -v cargo-xwin >/dev/null || { echo "cargo-xwin fehlt" >&2; exit 1; }

cd "$DESKTOP"

# OpenMP ist Standard (LUMEN_OPENMP=1, Ruling 10); LUMEN_OPENMP=0 baut ohne.
# Mit OpenMP braucht es LUMEN_LIBOMP_DIR = Ordner mit der LLVM-libomp.lib
# (z. B. conda-forge llvm-openmp: Library/lib); libomp.dll liegt daneben in
# ../bin und wird mit ausgeliefert. build.rs liest beide Variablen selbst.
export LUMEN_OPENMP="${LUMEN_OPENMP:-1}"
if [ "$LUMEN_OPENMP" != 0 ]; then
    [ -f "${LUMEN_LIBOMP_DIR:-}/libomp.lib" ] || { echo "LUMEN_LIBOMP_DIR/libomp.lib fehlt (oder LUMEN_OPENMP=0)" >&2; exit 1; }
    [ -f "$LUMEN_LIBOMP_DIR/../bin/libomp.dll" ] || { echo "libomp.dll neben LUMEN_LIBOMP_DIR fehlt" >&2; exit 1; }
    export LUMEN_LIBOMP_DIR
fi

echo "== lumen-bench (release)"
cargo xwin build --release --target "$TARGET" -p lumen-bench

echo "== Testbinaries lumen-raw + lumen-gpu + lumen-core"
# Erst in eine Datei, damit ein Build-Fehler das Skript abbricht (set -e).
JSON="$(mktemp)"
trap 'rm -f "$JSON"' EXIT
cargo xwin test --no-run --target "$TARGET" -p lumen-raw -p lumen-gpu -p lumen-core \
    --message-format=json >"$JSON"
mapfile -t TEST_EXES < <(
    python3 -c '
import json, sys
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") == "compiler-artifact" and m.get("profile", {}).get("test") and m.get("executable"):
        crate = m["manifest_path"].replace("\\", "/").split("/")[-2]
        print(crate + "_" + m["target"]["name"] + "\t" + m["executable"])
' <"$JSON"
)
[ "${#TEST_EXES[@]}" -gt 0 ] || { echo "keine Testbinaries gefunden" >&2; exit 1; }

echo "== share/ zusammenstellen"
# Nur generierte Inhalte loeschen, .gitignore bleibt.
rm -rf "$SHARE/bin" "$SHARE/repo" "$SHARE/install-result.txt" "$SHARE/results"
mkdir -p "$SHARE/bin" "$SHARE/repo/tests-fixtures/raw-samples" "$SHARE/repo/tests-fixtures/test-samples" \
    "$SHARE/repo/desktop/crates/lumen-core/tests" "$SHARE/repo/desktop/crates/lumen-gpu/tests"

cp "target/$TARGET/release/lumen-bench.exe" "$SHARE/bin/"
# libomp.dll liegt in bin/ neben lumen-bench.exe und jedem test_*.exe
# (Windows sucht DLLs zuerst im Ordner des Programms).
if [ "$LUMEN_OPENMP" != 0 ]; then
    cp "$LUMEN_LIBOMP_DIR/../bin/libomp.dll" "$SHARE/bin/"
fi
for line in "${TEST_EXES[@]}"; do
    # Eindeutiger Name je Crate + Testziel (errors.rs gibt es zweimal).
    name="${line%%$'\t'*}"
    exe="${line#*$'\t'}"
    cp "$exe" "$SHARE/bin/test_${name}.exe"
done

FIX="$REPO/tests-fixtures"
cp "$FIX/manifest.json" "$SHARE/repo/tests-fixtures/"
cp -r "$FIX/goldens" "$SHARE/repo/tests-fixtures/"
# Erwartete Golden-Ordner fuer install.bat: fehlt einer in der VM, ist das ein
# Fehler (nicht nur eine Zeile im Listing).
find "$FIX/goldens" -mindepth 1 -maxdepth 1 -type d -printf '%f\n' | sort \
    >"$SHARE/repo/tests-fixtures/goldens.expected"
[ -s "$SHARE/repo/tests-fixtures/goldens.expected" ] || { echo "keine Golden-Ordner" >&2; exit 1; }
cp "$FIX/test-samples/gradient.jpg" "$SHARE/repo/tests-fixtures/test-samples/"
# Ganzer Korpus laut Manifest (inkl. Nikon_Z6III_lossless/HE/HEstar): die
# Korpus-Tests pruefen exakte Anzahlen. Fehlt eine Datei, bricht der Build ab,
# statt dass Windows still SKIPpt.
mapfile -t SAMPLES < <(python3 -c '
import json, sys
for s in json.load(open(sys.argv[1]))["samples"]:
    print(s["filename"])
' "$FIX/manifest.json")
[ "${#SAMPLES[@]}" -gt 0 ] || { echo "Manifest ohne Eintraege" >&2; exit 1; }
for f in "${SAMPLES[@]}"; do
    [ -f "$FIX/raw-samples/$f" ] || { echo "FEHLER: Fixture $f fehlt (scripts/fetch-test-images.sh)" >&2; exit 1; }
    cp -L "$FIX/raw-samples/$f" "$SHARE/repo/tests-fixtures/raw-samples/"
done
# lumen-core liest seine Beilagen zur Laufzeit ueber repo_root()
# (tests/common/mod.rs); edit-groups.json und lensfun/profiles.json sind per
# include_str! eingebettet und muessen nicht mit.
cp -r crates/lumen-core/tests/fixtures "$SHARE/repo/desktop/crates/lumen-core/tests/"
# insta sucht Snapshots unter INSTA_WORKSPACE_ROOT (= repo\desktop) + file!().
cp -r crates/lumen-gpu/tests/snapshots "$SHARE/repo/desktop/crates/lumen-gpu/tests/"

# Inkrementelle Build-Reste klein halten (testbox-Platte ist geteilt).
rm -rf "target/$TARGET"/*/incremental

ls -l "$SHARE/bin"
du -sh "$SHARE"
