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
# fehl), Goldens, lumen-core-Beilagen, die insta-Snapshots von lumen-gpu, das
# Begleitdatei-Schema und die insta-Snapshots von lumen-sidecar und die App-Quellen (strings_only.rs).
# N3 (Task 21): zusaetzlich lumen.exe (Selbsttest) samt Schriftlizenz und die
# Testbinaries von lumen-sidecar und der App; windows-skips.expected listet
# die SKIP-Zeilen, die unter Windows erwartet sind (Ruling 17).
# N8 (Task 10): Testbinaries von lumen-export (alle Pflicht), export_tiles,
# export_worker, export_ui; der Selbsttest exportiert zusaetzlich (Schritt export).
# N6 (Task 22): Testbinaries von lumen-catalog (alle Pflicht), Katalog-
# Snapshots, gradient.png, die N6-Spec (ui_ids.rs liest die Web-ID-Liste)
# und app/lumen/tests/fixtures; lumen.exe laeuft zusaetzlich mit
# --selftest-catalog (selftest.ps1 -Catalog).
# N7 (Task 17): Testbinaries fuer Lupe, Vergleich, Presets und Batch sind Pflicht;
# der Katalog-Selbsttest prueft loupe_tile_hash, presets_default und batch_applied.
# N9 (Task 15): Testbinaries von lumen-net (alle Pflicht ausser e2e_stack, der braucht den
# echten Stack und laeuft nur ueber desktop/scripts/n9-e2e.sh) und die Marketplace-Tests der App.
# N11 (Task 14): Testbinaries fuer Lumen-Ordner, Verschieben, Onboarding und Schaerfe-Lauf sind Pflicht.
# Kein Test fasst den echten Schluesselbund an (Attrappe FakeSlot); unter Windows wird der
# Credential-Manager-Pfad (keyring windows-native) nur gebaut.
set -euo pipefail

TARGET=x86_64-pc-windows-msvc
DESKTOP="$(cd "$(dirname "$0")/.." && pwd)"
REPO="$(cd "$DESKTOP/.." && pwd)"
SHARE="$DESKTOP/.win-test/share"

# Toolchain- und libomp-Pruefung, CFG-Pruefung: gemeinsam mit release-windows.sh.
# shellcheck source=release-common.sh disable=SC1091
source "$DESKTOP/scripts/release-common.sh"
win_toolchain || exit 1
win_check_crlf "$DESKTOP/.win-test/oem/install.bat" || exit 1

cd "$DESKTOP"

# OpenMP ist Standard (LUMEN_OPENMP=1, Ruling 10); LUMEN_OPENMP=0 baut ohne.
# Mit OpenMP braucht es LUMEN_LIBOMP_DIR = Ordner mit der LLVM-libomp.lib
# (z. B. conda-forge llvm-openmp: Library/lib); libomp.dll liegt daneben in
# ../bin und wird mit ausgeliefert. build.rs liest beide Variablen selbst.
export LUMEN_OPENMP="${LUMEN_OPENMP:-1}"
if [ "$LUMEN_OPENMP" != 0 ]; then
    win_libomp_check || exit 1
fi

echo "== lumen-bench + lumen (release)"
cargo xwin build --release --target "$TARGET" -p lumen-bench -p lumen

# Control Flow Guard (rustflags in desktop/.cargo/config.toml) muss im Binary stehen.
win_check_cfg "target/$TARGET/release/lumen.exe" || exit 1

echo "== Testbinaries lumen-raw + lumen-gpu + lumen-core + lumen-sidecar + lumen-catalog + lumen-export + lumen-net + lumen"
# Erst in eine Datei, damit ein Build-Fehler das Skript abbricht (set -e).
JSON="$(mktemp)"
trap 'rm -f "$JSON"' EXIT
cargo xwin test --no-run --target "$TARGET" -p lumen-raw -p lumen-gpu -p lumen-core \
    -p lumen-sidecar -p lumen-catalog -p lumen-export -p lumen-net -p lumen --message-format=json >"$JSON"
