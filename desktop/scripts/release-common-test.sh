#!/usr/bin/env bash
# shellcheck disable=SC2015  # A && ok || fail: ok() scheitert nie
# Test fuer release-common.sh (N10 Task 8). Ohne Netz, ohne sudo.
# `cargo about` muss vorhanden sein (testbox); sonst gezaehltes SKIP.
set -uo pipefail
HIER="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=release-common.sh disable=SC1091
source "$HIER/release-common.sh"

OK=0 FAIL=0 SKIP=0
ok() { OK=$((OK + 1)); echo "ok   $1"; }
fail() { FAIL=$((FAIL + 1)); echo "FAIL $1"; }
skip() { SKIP=$((SKIP + 1)); echo "SKIP $1"; }
check() { # check <name> <befehl...>
    local n="$1"; shift
    if "$@" >/dev/null 2>&1; then ok "$n"; else fail "$n"; fi
}

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# --- Version
[[ "$(release_version)" == "0.1.0" ]] && ok "release_version" || fail "release_version: $(release_version)"

# --- MIME
m="$(mime_types)"
[[ "$m" == MimeType=*";" ]] && ok "mime_types Format" || fail "mime_types Format"
dupl="$(printf '%s' "${m#MimeType=}" | tr ';' '\n' | grep -v '^$' | sort | uniq -d)"
[[ -z "$dupl" ]] && ok "mime_types ohne Dubletten" || fail "mime_types Dubletten: $dupl"
[[ "$m" == *"image/x-nikon-nef;"* && "$m" == *"image/tiff;"* ]] && ok "mime_types Inhalt" || fail "mime_types Inhalt"

# --- Subkommandos
[[ "$(bash "$HIER/release-common.sh" version)" == "0.1.0" ]] && ok "Subkommando version" || fail "Subkommando version"
check "Subkommando mime-types" bash "$HIER/release-common.sh" mime-types

# --- .desktop
write_desktop_entry "$TMP/lumen.desktop"
if grep -q '@MIMETYPES@' "$TMP/lumen.desktop"; then fail ".desktop Platzhalter ersetzt"; else ok ".desktop Platzhalter ersetzt"; fi
grep -qx "$m" "$TMP/lumen.desktop" && ok ".desktop MimeType-Zeile" || fail ".desktop MimeType-Zeile"
if command -v desktop-file-validate >/dev/null 2>&1; then
    check "desktop-file-validate" desktop-file-validate "$TMP/lumen.desktop"
else
    skip "desktop-file-validate (Werkzeug fehlt)"
fi

# --- Lizenzen Linux
if command -v cargo-about >/dev/null 2>&1; then
    L="$TMP/linux"
    if write_licenses "$L" linux >"$TMP/linux.log" 2>&1; then ok "write_licenses linux"; else fail "write_licenses linux"; tail -20 "$TMP/linux.log"; fi
    for f in LICENSE AdditionRef-Lumen-Plugin-Exception.txt LibRaw-LICENSE.LGPL OFL-Noto.txt THIRD-PARTY-LICENSES SOURCE; do
        [[ -s "$L/$f" ]] && ok "linux $f" || fail "linux $f fehlt"
    done
    [[ ! -e "$L/LLVM-OpenMP-LICENSE.txt" ]] && ok "linux ohne OpenMP-Lizenz" || fail "linux mit OpenMP-Lizenz"
    [[ "$(wc -l <"$L/SOURCE")" -eq 2 ]] && ok "SOURCE zwei Zeilen" || fail "SOURCE Zeilenzahl"
    grep -q 'tree/v0.1.0$' "$L/SOURCE" && ok "SOURCE Tag v0.1.0" || fail "SOURCE Tag"
    LR="$(git -C "$HIER/../.." rev-parse HEAD:desktop/crates/libraw-sys/vendor/LibRaw)"
    grep -qx "LibRaw 0.22.3 (LGPL-2.1) source: https://github.com/LibRaw/LibRaw/tree/$LR" "$L/SOURCE" && ok "SOURCE LibRaw Upstream-Commit" || fail "SOURCE LibRaw"
    for k in ureq wgpu egui; do
        grep -qi "$k" "$L/THIRD-PARTY-LICENSES" && ok "THIRD-PARTY enthaelt $k" || fail "THIRD-PARTY enthaelt $k nicht"
    done
    # Relatives Ziel (Review Task 8): THIRD-PARTY-LICENSES landet im Ziel, nicht unter desktop/.
    mkdir -p "$TMP/rel"
    if (cd "$TMP/rel" && write_licenses "ziel" linux) >"$TMP/rel.log" 2>&1; then ok "write_licenses relatives Ziel"; else fail "write_licenses relatives Ziel"; tail -20 "$TMP/rel.log"; fi
    [[ -s "$TMP/rel/ziel/THIRD-PARTY-LICENSES" ]] && ok "relatives Ziel THIRD-PARTY-LICENSES" || fail "relatives Ziel THIRD-PARTY-LICENSES fehlt"
    [[ ! -e "$_RC_DESKTOP/ziel" ]] && ok "relatives Ziel nichts unter desktop/" || { fail "relatives Ziel schrieb nach desktop/ziel"; rm -rf "${_RC_DESKTOP:?}/ziel"; }
    # cargo about mit --locked (Review Task 8)
    grep -q 'cargo about generate --locked' "$HIER/release-common.sh" && ok "cargo about --locked" || fail "cargo about ohne --locked"
else
    skip "write_licenses linux (cargo-about fehlt)"
fi

# --- Lizenzen Windows
OMP="${LUMEN_LIBOMP_DIR:-/srv/tbdata/archive/work/libomp-win/dl/x/Library/lib}"
if command -v cargo-about >/dev/null 2>&1 && [[ -f "$OMP/libomp.lib" ]]; then
    W="$TMP/win"
    if LUMEN_LIBOMP_DIR="$OMP" write_licenses "$W" windows >"$TMP/win.log" 2>&1; then ok "write_licenses windows"; else fail "write_licenses windows"; tail -20 "$TMP/win.log"; fi
    [[ -s "$W/LLVM-OpenMP-LICENSE.txt" ]] && ok "windows OpenMP-Lizenz" || fail "windows OpenMP-Lizenz fehlt"
    [[ -s "$W/SOURCE.txt" && ! -e "$W/SOURCE" ]] && ok "windows SOURCE.txt" || fail "windows SOURCE.txt"
    # Fehlende OpenMP-Lizenz = Abbruch
    if LUMEN_LIBOMP_DIR="$TMP/leer/Library/lib" write_licenses "$TMP/win2" windows >/dev/null 2>&1; then fail "windows ohne libomp bricht ab"; else ok "windows ohne libomp bricht ab"; fi
else
    skip "write_licenses windows (cargo-about oder LUMEN_LIBOMP_DIR fehlt)"
fi

echo "release-common-test: ok=$OK fail=$FAIL skip=$SKIP"
[[ "$FAIL" -eq 0 ]]
