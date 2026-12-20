#!/usr/bin/env bash
# Release-Treiber (N10 Task 11). Aufruf:
#   release.sh build [--skip-windows]
# Weitere Subkommandos (publish, Task 12) kommen in den Dispatch am Dateiende.
#
# build: nur von sauberem Baum und von einem Commit, der auf origin/main liegt
# (RELEASE_ALLOW_BRANCH=1 hebt das auf). Legt dist/release-<v>/ an mit den Paketen,
# releases.json, SHA256SUMS, PKGBUILD und COMMIT. --skip-windows und RELEASE_ALLOW_BRANCH
# schreiben zusaetzlich PARTIAL (publish lehnt solche Ordner ab).
# Testhaken: RELEASE_LINUX_CMD / RELEASE_WINDOWS_CMD ersetzen die Paket-Skripte,
# RELEASE_REPO das Repo (Standard: das Repo dieses Skripts).
set -euo pipefail

HIER="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=release-common.sh disable=SC1091
source "$HIER/release-common.sh"

REPO="${RELEASE_REPO:-$_RC_ROOT}"
LINUX_CMD="${RELEASE_LINUX_CMD:-$HIER/release-linux.sh}"
WINDOWS_CMD="${RELEASE_WINDOWS_CMD:-$HIER/release-windows.sh}"
CHECK="$_RC_ROOT/frontend/scripts/check-releases.mjs"
PKGBUILD_IN="$_RC_DESKTOP/packaging/aur/PKGBUILD.in"

die() { echo "release: $*" >&2; exit 1; }

sha_of() { sha256sum "$1" | cut -d' ' -f1; }

# releases.json mit python3 (nie von Hand zusammengesetzt). Argumente: Ziel, Version, Datum,
# dann je Datei platform:kind:pfad.
write_releases_json() {
    python3 - "$@" <<'PY'
import hashlib, json, os, sys
ziel, version, datum, *eintraege = sys.argv[1:]
files = []
for e in eintraege:
    platform, kind, pfad = e.split(":", 2)
    with open(pfad, "rb") as f:
        inhalt = f.read()
    files.append({
        "platform": platform,
        "kind": kind,
        "name": os.path.basename(pfad),
        "size": len(inhalt),
        "sha256": hashlib.sha256(inhalt).hexdigest(),
    })
with open(ziel, "w", encoding="utf-8") as f:
    json.dump({"version": version, "date": datum, "files": files}, f, indent=2)
    f.write("\n")
PY
}

cmd_build() {
    local skip_windows=0 partial=0 a
    for a in "$@"; do
        case "$a" in
            --skip-windows) skip_windows=1; partial=1 ;;
            *) die "unbekannte Option: $a" ;;
        esac
    done
    [[ "${RELEASE_ALLOW_BRANCH:-0}" == 1 ]] && partial=1

    local v dist out tmp commit status
    v="$(release_version)"
    [[ -n "$v" ]] || die "Version nicht gefunden"

    status="$(git -C "$REPO" status --porcelain -- . ':(exclude).superpowers' ':(exclude).claude')" \
        || die "git status scheitert"
    [[ -z "$status" ]] || die "Arbeitsbaum nicht sauber:
$status"
    commit="$(git -C "$REPO" rev-parse HEAD)" || die "HEAD nicht lesbar"
    if [[ "${RELEASE_ALLOW_BRANCH:-0}" != 1 ]]; then
        git -C "$REPO" merge-base --is-ancestor HEAD origin/main \
            || die "HEAD liegt nicht auf origin/main (RELEASE_ALLOW_BRANCH=1 baut trotzdem, nur als PARTIAL)"
    fi

    dist="$REPO/dist"
    out="$dist/release-$v"
    [[ ! -e "$out" ]] || die "$out gibt es schon"
    mkdir -p "$dist"
    # Erst in einem Temp-Ordner bauen: ein Abbruch laesst kein halbes release-<v> zurueck.
    tmp="$(mktemp -d "$dist/.release-$v.XXXXXX")"
    # shellcheck disable=SC2064  # $tmp soll jetzt aufgeloest werden
    trap "rm -rf '$tmp'" EXIT

    local appimage="Lumen-${v}-x86_64.AppImage" deb="lumen_${v}_amd64.deb" nsis="Lumen-${v}-setup.exe"
    echo "== Linux-Pakete"
    "$LINUX_CMD" "$tmp" || die "Linux-Paketbau gescheitert"
    local entries=("linux:appimage:$tmp/$appimage" "linux:deb:$tmp/$deb")
    if [[ "$skip_windows" == 0 ]]; then
        echo "== Windows-Installer"
        "$WINDOWS_CMD" "$tmp" || die "Windows-Paketbau gescheitert"
        entries+=("windows:nsis:$tmp/$nsis")
    fi
    local e
    for e in "${entries[@]}"; do
        [[ -f "${e##*:}" ]] || die "${e##*:} fehlt nach dem Paketbau"
    done

    write_releases_json "$tmp/releases.json" "$v" "$(date -u +%F)" "${entries[@]}" \
        || die "releases.json nicht geschrieben"
    node "$CHECK" "$tmp/releases.json" "$tmp" || die "check-releases lehnt releases.json ab"

    (cd "$tmp" && {
        sha256sum "$appimage" "$deb"
        [[ "$skip_windows" == 1 ]] || sha256sum "$nsis"
    } >SHA256SUMS) || die "SHA256SUMS nicht geschrieben"

    sed -e "s/@VERSION@/$v/g" -e "s/@DEB_SHA256@/$(sha_of "$tmp/$deb")/g" "$PKGBUILD_IN" >"$tmp/PKGBUILD" \
        || die "PKGBUILD nicht geschrieben"
    printf '%s\n' "$commit" >"$tmp/COMMIT"
    if [[ "$partial" == 1 ]]; then
        printf 'unvollstaendig: skip-windows=%s allow-branch=%s\n' "$skip_windows" "${RELEASE_ALLOW_BRANCH:-0}" >"$tmp/PARTIAL"
    fi

    mv "$tmp" "$out"
    chmod 755 "$out"
    trap - EXIT
    echo "== fertig: $out"
    [[ "$partial" == 0 ]] || echo "   PARTIAL: publish lehnt diesen Ordner ab"
}

main() {
    local sub="${1:-}"
    [[ $# -gt 0 ]] && shift
    case "$sub" in
        build) cmd_build "$@" ;;
        *) echo "Aufruf: release.sh build [--skip-windows]" >&2; exit 2 ;;
    esac
}

main "$@"
