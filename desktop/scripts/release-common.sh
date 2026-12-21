#!/usr/bin/env bash
# Gemeinsame Paket-Bausteine (N10 Task 8): Version, .desktop, Lizenzbuendel, SOURCE.
# Per `source` laden (keine Seiteneffekte, kein `set -e`) oder als Subkommando:
#   bash release-common.sh version|mime-types|mime-table

# Pinnt die Version, mit der THIRD-PARTY-LICENSES erzeugt wird.
# shellcheck disable=SC2034  # wird von release.sh geprueft
CARGO_ABOUT_VERSION="0.9.3"

_RC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
_RC_DESKTOP="$(cd "$_RC_DIR/.." && pwd)"
_RC_ROOT="$(cd "$_RC_DESKTOP/.." && pwd)"

# Endung -> MIME-Typ, Reihenfolge wie SUPPORTED_EXT. Test desktop_entry.rs
# prueft, dass jede Endung aus SUPPORTED_EXT hier vorkommt.
_RC_MIME_TABLE="nef image/x-nikon-nef
nrw image/x-nikon-nrw
cr2 image/x-canon-cr2
cr3 image/x-canon-cr3
arw image/x-sony-arw
raf image/x-fuji-raf
dng image/x-adobe-dng
orf image/x-olympus-orf
rw2 image/x-panasonic-rw2
pef image/x-pentax-pef
srw image/x-samsung-srw
jpg image/jpeg
jpeg image/jpeg
png image/png
tif image/tiff
tiff image/tiff"

release_version() {
    awk '/^\[package\]/ {p=1; next} /^\[/ {p=0} p && /^version[[:space:]]*=/ {
        gsub(/^version[[:space:]]*=[[:space:]]*"|"[[:space:]]*$/, ""); print; exit }' \
        "$_RC_DESKTOP/app/lumen/Cargo.toml"
}

# MimeType-Zeile ohne Dubletten, mit ; am Ende.
mime_types() {
    local z
    z="$(printf '%s\n' "$_RC_MIME_TABLE" | awk '!s[$2]++ {printf "%s;", $2}')"
    printf 'MimeType=%s\n' "$z"
}

write_desktop_entry() { # <ziel>
    local ziel="$1" zeile
    zeile="$(mime_types)"
    mkdir -p "$(dirname "$ziel")" || return 1
    while IFS= read -r l || [[ -n "$l" ]]; do
        if [[ "$l" == "MimeType=@MIMETYPES@" ]]; then printf '%s\n' "$zeile"; else printf '%s\n' "$l"; fi
    done <"$_RC_DESKTOP/packaging/linux/lumen.desktop.in" >"$ziel"
}

# Pfad der LLVM-OpenMP-Lizenz zum conda-Paket neben LUMEN_LIBOMP_DIR (Library/lib).
# Gibt den Pfad aus (ggf. nach Entpacken in <tmp>) oder scheitert.
_rc_openmp_license() { # <tmp>
    local lib="${LUMEN_LIBOMP_DIR:-}" tmp="$1" c z
    [[ -n "$lib" ]] || { echo "LUMEN_LIBOMP_DIR fehlt" >&2; return 1; }
    for c in "$lib/../../info/licenses/openmp/LICENSE.TXT" \
        "$lib/../../share/licenses/openmp/LICENSE.TXT" \
        "$lib/../../share/LLVM-OpenMP-LICENSE.txt"; do
        if [[ -f "$c" ]]; then printf '%s\n' "$c"; return 0; fi
    done
    for z in "$lib"/../../info-*.tar.zst; do
        [[ -f "$z" ]] || continue
        if tar --zstd -xf "$z" -C "$tmp" info/licenses/openmp/LICENSE.TXT 2>/dev/null \
            && [[ -f "$tmp/info/licenses/openmp/LICENSE.TXT" ]]; then
            printf '%s\n' "$tmp/info/licenses/openmp/LICENSE.TXT"
            return 0
        fi
    done
    echo "LLVM-OpenMP-Lizenz neben LUMEN_LIBOMP_DIR nicht gefunden" >&2
    return 1
}

write_licenses() { # <ziel> <linux|windows>
    local ziel="$1" os="$2" triple v tmp rc=0
    case "$os" in
        linux) triple="x86_64-unknown-linux-gnu" ;;
        windows) triple="x86_64-pc-windows-msvc" ;;
        *) echo "write_licenses: linux|windows erwartet" >&2; return 2 ;;
    esac
    v="$(release_version)" || return 1
    [[ -n "$v" ]] || { echo "Version nicht gefunden" >&2; return 1; }
    # Ziel absolut machen: cargo about laeuft unten nach `cd` (Review Task 8).
    mkdir -p "$ziel" || return 1
    ziel="$(cd "$ziel" && pwd)" || return 1
    tmp="$(mktemp -d)" || return 1
    (
        # Kein `set -e`: unter `if write_licenses` waere es wirkungslos.
        cp "$_RC_ROOT/LICENSE" "$ziel/LICENSE" || exit 1
        cp "$_RC_ROOT/LICENSES/AdditionRef-Lumen-Plugin-Exception.txt" "$ziel/" || exit 1
        cp "$_RC_DESKTOP/crates/libraw-sys/vendor/LibRaw/LICENSE.LGPL" "$ziel/LibRaw-LICENSE.LGPL" || exit 1
        cp "$_RC_DESKTOP/packaging/licenses/OFL-Noto.txt" "$ziel/OFL-Noto.txt" || exit 1
        if [[ "$os" == windows ]]; then
            omp="$(_rc_openmp_license "$tmp")" || exit 1
            cp "$omp" "$ziel/LLVM-OpenMP-LICENSE.txt" || exit 1
        fi
        (cd "$_RC_DESKTOP" && cargo about generate --locked -c packaging/about.toml packaging/about.hbs \
            --target "$triple" -o "$ziel/THIRD-PARTY-LICENSES") || exit 1
        src="SOURCE"
        [[ "$os" == windows ]] && src="SOURCE.txt"
        # LibRaw ist ein Submodule: Tag-Archive von GitHub enthalten es nicht, darum den
        # Upstream-Commit nennen (Gitlink im Superprojekt = eingebauter Stand).
        libraw="$(git -C "$_RC_ROOT" rev-parse "HEAD:desktop/crates/libraw-sys/vendor/LibRaw")" || exit 1
        [[ "$libraw" =~ ^[0-9a-f]{40}$ ]] || { echo "LibRaw-Commit unbekannt: $libraw" >&2; exit 1; }
        {
            printf 'Lumen %s source code: https://github.com/phash/lumen-light/tree/v%s\n' "$v" "$v"
            printf 'LibRaw 0.22.3 (LGPL-2.1) source: https://github.com/LibRaw/LibRaw/tree/%s\n' "$libraw"
        } >"$ziel/$src" || exit 1
    ) || rc=1
    rm -rf "$tmp"
    return "$rc"
}

