#!/usr/bin/env bash
# Windows-Installer (N10 Task 10): lumen.exe per cargo-xwin, NSIS-Setup pro Benutzer.
#   release-windows.sh <out-dir> [--vm-share <dir>]
# Legt Lumen-<v>-setup.exe in <out-dir> ab und druckt `name size sha256`. Jede verletzte
# Pruefung bricht mit Meldung ab. Mit --vm-share zusaetzlich Setup + VERSION.txt nach <dir>
# (Share fuer desktop/.win-test-install, tb-win).
# Host (testbox): cargo-xwin, clang-cl/lld-link/llvm-readobj (llvm-21), makensis (nsis),
# cargo-about, unzip, zstd, curl; LUMEN_LIBOMP_DIR wie build-windows.sh.
# Build-Ordner $HOME/work/lumen-release-target-win (LUMEN_RELEASE_TARGET_WIN), Download-Cache
# $HOME/work/lumen-release-cache (LUMEN_RELEASE_CACHE).
set -euo pipefail

HIER="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=release-common.sh disable=SC1091
source "$HIER/release-common.sh"

TARGET=x86_64-pc-windows-msvc
# VC-Laufzeit app-lokal (Ruling Task 10): lumen.exe importiert VCRUNTIME140.dll/MSVCP140.dll,
# libomp.dll VCRUNTIME140.dll. `+crt-static` ist mit control-flow-guard unter cargo-xwin nicht
# lauffaehig (schon ein Hallo-Welt-Binary endet in der VM mit 0xC0000409 in ntdll), CFG hat
# Vorrang. Quelle conda-forge vc14_runtime (dieselbe Herkunft wie llvm-openmp), gepinnt;
# 14.52 >= CRT-Header von cargo-xwin (14.44). Lizenz = Microsoft Visual C++ Redistributable.
VC14_URL="https://conda.anaconda.org/conda-forge/win-64/vc14_runtime-14.52.37029-h0e191be_46.conda"
VC14_SHA256="8291fefd950b3cab8770327ce3db243bb9c6cbe9a4fb9e635dd260bb2bb514d7"
NSI="$_RC_DESKTOP/packaging/windows/lumen.nsi"

die() { echo "release-windows: $*" >&2; exit 1; }

# ---------------------------------------------------------------- Argumente
OUT_ARG=""
VM_SHARE=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        --vm-share)
            [[ $# -ge 2 ]] || die "--vm-share braucht einen Ordner"
            VM_SHARE="$2"
            shift 2
            ;;
        -*) die "unbekannte Option $1" ;;
        *)
            [[ -z "$OUT_ARG" ]] || { echo "Aufruf: release-windows.sh <out-dir> [--vm-share <dir>]" >&2; exit 2; }
            OUT_ARG="$1"
            shift
            ;;
    esac
done
[[ -n "$OUT_ARG" ]] || { echo "Aufruf: release-windows.sh <out-dir> [--vm-share <dir>]" >&2; exit 2; }

# Das VM-Skript neben dem Share vor dem langen Build pruefen (tb-win mountet <dir>/oem).
if [[ -n "$VM_SHARE" ]]; then
    win_check_crlf "$(dirname "$VM_SHARE")/oem/install.bat" || die "oem/install.bat ohne CRLF"
fi
start=$SECONDS
v="$(release_version)"
[[ -n "$v" ]] || die "Version nicht gefunden"
# VIProductVersion braucht vier Zahlen: Vorabversion (-rc.1) und Build (+…) fallen weg.
vi="${v%%[-+]*}.0"
[[ "$vi" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.0$ ]] || die "Version $v nicht als a.b.c lesbar"
mkdir -p "$OUT_ARG"
OUT="$(cd "$OUT_ARG" && pwd)"
SETUP="Lumen-${v}-setup.exe"
[[ ! -e "$OUT/$SETUP" ]] || die "$OUT/$SETUP gibt es schon (wird nie ueberschrieben)"

# ---------------------------------------------------------------- Voraussetzungen
# Eine gesetzte RUSTFLAGS ersetzte die rustflags aus .cargo/config.toml (control-flow-guard).
[[ -z "${RUSTFLAGS:-}" && -z "${CARGO_ENCODED_RUSTFLAGS:-}" ]] \
    || die "RUSTFLAGS/CARGO_ENCODED_RUSTFLAGS gesetzt (ersetzt control-flow-guard)"
win_toolchain || die "Toolchain"
win_libomp_check || die "libomp"
win_readobj >/dev/null || die "llvm-readobj"
command -v makensis >/dev/null || die "makensis fehlt (sudo apt install nsis)"
[[ "$(makensis -VERSION)" == v3.* ]] || die "NSIS 3 nötig (ExecShellWait)"
for t in unzip zstd curl sha256sum; do
    command -v "$t" >/dev/null || die "$t fehlt"
