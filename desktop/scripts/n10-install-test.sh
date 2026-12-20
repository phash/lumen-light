#!/usr/bin/env bash
# shellcheck disable=SC2015,SC2024  # A && ok || fail: ok() scheitert nie; Logs gehoeren dem Aufrufer, nicht root
# Installationstest der Linux-Pakete (N10 Task 13).
#
#   n10-install-test.sh deb      <lumen_<v>_amd64.deb | URL>
#   n10-install-test.sh appimage <Lumen-<v>-x86_64.AppImage | URL>
#   n10-install-test.sh pkgbuild <PKGBUILD | URL> [lokales lumen_<v>_amd64.deb]
#
# Jede Variante prueft `lumen --version` (= Version aus dem Dateinamen bzw. pkgver),
# den Katalog-Selbsttest `LUMEN_SELFTEST_HEADLESS=1 lumen --selftest-catalog <ordner>` mit
# LUMEN_DATA_DIR/LUMEN_CONFIG_DIR/LUMEN_CACHE_DIR/TMPDIR auf frischen Temp-Ordnern und
# die .desktop-Datei per desktop-file-validate (falls vorhanden, sonst gezaehltes SKIP).
#
# Selbsttest: ohne N10_RAW_DIR laeuft er auf einem leeren Ordner; gewertet wird dann nur
# `katalog_anlegen` (wie die Windows-VM, Ruling Task 10). Mit N10_RAW_DIR=<Korpus> (braucht
# Nikon_D7100.NEF, Sony_A7M3.ARW, Nikon_1_S2_portrait.NEF, Olympus_E-M5.ORF, Canon_EOS_R.CR3)
# legt das Skript Referenz-Ordner, Karte (LUMEN_CARD_ROOTS) und Watch-Baum an wie
# .win-test/oem/selftest.ps1; dann muss jeder Schritt ok sein.
#
# deb:      sudo apt install -y ./<deb>, prueft /usr/share/applications/lumen.desktop und das
#           Icon, Tests gegen /usr/bin/lumen, am Ende sudo apt remove -y lumen; danach ist
#           /usr/bin/lumen weg und der Datenordner (mit Marker) noch da.
# appimage: ohne sudo; .desktop aus `--appimage-extract`.
# pkgbuild: makepkg in einem Temp-Ordner (nur Arch). Mit lokalem .deb wird `source` auf die
#           Datei umgeschrieben (sha256sums bleibt und wird von makepkg geprueft).
#           Standard `makepkg -si --noconfirm`, danach `sudo pacman -R --noconfirm lumen-bin`.
#           N10_MAKEPKG_INSTALL=0: nur `makepkg -f`; Tests dann gegen das entpackte Paket.
#           Prueft `pacman -Qlp` (alles unter usr/) und `namcap` (nur Bericht, falls vorhanden).
#
# Aufraeumen per trap (Temp-Ordner, installiertes Paket bei Abbruch).
# Letzte Zeile: `n10-install-test: <variante> ok=N fail=N skip=N`, Exit 0 nur ohne fail.
set -uo pipefail

VARIANTE="${1:-}"
QUELLE="${2:-}"
LOKALES_DEB="${3:-}"
aufruf() {
    echo "Aufruf: n10-install-test.sh <deb|appimage|pkgbuild> <datei-oder-url> [lokales .deb fuer pkgbuild]" >&2
    exit 2
}
[[ -n "$VARIANTE" && -n "$QUELLE" ]] || aufruf
case "$VARIANTE" in deb | appimage | pkgbuild) ;; *) aufruf ;; esac
[[ -z "$LOKALES_DEB" || "$VARIANTE" == pkgbuild ]] || aufruf

OK=0 FAIL=0 SKIP=0
ok() { OK=$((OK + 1)); echo "ok   $1"; }
fail() { FAIL=$((FAIL + 1)); echo "FAIL $1"; }
skip() { SKIP=$((SKIP + 1)); echo "SKIP $1"; }
ende() {
    echo "n10-install-test: $VARIANTE ok=$OK fail=$FAIL skip=$SKIP"
    [[ "$FAIL" -eq 0 ]]
    exit
}
abbruch() { fail "$1"; ende; }

