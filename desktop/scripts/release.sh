#!/usr/bin/env bash
# Release-Treiber (N10 Task 11). Aufruf:
#   release.sh build [--skip-windows]
#   release.sh publish <v>
# publish: nur nach ausdruecklicher Freigabe je Version. Umgebung (Defaults in Klammern):
#   RELEASE_SSH (ssh musikersuche@musikersuche.org), RELEASE_DIR (/srv/lumen/releases),
#   RELEASE_URL (https://lumen.mr-development.de), RELEASE_GIT_REMOTE (origin),
#   RELEASE_YES=<v> ersetzt die Rueckfrage (Tests).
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
        local remote="${RELEASE_GIT_REMOTE:-origin}"
        git -C "$REPO" fetch -q "$remote" main || die "git fetch $remote main scheitert"
        git -C "$REPO" rev-parse -q --verify "refs/remotes/$remote/main" >/dev/null \
            || die "Ref $remote/main fehlt (auch nach dem Fetch)"
        git -C "$REPO" merge-base --is-ancestor HEAD "$remote/main" \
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

# --- publish ---------------------------------------------------------------

# Ein Remote-Befehl je Aufruf ueber $RELEASE_SSH (ein String, wird bewusst aufgetrennt).
rsh() { # <befehl>
    # shellcheck disable=SC2086
    $RELEASE_SSH "$1" </dev/null
}

q() { printf '%q' "$1"; }

# SHA-256 einer Datei auf dem Ziel, oder ABSENT.
remote_sha() { # <pfad>
    local p
    p="$(q "$1")"
    rsh "if [ -e $p ]; then sha256sum -- $p | cut -d' ' -f1; else echo ABSENT; fi"
}

# Datei <lokal> atomar nach <dir>/<name> bringen. mode: n = nie ueberschreiben, f = ersetzen.
remote_put() { # <lokal> <name> <sha> <mode>
    local lokal="$1" name="$2" sha="$3" mode="$4" part dest got
    part="$RELEASE_DIR/.$name.part"
    dest="$RELEASE_DIR/$name"
    # shellcheck disable=SC2086
    $RELEASE_SSH "cat > $(q "$part") && chmod 644 $(q "$part")" <"$lokal" \
        || die "Upload von $name scheitert"
    got="$(remote_sha "$part")" || die "Pruefsumme von $name auf dem Ziel nicht lesbar"
    if [[ "$got" != "$sha" ]]; then
        rsh "rm -f -- $(q "$part")" || true
        die "Pruefsumme von $name nach dem Upload falsch ($got statt $sha), .part gelöscht"
    fi
    rsh "mv -$mode -- $(q "$part") $(q "$dest")" || die "mv von $name scheitert"
    # mv -n meldet keinen Fehler, wenn das Ziel existiert: Ergebnis pruefen.
    if [[ "$(rsh "[ -e $(q "$part") ] && echo da || echo weg")" != weg ]]; then
        rsh "rm -f -- $(q "$part")" || true
        die "$name liegt schon auf dem Ziel, .part gelöscht"
    fi
    got="$(remote_sha "$dest")"
    [[ "$got" == "$sha" ]] || die "$name auf dem Ziel hat nach dem mv die falsche Pruefsumme ($got)"
}