mapfile -t TEST_EXES < <(
    python3 -c '
import json, sys
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") == "compiler-artifact" and m.get("profile", {}).get("test") and m.get("executable"):
        # Das Testbinary von main.rs (lumen) hat keine Tests (0 Tests = FAILED).
        if m["target"]["kind"] == ["bin"]:
            continue
        crate = m["manifest_path"].replace("\\", "/").split("/")[-2]
        # N9: nur gegen den echten Stack (n9-e2e.sh), unter Windows 0 ausgefuehrte Tests.
        if crate == "lumen-net" and m["target"]["name"] == "e2e_stack":
            continue
        print(crate + "_" + m["target"]["name"] + "\t" + m["executable"])
' <"$JSON"
)
[ "${#TEST_EXES[@]}" -gt 0 ] || { echo "keine Testbinaries gefunden" >&2; exit 1; }
# Pflicht-Testbinaries (N4: Varianten, Maskenstufe, Masken-Koeffizienten,
# Masken-Wirkungstextur, Goldens, Selbsttest-Prozess; N5: Regler 0 bitgleich,
# Detail-Cache, Entrauschen, Entrauschen-Qualitaet/-Paritaet/-Sicht): fehlt eines,
# wuerde Windows es still nicht pruefen.
PFLICHT_TESTS=(lumen-gpu_variants lumen-gpu_masks_stage lumen-gpu_mask_coeffs lumen-gpu_mask_effect
    lumen-gpu_goldens lumen_selftest_run
    lumen-gpu_regler_null lumen-gpu_detail_cache lumen-gpu_denoise lumen-gpu_denoise_quality
    lumen-gpu_denoise_parity lumen-gpu_denoise_sicht
    lumen-raw_meta_registry lumen-raw_read_meta_rss lumen-raw_head lumen-raw_read_meta lumen-raw_hash
    lumen-gpu_sched lumen-gpu_thumb_render lumen_cli lumen_library_catalog lumen_library_card
    lumen-catalog_lumen_catalog
    lumen-gpu_export_tiles lumen_export_worker lumen_export_ui lumen-export_lumen_export
    lumen-core_keys_library lumen-core_loupe lumen-core_compare lumen-core_presets lumen-core_batch
    lumen-core_default_presets lumen-core_editor_defaults lumen-core_editor_presets lumen-core_view_window
    lumen-gpu_zoom_tile lumen-gpu_sharpness lumen-gpu_sharpness_overlay
    lumen-catalog_presets lumen-catalog_batch lumen-catalog_edits
    lumen_loupe lumen_loupe_prefetch lumen_loupe_zoom lumen_loupe_sharpness lumen_compare
    lumen_preset_dialog lumen_preset_yaml lumen_batch_apply lumen_suggestion lumen_editor_loupe_1to1
    lumen_marketplace_ui lumen_marketplace_account lumen_marketplace_publish
    # N11: Schaerfe-Urteil, Lumen-Ordner (Aufloesung, Start ohne Ordner, Verschieben),
    # Onboarding-Seite Lumen-Ordner, Schaerfe-Lauf und -Filter in der Bibliothek.
    # lumen-catalog_lumen_dir und lumen-catalog_sharpness kommen ueber die Schleife unten.
    lumen-gpu_sharpness_verdict lumen-sidecar_app_dirs
    lumen_storage_move lumen_sharp_batch lumen_library_sharpness lumen_library_start lumen_onboarding)