TMP="$(mktemp -d "${TMPDIR:-/tmp}/lumen-n10-install.XXXXXX")" || { echo "mktemp scheitert" >&2; exit 1; }
INSTALLIERT=""
# shellcheck disable=SC2317  # per trap aufgerufen
aufraeumen() {
    case "$INSTALLIERT" in
        deb) sudo apt-get remove -y lumen >/dev/null 2>&1 || echo "WARNUNG: apt remove lumen scheitert" >&2 ;;
        pacman) sudo pacman -R --noconfirm lumen-bin >/dev/null 2>&1 || echo "WARNUNG: pacman -R lumen-bin scheitert" >&2 ;;
    esac
    rm -rf "$TMP"
}
trap aufraeumen EXIT
trap 'exit 130' INT TERM

# Quelle holen: Datei absolut machen oder URL laden.
holen() { # <datei-oder-url> -> Pfad auf stdout
    local q="$1" ziel
    if [[ "$q" == https://* || "$q" == http://* ]]; then
        ziel="$TMP/dl/${q##*/}"
        mkdir -p "$TMP/dl"
        curl -fsSL --proto '=https,http' -o "$ziel" "$q" || return 1
        printf '%s\n' "$ziel"
    else
        [[ -f "$q" ]] || return 1
        printf '%s/%s\n' "$(cd "$(dirname "$q")" && pwd)" "$(basename "$q")"
    fi
}

DATEI="$(holen "$QUELLE")" || abbruch "Quelle nicht lesbar: $QUELLE"
NAME="$(basename "$DATEI")"

# Erwartete Version aus Dateiname bzw. PKGBUILD.
case "$VARIANTE" in
    deb) [[ "$NAME" =~ ^lumen_([0-9][0-9A-Za-z.+-]*)_amd64\.deb$ ]] && V="${BASH_REMATCH[1]}" ;;
    appimage) [[ "$NAME" =~ ^Lumen-([0-9][0-9A-Za-z.+-]*)-x86_64\.AppImage$ ]] && V="${BASH_REMATCH[1]}" ;;
    pkgbuild) V="$(sed -n 's/^pkgver=//p' "$DATEI" | head -1)" ;;
esac
[[ -n "${V:-}" ]] || abbruch "Version nicht aus $NAME ablesbar"
echo "== $VARIANTE $NAME (Version $V)"

# --version
pruefe_version() { # <lumen>
    local aus
    aus="$("$1" --version 2>&1)"
    [[ "$aus" == "lumen $V" ]] && ok "--version = lumen $V" || fail "--version: [$aus]"
}

# .desktop per desktop-file-validate
pruefe_desktop() { # <datei>
    [[ -f "$1" ]] || { fail ".desktop fehlt: $1"; return; }
    if command -v desktop-file-validate >/dev/null 2>&1; then
        local aus
        if aus="$(desktop-file-validate "$1" 2>&1)" && [[ -z "$aus" ]]; then
            ok "desktop-file-validate $(basename "$1")"
        else
            fail "desktop-file-validate: $aus"
        fi
    else
        skip "desktop-file-validate (Werkzeug fehlt)"
    fi
}