cmd_publish() {
    local v="${1:-}"
    [[ -n "$v" ]] || die "Aufruf: release.sh publish <version>"
    RELEASE_SSH="${RELEASE_SSH:-ssh musikersuche@musikersuche.org}"
    RELEASE_DIR="${RELEASE_DIR:-/srv/lumen/releases}"
    RELEASE_URL="${RELEASE_URL:-https://lumen.mr-development.de}"
    local remote="${RELEASE_GIT_REMOTE:-origin}"
    local d="$REPO/dist/release-$v"

    [[ -d "$d" ]] || die "$d fehlt (erst release.sh build)"
    [[ ! -e "$d/PARTIAL" ]] || die "$d ist unvollständig (PARTIAL), publish lehnt ihn ab"
    local f
    for f in releases.json SHA256SUMS COMMIT; do
        [[ -f "$d/$f" ]] || die "$d/$f fehlt"
    done

    # 0. Dateiliste = releases.json (Vertrag); muss genau SHA256SUMS entsprechen, Namen streng
    local liste
    liste="$(python3 - "$d/releases.json" "$d/SHA256SUMS" 2>&1 <<'PY'
import json, re, sys
try:
    j = json.load(open(sys.argv[1], encoding="utf-8"))
    aus_json = {(f["name"], f["sha256"]) for f in j["files"]}
except Exception as e:
    sys.exit("releases.json nicht lesbar: %s" % e)
aus_sums = set()
for zeile in open(sys.argv[2], encoding="utf-8"):
    if zeile.strip():
        sha, name = zeile.rstrip("\n").split(None, 1)
        aus_sums.add((name.lstrip("*"), sha))
if not aus_json:
    sys.exit("releases.json nennt keine Dateien")
for name, _ in aus_json | aus_sums:
    if not re.fullmatch(r"[A-Za-z0-9._-]+", name) or name.startswith("."):
        sys.exit("ungültiger Dateiname: %r" % name)
if aus_json != aus_sums:
    sys.exit("releases.json und SHA256SUMS nennen nicht dieselben Dateien: %s" % sorted(aus_json ^ aus_sums))
for name, sha in sorted(aus_json):
    print(sha, name)
PY
)" || die "Abgleich releases.json/SHA256SUMS: $liste"

    # 1. Rueckfrage
    local eingabe="${RELEASE_YES:-}"
    if [[ -z "$eingabe" ]]; then
        printf 'Version %s veröffentlichen und Tag v%s pushen? Tippe %s: ' "$v" "$v" "$v" >&2
        read -r eingabe || eingabe=""
    fi
    [[ "$eingabe" == "$v" ]] || die "Eingabe stimmt nicht, nichts veröffentlicht"

    # 2. lokale Pruefung
    node "$CHECK" "$d/releases.json" "$d" || die "check-releases lehnt releases.json ab"
    (cd "$d" && sha256sum -c --quiet SHA256SUMS >/dev/null) || die "SHA256SUMS passt nicht zu den Paketen"
    local jv
    jv="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["version"])' "$d/releases.json")" \
        || die "releases.json nicht lesbar"
    [[ "$jv" == "$v" ]] || die "releases.json nennt Version $jv, nicht $v"
    local commit
    commit="$(tr -d '[:space:]' <"$d/COMMIT")"
    [[ -n "$commit" ]] || die "COMMIT ist leer"

    # 3. Ziel pruefen, bevor irgendetwas geschrieben wird
    rsh "test -d $(q "$RELEASE_DIR")" || die "Zielordner $RELEASE_DIR nicht erreichbar"
    local names=() shas=() todo=() name sha got
    while read -r sha name; do
        name="${name#\*}"
        names+=("$name")
        shas+=("$sha")
    done <<<"$liste"
    [[ ${#names[@]} -gt 0 ]] || die "Dateiliste ist leer"
    local i
    for i in "${!names[@]}"; do
        got="$(remote_sha "$RELEASE_DIR/${names[$i]}")" || die "Ziel nicht lesbar"
        if [[ "$got" == ABSENT ]]; then
            todo+=("$i")
        elif [[ "$got" == "${shas[$i]}" ]]; then
            echo "übersprungen (liegt schon da): ${names[$i]}"
        else
            die "${names[$i]} liegt mit anderem Inhalt auf dem Ziel, Abbruch ohne zu schreiben"
        fi
    done

    # 4. Tag
    git -C "$REPO" cat-file -e "$commit^{commit}" 2>/dev/null \
        || die "Commit $commit aus COMMIT fehlt lokal, kein Tag möglich"
    local tag="v$v" have
    if have="$(git -C "$REPO" rev-parse -q --verify "refs/tags/$tag^{commit}")"; then
        [[ "$have" == "$commit" ]] || die "Tag $tag liegt auf $have, nicht auf $commit"
    else
        git -C "$REPO" tag -a "$tag" -m "Lumen $v" "$commit" || die "Tag $tag nicht angelegt"
    fi
    git -C "$REPO" push "$remote" "$tag" || die "Push von $tag nach $remote scheitert"

    # 5. Pakete
    for i in "${todo[@]}"; do
        echo "== Upload ${names[$i]}"
        remote_put "$d/${names[$i]}" "${names[$i]}" "${shas[$i]}" n
    done

    # 6. releases.json erst nach allen Paketen
    echo "== Upload releases.json"
    remote_put "$d/releases.json" releases.json "$(sha_of "$d/releases.json")" f

    # 7. Abruf von aussen
    echo "== Abruf von $RELEASE_URL"
    local tmp
    tmp="$(mktemp -d)"
    # shellcheck disable=SC2064
    trap "rm -rf '$tmp'" EXIT
    curl -fsS "$RELEASE_URL/downloads/releases.json" -o "$tmp/releases.json" \
        && cmp -s "$tmp/releases.json" "$d/releases.json" \
        || die "FEHLER: releases.json ist unter $RELEASE_URL/downloads/ nicht oder falsch abrufbar (Ablage bleibt, kein Rückbau)"
    for i in "${!names[@]}"; do
        curl -fsSL "$RELEASE_URL/downloads/${names[$i]}" -o "$tmp/datei" \
            && [[ "$(sha_of "$tmp/datei")" == "${shas[$i]}" ]] \
            || die "FEHLER: ${names[$i]} ist unter $RELEASE_URL/downloads/ nicht oder falsch abrufbar (Ablage bleibt, kein Rückbau)"
    done
    echo "== veröffentlicht: Version $v"
}

main() {
    local sub="${1:-}"
    [[ $# -gt 0 ]] && shift
    case "$sub" in
        build) cmd_build "$@" ;;
        publish) cmd_publish "$@" ;;
        *) echo "Aufruf: release.sh build [--skip-windows] | publish <version>" >&2; exit 2 ;;
    esac
}

main "$@"