done
[[ "$(cargo about --version 2>/dev/null)" == "cargo-about $CARGO_ABOUT_VERSION" ]] \
    || die "cargo-about $CARGO_ABOUT_VERSION fehlt"
[[ -f "$_RC_DESKTOP/crates/libraw-sys/vendor/LibRaw/libraw/libraw.h" ]] \
    || die "LibRaw-Submodule fehlt (git submodule update --init)"
export LUMEN_OPENMP=1
export CARGO_TARGET_DIR="${LUMEN_RELEASE_TARGET_WIN:-$HOME/work/lumen-release-target-win}"
CACHE="${LUMEN_RELEASE_CACHE:-$HOME/work/lumen-release-cache}"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/app"
mkdir -p "$APP"

# ---------------------------------------------------------------- vc14_runtime
echo "== vc14_runtime (gepinnt)"
mkdir -p "$CACHE"
VC14="$CACHE/$(basename "$VC14_URL")"
if [[ ! -f "$VC14" ]]; then
    curl -fsSL --proto '=https' -o "$VC14.part" "$VC14_URL" || die "Download $VC14_URL"
    mv "$VC14.part" "$VC14"
fi
echo "$VC14_SHA256  $VC14" | sha256sum -c --quiet - || die "SHA-256 von $VC14 falsch"
# Immer frisch aus dem geprueften Archiv entpacken (nie einem alten Entpack-Ordner trauen).
mkdir -p "$STAGE/vc14"
unzip -q -o "$VC14" 'pkg-*.tar.zst' 'info-*.tar.zst' -d "$STAGE/vc14" || die "vc14_runtime entpacken"
tar --zstd -xf "$STAGE"/vc14/pkg-*.tar.zst -C "$STAGE/vc14" || die "vc14_runtime pkg"
tar --zstd -xf "$STAGE"/vc14/info-*.tar.zst -C "$STAGE/vc14" info/licenses/LICENSE.TXT || die "vc14_runtime Lizenz"

# ---------------------------------------------------------------- Lizenzen
echo "== Lizenzbuendel (cargo-about $CARGO_ABOUT_VERSION)"
write_licenses "$APP/licenses" windows || die "write_licenses"
mv "$APP/licenses/SOURCE.txt" "$APP/SOURCE.txt"
cp "$STAGE/vc14/info/licenses/LICENSE.TXT" "$APP/licenses/vcruntime-LICENSE.txt"

# ---------------------------------------------------------------- Build
echo "== cargo xwin build --release ($CARGO_TARGET_DIR)"
(cd "$_RC_DESKTOP" && cargo xwin build --release --locked --target "$TARGET" -p lumen)
EXE="$CARGO_TARGET_DIR/$TARGET/release/lumen.exe"
[[ -s "$EXE" ]] || die "lumen.exe fehlt"