# Katalog-Selbsttest ohne Fenster in frischen Ordnern.
pruefe_selbsttest() { # <lumen>
    local exe="$1" st="$TMP/st" ref voll=0 rc
    mkdir -p "$st/data" "$st/config" "$st/cache" "$st/tmp" "$st/cwd" "$st/ref"
    ref="$st/ref"
    local -a env_zusatz=()
    if [[ -n "${N10_RAW_DIR:-}" ]]; then
        local n
        for n in Nikon_D7100.NEF Sony_A7M3.ARW Nikon_1_S2_portrait.NEF Olympus_E-M5.ORF Canon_EOS_R.CR3; do
            [[ -f "$N10_RAW_DIR/$n" ]] || { fail "N10_RAW_DIR: $n fehlt"; return; }
        done
        cp "$N10_RAW_DIR/Nikon_D7100.NEF" "$N10_RAW_DIR/Sony_A7M3.ARW" "$ref/"
        mkdir -p "$st/karte/DCIM/100NIKON" "$st/watch"
        cp "$N10_RAW_DIR/Nikon_1_S2_portrait.NEF" "$N10_RAW_DIR/Olympus_E-M5.ORF" \
            "$N10_RAW_DIR/Canon_EOS_R.CR3" "$st/karte/DCIM/100NIKON/"
        local i
        for ((i = 1; i <= 1000; i++)); do
            : >"$st/watch/IMG_$(printf '%05d' "$i").JPG"
        done
        env_zusatz=("LUMEN_CARD_ROOTS=$st/karte" "LUMEN_SELFTEST_WATCH=$st/watch")
        voll=1
    fi
    local vorher
    vorher="$(cd "$ref" && sha256sum -- * 2>/dev/null)"
    echo "   Selbsttest ($([[ $voll == 1 ]] && echo voll || echo leerer Ordner)) ..."
    (cd "$st/cwd" && env LUMEN_SELFTEST_HEADLESS=1 LUMEN_DATA_DIR="$st/data" \
        LUMEN_CONFIG_DIR="$st/config" LUMEN_CACHE_DIR="$st/cache" TMPDIR="$st/tmp" \
        "${env_zusatz[@]}" "$exe" --selftest-catalog "$ref" >"$st/ausgabe.txt" 2>&1)
    rc=$?
    local json="$st/cwd/catalog-selftest.json"
    [[ -s "$json" ]] || { fail "catalog-selftest.json fehlt (Exit $rc)"; tail -20 "$st/ausgabe.txt"; return; }
    local schritte
    schritte="$(python3 -I -c 'import json,sys
for s in json.load(open(sys.argv[1]))["steps"]:
    print(s["name"], "ok" if s["ok"] else "FEHLER", s["detail"])' "$json")" \
        || { fail "catalog-selftest.json nicht lesbar"; return; }
    printf '     %s\n' "${schritte//$'\n'/$'\n'     }"
    grep -q '^katalog_anlegen ok' <<<"$schritte" && ok "Selbsttest katalog_anlegen" || fail "Selbsttest katalog_anlegen"
    if [[ "$voll" == 1 ]]; then
        [[ "$rc" -eq 0 ]] && ok "Selbsttest Exit 0" || fail "Selbsttest Exit $rc"
        local rot
        rot="$(awk '$2 != "ok" {print $1}' <<<"$schritte")"
        [[ -z "$rot" ]] && ok "Selbsttest alle Schritte ok" || fail "Selbsttest rote Schritte: $(tr '\n' ' ' <<<"$rot")"
        # Referenz-Ordner unveraendert bis auf das XMP, keine .lumen darin.
        local nachher
        nachher="$(cd "$ref" && sha256sum -- *.NEF *.ARW 2>/dev/null)"
        [[ "$vorher" == "$nachher" ]] && ok "Referenz-Ordner unveraendert" || fail "Referenz-Ordner veraendert"
        if find "$ref" -name '*.lumen' | grep -q .; then fail ".lumen im Referenz-Ordner"; else ok "keine .lumen im Referenz-Ordner"; fi
        if find "$st/karte" \( -name '*.lumen' -o -name '*.xmp' \) | grep -q .; then fail "Datei auf der Karte geschrieben"; else ok "Karte unberuehrt"; fi
    else
        echo "   (Exit $rc und die Schritte ab referenz_import sind ohne Korpus nicht gewertet)"
    fi
    [[ -d "$st/data" ]] && : >"$st/data/marker.txt"
}