# N7: batch_vectors.json (lumen-catalog) ist per include_str! eingebettet, keine Kopie.
# N6: jede Testdatei von lumen-catalog ist Pflicht (Volumes, Kartenerkennung,
# Watcher, XMP und Kamera-Import laufen unter Windows anders als unter Linux).
for f in crates/lumen-catalog/tests/*.rs; do
    PFLICHT_TESTS+=("lumen-catalog_$(basename "$f" .rs)")
done
# N8: jede Testdatei von lumen-export ist Pflicht (Schreiben ohne Ersetzen,
# Kollisionen und Rechte laufen unter Windows anders).
for f in crates/lumen-export/tests/*.rs; do
    PFLICHT_TESTS+=("lumen-export_$(basename "$f" .rs)")
done
# N9: jede Testdatei von lumen-net ausser e2e_stack ist Pflicht (Loopback-Empfaenger,
# Zeitlimits und Browser-Start laufen unter Windows anders), dazu die Unit-Tests der Crate.
PFLICHT_TESTS+=(lumen-net_lumen_net)
for f in crates/lumen-net/tests/*.rs; do
    [ "$(basename "$f" .rs)" = e2e_stack ] && continue
    PFLICHT_TESTS+=("lumen-net_$(basename "$f" .rs)")
done
for t in "${PFLICHT_TESTS[@]}"; do
    da=0
    for line in "${TEST_EXES[@]}"; do
        if [ "${line%%$'\t'*}" = "$t" ]; then da=1; fi
    done
    [ "$da" = 1 ] || { echo "Testbinary $t fehlt" >&2; exit 1; }
done

echo "== share/ zusammenstellen"
# Nur generierte Inhalte loeschen, .gitignore bleibt.
rm -rf "${SHARE:?}/bin" "${SHARE:?}/repo" "${SHARE:?}/install-result.txt" "${SHARE:?}/progress.log" "${SHARE:?}/results"
mkdir -p "$SHARE/bin" "$SHARE/repo/tests-fixtures/raw-samples" "$SHARE/repo/tests-fixtures/test-samples" \
    "$SHARE/repo/desktop/crates/lumen-core/tests" "$SHARE/repo/desktop/crates/lumen-gpu/tests" \
    "$SHARE/repo/desktop/app/lumen" "$SHARE/repo/schemas"

cp "target/$TARGET/release/lumen-bench.exe" "$SHARE/bin/"
cp "target/$TARGET/release/lumen.exe" "$SHARE/bin/"
# Schriften sind eingebettet; ihre Lizenz (SIL OFL 1.1) liegt neben lumen.exe.
cp app/lumen/assets/fonts/OFL.txt "$SHARE/bin/OFL-Noto.txt"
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
# Jede Golden-PNG einzeln (Pfad relativ zu goldens/, Windows-Trenner fuer install.bat).
(cd "$FIX/goldens" && find . -mindepth 2 -maxdepth 2 -name '*.png' -printf '%P\n' | sort | tr / '\\') \
    >"$SHARE/repo/tests-fixtures/goldens-png.expected"
[ -s "$SHARE/repo/tests-fixtures/goldens-png.expected" ] || { echo "keine Golden-PNGs" >&2; exit 1; }
# N5: Hohe-ISO-Sicht-Golden (Desktop-Referenz, Ruling 11). denoise_sicht SKIPt
# auf WARP, die PNGs liegen trotzdem bei (gleicher Repo-Spiegel wie testbox).
[ -d "$FIX/goldens-desktop" ] || { echo "goldens-desktop fehlt" >&2; exit 1; }
cp -r "$FIX/goldens-desktop" "$SHARE/repo/tests-fixtures/"
cp "$FIX/test-samples/gradient.jpg" "$FIX/test-samples/gradient.png" "$SHARE/repo/tests-fixtures/test-samples/"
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
# (tests/common/mod.rs); edit-groups.json und lensfun-profiles.json sind per
# include_str! eingebettet und muessen nicht mit.
cp -r crates/lumen-core/tests/fixtures "$SHARE/repo/desktop/crates/lumen-core/tests/"
# insta sucht Snapshots unter INSTA_WORKSPACE_ROOT (= repo\desktop) + file!().
cp -r crates/lumen-gpu/tests/snapshots "$SHARE/repo/desktop/crates/lumen-gpu/tests/"
# N5: regler_null.rs liest die N4-Referenz-Hashes ueber repo_root() (auf WARP
# gezaehlter SKIP, die Datei muss trotzdem lesbar sein).
cp -r crates/lumen-gpu/tests/fixtures "$SHARE/repo/desktop/crates/lumen-gpu/tests/"
mkdir -p "$SHARE/repo/desktop/crates/lumen-sidecar/tests"
cp -r crates/lumen-sidecar/tests/snapshots "$SHARE/repo/desktop/crates/lumen-sidecar/tests/"
# N6: insta-Snapshot des Katalog-Schemas (tests/db.rs).
mkdir -p "$SHARE/repo/desktop/crates/lumen-catalog/tests"
cp -r crates/lumen-catalog/tests/snapshots "$SHARE/repo/desktop/crates/lumen-catalog/tests/"
# lumen-sidecar tests/schema.rs liest das Schema ueber repo_root().
cp "$REPO/schemas/lumen-sidecar.schema.json" "$SHARE/repo/schemas/"
# App tests/strings_only.rs liest die Quellen ueber repo_root().
cp -r app/lumen/src "$SHARE/repo/desktop/app/lumen/"
# N6: ui_ids.rs liest tests/fixtures/web-testids.txt und die Web-ID-Liste der N6-Spec.
mkdir -p "$SHARE/repo/desktop/app/lumen/tests" "$SHARE/repo/docs/superpowers/specs"
cp -r app/lumen/tests/fixtures "$SHARE/repo/desktop/app/lumen/tests/"
cp "$REPO/docs/superpowers/specs/2026-12-05-n6-catalog-design.md" "$SHARE/repo/docs/superpowers/specs/"
# N10 (erst in N11 Task 14 in der VM gelaufen): lumen-net releases_fixtures liest
# schemas/fixtures/releases, App desktop_entry die .desktop-Vorlage, App icon die Icon-Dateien.
mkdir -p "$SHARE/repo/schemas/fixtures" "$SHARE/repo/desktop/packaging/linux" "$SHARE/repo/desktop/packaging"
cp -r "$REPO/schemas/fixtures/releases" "$SHARE/repo/schemas/fixtures/"
cp packaging/linux/lumen.desktop.in "$SHARE/repo/desktop/packaging/linux/"
cp -r packaging/icons "$SHARE/repo/desktop/packaging/"
# Erwartete SKIP-Zeilen unter Windows (Ruling 17): jede Zeile genau einmal,
# install.bat vergleicht die gezaehlten Zeilen damit.
grep -rhoE 'SKIP [A-Za-z0-9_/]+ \(Windows\)' crates app | sort >"$SHARE/repo/windows-skips.expected"
[ -s "$SHARE/repo/windows-skips.expected" ] || { echo "keine erwarteten Windows-SKIPs gefunden" >&2; exit 1; }

# Inkrementelle Build-Reste klein halten (testbox-Platte ist geteilt).
rm -rf "target/$TARGET"/*/incremental

ls -l "$SHARE/bin"
du -sh "$SHARE"