echo "== Pruefungen am Binary"
win_check_cfg "$EXE" || die "Control Flow Guard"
echo "Control Flow Guard: ok"
mapfile -t EXE_IMPORTS < <(win_imports "$EXE")
[[ ${#EXE_IMPORTS[@]} -gt 0 ]] || die "keine Importe in lumen.exe gelesen"
echo "lumen.exe importiert: ${EXE_IMPORTS[*]}"
grep -qix 'libomp.dll' <<<"$(printf '%s\n' "${EXE_IMPORTS[@]}")" || die "lumen.exe importiert libomp.dll nicht"
OMP="$LUMEN_LIBOMP_DIR/../bin/libomp.dll"
mapfile -t OMP_IMPORTS < <(win_imports "$OMP")
[[ ${#OMP_IMPORTS[@]} -gt 0 ]] || die "keine Importe in libomp.dll gelesen"
echo "libomp.dll importiert: ${OMP_IMPORTS[*]}"

echo "== Dateien"
cp "$EXE" "$APP/lumen.exe"
cp "$OMP" "$APP/libomp.dll"
# Jede VC-Laufzeit-DLL, die lumen.exe oder libomp.dll braucht, samt deren eigenen
# VC-Importen (Huelle) app-lokal aus vc14_runtime. UCRT (api-ms-win-crt-*) ist Teil von
# Windows 10/11 und kommt nicht mit.
VC_RE='^(vcruntime|msvcp|concrt|vcomp)'
declare -A CRT=()
queue=()
for d in "${EXE_IMPORTS[@]}" "${OMP_IMPORTS[@]}"; do
    if [[ "${d,,}" =~ $VC_RE ]]; then queue+=("${d,,}"); fi
done
while [[ ${#queue[@]} -gt 0 ]]; do
    d="${queue[0]}"
    queue=("${queue[@]:1}")
    [[ -z "${CRT[$d]:-}" ]] || continue
    src=""
    for c in "$STAGE/vc14/Library/bin/$d" "$STAGE/vc14/$d"; do
        if [[ -f "$c" ]]; then src="$c"; break; fi
    done
    [[ -n "$src" ]] || die "$d fehlt in vc14_runtime"
    CRT[$d]="$src"
    imps="$(win_imports "$src")" || die "Importe von $d"
    while IFS= read -r i; do
        if [[ "${i,,}" =~ $VC_RE ]]; then queue+=("${i,,}"); fi
    done <<<"$imps"
done
[[ ${#CRT[@]} -gt 0 ]] || die "keine VC-Laufzeit-DLL gebraucht (Annahme Ruling Task 10 pruefen)"
for d in "${!CRT[@]}"; do
    cp "${CRT[$d]}" "$APP/$d"
done
echo "app-lokale VC-Laufzeit-DLLs: ${!CRT[*]}"
cp "$_RC_DESKTOP/packaging/icons/lumen.ico" "$STAGE/lumen.ico"

# Lizenzseite: LICENSE mit UTF-8-BOM (sonst liest NSIS den Text als ANSI).
{ printf '\xef\xbb\xbf'; cat "$APP/licenses/LICENSE"; } >"$STAGE/license-page.txt"

# File-/Delete-Listen aus app/: der Uninstaller loescht genau diese Dateien.
nsis_name() { # <name> (NSIS-sicher: keine Anfuehrungszeichen, kein $, kein `)
    [[ "$1" =~ ^[A-Za-z0-9._+-]+$ ]] || die "Dateiname fuer NSIS ungeeignet: $1"
}
# shellcheck disable=SC2016  # $INSTDIR ist eine NSIS-Variable
{
    for f in "$APP"/*; do
        if [[ ! -f "$f" ]]; then
            [[ "$f" == "$APP/licenses" ]] || die "unerwarteter Eintrag in app/: $f"
            continue
        fi
        nsis_name "$(basename "$f")"
        printf 'File "%s"\n' "$f"
    done
    printf 'SetOutPath "$INSTDIR\\licenses"\n'
    for f in "$APP"/licenses/*; do
        [[ -f "$f" ]] || die "Unterordner in licenses/: $f"
        nsis_name "$(basename "$f")"
        printf 'File "%s"\n' "$f"
    done
} >"$STAGE/install-files.nsh"
# shellcheck disable=SC2016  # $INSTDIR ist eine NSIS-Variable
{
    for f in "$APP"/*; do
        [[ -f "$f" ]] || continue
        printf 'Delete "$INSTDIR\\%s"\n' "$(basename "$f")"
    done
    for f in "$APP"/licenses/*; do
        printf 'Delete "$INSTDIR\\licenses\\%s"\n' "$(basename "$f")"
    done
    printf 'RMDir "$INSTDIR\\licenses"\n'
} >"$STAGE/uninstall-files.nsh"
ls -lR "$APP"

# ---------------------------------------------------------------- NSIS
echo "== makensis ($(makensis -VERSION))"
makensis -WX -V3 -INPUTCHARSET UTF8 -DVERSION="$v" -DVI_VERSION="$vi" -DSRC="$STAGE" "$NSI" \
    || die "makensis"
BUILT="$STAGE/$SETUP"
[[ -s "$BUILT" ]] || die "$SETUP fehlt"
[[ "$(head -c2 "$BUILT")" == "MZ" ]] || die "$SETUP ist kein PE-Binary"

# Alles geprueft: unter Temp-Namen kopieren, dann ohne Ueberschreiben umbenennen.
install -m0644 "$BUILT" "$OUT/.$SETUP.tmp" || die "Kopieren nach $OUT"
mv -n "$OUT/.$SETUP.tmp" "$OUT/$SETUP" || die "Umbenennen $SETUP"
[[ ! -e "$OUT/.$SETUP.tmp" ]] || die "$OUT/$SETUP gibt es schon"

if [[ -n "$VM_SHARE" ]]; then
    echo "== VM-Share $VM_SHARE"
    mkdir -p "$VM_SHARE"
    # Nur generierte Inhalte loeschen, .gitignore bleibt.
    rm -f "$VM_SHARE"/Lumen-*-setup.exe "$VM_SHARE/VERSION.txt" "$VM_SHARE/install-result.txt" \
        "$VM_SHARE/progress.log"
    cp "$OUT/$SETUP" "$VM_SHARE/$SETUP"
    # Ohne Zeilenende: install.bat liest die Version per `set /p`.
    printf '%s' "$v" >"$VM_SHARE/VERSION.txt"
fi

echo "== Ergebnis ($((SECONDS - start)) s)"
printf '%s %s %s\n' "$SETUP" "$(stat -c %s "$OUT/$SETUP")" "$(sha256sum "$OUT/$SETUP" | cut -d' ' -f1)"