# ---------------------------------------------------------------- Windows (cargo-xwin)

# VM-Skripte (oem/install.bat) muessen CRLF haben: mit LF findet cmd.exe Sprungmarken nicht
# zuverlaessig, `call :marke` kehrt dann still zurueck (N11 Task 13). .gitattributes setzt
# eol=crlf, git zeigt eine LF-Arbeitskopie aber als sauber: darum hier pruefen.
win_check_crlf() { # <datei>
    [[ -f "$1" ]] || { echo "$1 fehlt" >&2; return 1; }
    if LC_ALL=C grep -q $'[^\r]$\|^$' "$1"; then
        echo "$1: Zeile ohne CRLF (cmd.exe findet Sprungmarken nur mit CRLF sicher)" >&2
        return 1
    fi
}
# Gemeinsam fuer build-windows.sh und release-windows.sh (N10 Task 10).

# clang-cl & Co. liegen bei Ubuntu nur unter /usr/lib/llvm-<n>/bin: PATH ergaenzen,
# dann clang-cl und cargo-xwin pruefen. Direkt aufrufen (nicht in $(...)), sonst
# bleibt PATH im Subshell.
win_toolchain() {
    local d
    for d in /usr/lib/llvm-21/bin /usr/lib/llvm-20/bin /usr/lib/llvm-19/bin; do
        if [[ -x "$d/clang-cl" ]]; then
            export PATH="$d:$PATH"
            break
        fi
    done
    command -v clang-cl >/dev/null || { echo "clang-cl fehlt" >&2; return 1; }
    command -v cargo-xwin >/dev/null || { echo "cargo-xwin fehlt" >&2; return 1; }
}

# LUMEN_LIBOMP_DIR = Ordner mit der LLVM-libomp.lib (z. B. conda-forge llvm-openmp:
# Library/lib); libomp.dll liegt daneben in ../bin. build.rs liest die Variable selbst.
win_libomp_check() {
    [[ -f "${LUMEN_LIBOMP_DIR:-}/libomp.lib" ]] \
        || { echo "LUMEN_LIBOMP_DIR/libomp.lib fehlt (oder LUMEN_OPENMP=0)" >&2; return 1; }
    [[ -f "$LUMEN_LIBOMP_DIR/../bin/libomp.dll" ]] \
        || { echo "libomp.dll neben LUMEN_LIBOMP_DIR fehlt" >&2; return 1; }
    export LUMEN_LIBOMP_DIR
}

# Gibt den Pfad von llvm-readobj aus (nach win_toolchain im PATH).
win_readobj() {
    local c
    for c in llvm-readobj llvm-readobj-21; do
        if command -v "$c" >/dev/null; then
            command -v "$c"
            return 0
        fi
    done
    echo "llvm-readobj fehlt (Paket llvm-21)" >&2
    return 1
}

# Control Flow Guard (rustflags in desktop/.cargo/config.toml): ohne
# CF_INSTRUMENTED im Load-Config-Verzeichnis ist die Haertung still weg.
win_check_cfg() { # <exe>
    local readobj load_config
    readobj="$(win_readobj)" || return 1
    # Erst ganz lesen: `grep -q` mit pipefail meldete sonst SIGPIPE als Fehler.
    load_config="$("$readobj" --coff-load-config "$1")" || return 1
    if ! grep -q CF_INSTRUMENTED <<<"$load_config"; then
        echo "$1 ohne Control Flow Guard (CF_INSTRUMENTED fehlt)" >&2
        return 1
    fi
}

# Importierte DLLs eines PE-Binaries, je Zeile ein Name.
win_imports() { # <exe|dll>
    local readobj out
    readobj="$(win_readobj)" || return 1
    out="$("$readobj" --coff-imports "$1")" || return 1
    awk '$1 == "Name:" && NF == 2 {print $2}' <<<"$out"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    set -euo pipefail
    case "${1:-}" in
        version) release_version ;;
        mime-types) mime_types ;;
        mime-table) printf '%s\n' "$_RC_MIME_TABLE" ;;
        *) echo "Aufruf: release-common.sh version|mime-types|mime-table" >&2; exit 2 ;;
    esac
fi