case "$VARIANTE" in
    deb)
        command -v apt-get >/dev/null 2>&1 || abbruch "apt-get fehlt (nur Debian/Ubuntu)"
        dpkg -s lumen >/dev/null 2>&1 && abbruch "lumen ist schon installiert, Test braucht ein sauberes System"
        # Eigentlicher Beleg, dass Installieren/Entfernen nur Paketdateien anfasst: das Steuerarchiv
        # enthaelt keine Maintainer-Skripte (Spec: .deb ohne postinst usw.).
        if STEUER="$(dpkg-deb --ctrl-tarfile "$DATEI" | tar -t)"; then
            SKRIPTE="$(grep -E '(^|/)(preinst|postinst|prerm|postrm|config)$' <<<"$STEUER" || true)"
            [[ -z "$SKRIPTE" ]] && ok "keine Maintainer-Skripte" || abbruch "Maintainer-Skripte im .deb (nicht installiert): $(tr '\n' ' ' <<<"$SKRIPTE")"
        else
            abbruch "Steuerarchiv nicht lesbar"
        fi
        cp "$DATEI" "$TMP/$NAME"
        chmod 644 "$TMP/$NAME"
        chmod 755 "$TMP"
        INSTALLIERT=deb
        if sudo apt-get install -y "$TMP/$NAME" >"$TMP/apt.log" 2>&1; then
            ok "apt install"
        else
            tail -20 "$TMP/apt.log"
            abbruch "apt install scheitert"
        fi
        [[ "$(dpkg-query -W -f '${Version}' lumen 2>/dev/null)" == "$V" ]] && ok "dpkg Version $V" || fail "dpkg Version"
        [[ -x /usr/bin/lumen ]] && ok "/usr/bin/lumen" || fail "/usr/bin/lumen fehlt"
        [[ -s /usr/share/icons/hicolor/256x256/apps/lumen.png ]] && ok "Icon hicolor 256" || fail "Icon hicolor 256 fehlt"
        [[ -s /usr/share/icons/hicolor/scalable/apps/lumen.svg ]] && ok "Icon scalable" || fail "Icon scalable fehlt"
        [[ -s /usr/share/doc/lumen/copyright && -s /usr/share/doc/lumen/SOURCE ]] && ok "copyright + SOURCE" || fail "copyright/SOURCE fehlt"
        pruefe_desktop /usr/share/applications/lumen.desktop
        pruefe_version /usr/bin/lumen
        pruefe_selbsttest /usr/bin/lumen
        if sudo apt-get remove -y lumen >"$TMP/apt-rm.log" 2>&1; then
            INSTALLIERT=""
            ok "apt remove"
        else
            tail -20 "$TMP/apt-rm.log"
            fail "apt remove scheitert"
        fi
        [[ ! -e /usr/bin/lumen ]] && ok "/usr/bin/lumen entfernt" || fail "/usr/bin/lumen noch da"
        [[ ! -e /usr/share/applications/lumen.desktop ]] && ok ".desktop entfernt" || fail ".desktop noch da"
        # Der Marker liegt in einem Temp-Ordner, den apt nie anfasst: die Pruefung dokumentiert nur das
        # Versprechen an die Nutzerin; der Beleg ist die Pruefung auf Maintainer-Skripte oben.
        [[ -f "$TMP/st/data/marker.txt" ]] && ok "Datenordner nach remove unveraendert" || fail "Datenordner/Marker weg"
        ;;
    appimage)
        cp "$DATEI" "$TMP/$NAME"
        chmod 755 "$TMP/$NAME"
        pruefe_version "$TMP/$NAME"
        (cd "$TMP" && "./$NAME" --appimage-extract >/dev/null 2>&1) || fail "--appimage-extract scheitert"
        pruefe_desktop "$TMP/squashfs-root/lumen.desktop"
        [[ -s "$TMP/squashfs-root/usr/lib/libgomp.so.1" ]] && ok "libgomp.so.1 gebuendelt" || fail "libgomp.so.1 fehlt"
        D="$TMP/squashfs-root/usr/share/doc"
        [[ -s "$D/libgomp1/copyright" && -s "$D/libgomp1/GPL-3" ]] && ok "libgomp-Lizenz (doc/libgomp1)" || fail "libgomp-Lizenz fehlt (doc/libgomp1)"
        [[ -s "$D/lumen/libgomp1-copyright" && -s "$D/lumen/libgomp1-GPL-3" ]] && ok "libgomp-Lizenz im Lizenzbuendel" || fail "libgomp-Lizenz fehlt im Lizenzbuendel"
        if grep -q '^libgomp\.so\.1 .*launchpad\.net/ubuntu/+source/' "$D/lumen/SOURCE" 2>/dev/null; then
            ok "SOURCE nennt libgomp-Quelle"
            grep '^libgomp' "$D/lumen/SOURCE"
        else
            fail "SOURCE ohne libgomp-Quelle"
        fi
        rm -rf "$TMP/squashfs-root"
        pruefe_selbsttest "$TMP/$NAME"
        ;;
    pkgbuild)
        command -v makepkg >/dev/null 2>&1 || abbruch "makepkg fehlt (nur Arch)"
        B="$TMP/build"
        mkdir -p "$B"
        cp "$DATEI" "$B/PKGBUILD"
        if [[ -n "$LOKALES_DEB" ]]; then
            [[ -f "$LOKALES_DEB" ]] || abbruch "lokales .deb fehlt: $LOKALES_DEB"
            DEBNAME="$(basename "$LOKALES_DEB")"
            [[ "$DEBNAME" == "lumen_${V}_amd64.deb" ]] || abbruch "lokales .deb passt nicht zu pkgver $V: $DEBNAME"
            cp "$LOKALES_DEB" "$B/$DEBNAME"
            # source auf die lokale Datei; makepkg findet sie im Startordner und prueft sha256sums.
            sed -i "s|^source=.*|source=(\"$DEBNAME\")|" "$B/PKGBUILD"
            grep -qx "source=(\"$DEBNAME\")" "$B/PKGBUILD" || abbruch "source nicht umgeschrieben"
        fi
        if [[ "${N10_MAKEPKG_INSTALL:-1}" == 0 ]]; then
            MAKEPKG=(makepkg -f --noconfirm)
        else
            MAKEPKG=(makepkg -si --noconfirm)
        fi
        echo "   ${MAKEPKG[*]} ..."
        if (cd "$B" && PKGDEST="$B" "${MAKEPKG[@]}") >"$TMP/makepkg.log" 2>&1; then
            ok "${MAKEPKG[*]}"
        else
            tail -30 "$TMP/makepkg.log"
            abbruch "makepkg scheitert"
        fi
        [[ "${N10_MAKEPKG_INSTALL:-1}" == 0 ]] || INSTALLIERT=pacman
        PKG="$(find "$B" -maxdepth 1 -name "lumen-bin-${V}-*-x86_64.pkg.tar.*" ! -name '*.sig' | head -1)"
        [[ -n "$PKG" ]] && ok "Paket $(basename "$PKG")" || abbruch "kein Paket lumen-bin-$V gefunden"
        LISTE="$(pacman -Qlp "$PKG" 2>&1)" || fail "pacman -Qlp scheitert"
        FREMD="$(awk '{print $2}' <<<"$LISTE" | grep -v '^/usr/' || true)"
        [[ -z "$FREMD" ]] && ok "pacman -Qlp: alles unter usr/ ($(wc -l <<<"$LISTE") Eintraege)" || fail "Dateien ausserhalb usr/: $FREMD"
        grep -q ' /usr/bin/lumen$' <<<"$LISTE" && ok "Paket enthaelt usr/bin/lumen" || fail "usr/bin/lumen fehlt im Paket"
        if command -v namcap >/dev/null 2>&1; then
            echo "   namcap (nur Bericht):"
            namcap "$B/PKGBUILD" 2>&1 | sed 's/^/     /'
            namcap "$PKG" 2>&1 | sed 's/^/     /'
        else
            skip "namcap (Werkzeug fehlt)"
        fi
        if [[ "$INSTALLIERT" == pacman ]]; then
            ROOT=""
        else
            ROOT="$TMP/root"
            mkdir -p "$ROOT"
            bsdtar -xf "$PKG" -C "$ROOT" || fail "Paket nicht entpackbar"
        fi
        pruefe_desktop "$ROOT/usr/share/applications/lumen.desktop"
        pruefe_version "$ROOT/usr/bin/lumen"
        pruefe_selbsttest "$ROOT/usr/bin/lumen"
        if [[ "$INSTALLIERT" == pacman ]]; then
            if sudo pacman -R --noconfirm lumen-bin >"$TMP/pacman-rm.log" 2>&1; then
                INSTALLIERT=""
                ok "pacman -R lumen-bin"
            else
                fail "pacman -R scheitert"
            fi
            [[ ! -e /usr/bin/lumen ]] && ok "/usr/bin/lumen entfernt" || fail "/usr/bin/lumen noch da"
        fi
        ;;
esac
ende
