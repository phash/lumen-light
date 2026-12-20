#!/usr/bin/env bash
# Linux-Pakete (N10 Task 9): AppImage und .deb aus einem Binary, gebaut in ubuntu:22.04.
#   release-linux.sh <out-dir>
# Legt Lumen-<v>-x86_64.AppImage und lumen_<v>_amd64.deb in <out-dir> ab und druckt je Datei
# `name size sha256`. Jede verletzte Pruefung bricht mit Meldung ab.
# Host: docker, cargo-about (Lizenzbuendel, siehe release-common.sh). Der Build laeuft im
# Container (`docker run --rm`), target/ und Registry-Cache liegen im Volume lumen-release-target.
# Intern: `release-linux.sh --in-container` (nur im Container).
set -euo pipefail

HIER="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=release-common.sh disable=SC1091
source "$HIER/release-common.sh"

# appimagetool und Typ-2-Laufzeit (statisch, braucht kein libfuse2), gepinnt.
APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
APPIMAGE_RUNTIME_URL="https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64"
APPIMAGE_RUNTIME_SHA256="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"

GLIBC_MAX="GLIBC_2.35"
VOLUME="lumen-release-target"
# Spec-Startliste der Depends (Paketnamen); jede muss in der fertigen Liste stehen.
SPEC_DEPENDS="libc6 libgomp1 libdbus-1-3 libvulkan1 libxkbcommon0"
# Per dlopen geladen, darum fuer dpkg-shlibdeps unsichtbar: Vulkan-Loader (wgpu) und
# xkbcommon (winit). Grafiktreiber sind keine Abhaengigkeit.
DLOPEN_DEPENDS="libvulkan1, libxkbcommon0"
ICON_SIZES="16 32 48 64 128 256 512"

die() { echo "release-linux: $*" >&2; exit 1; }

# ---------------------------------------------------------------- im Container
in_container() {
    # Pakete entstehen unter $pkg und gehen erst nach allen Pruefungen nach /out.
    local v="$LUMEN_VERSION" w=/work bin out=/out pkg=/work/pkg
    local deb="lumen_${v}_amd64.deb" app="Lumen-${v}-x86_64.AppImage"
    [[ -d /stage/licenses ]] || die "Lizenzbuendel fehlt"
    mkdir -p "$w" "$pkg"

    echo "== cargo build --release (Rust $(rustc --version))"
    (cd /src/desktop && cargo build --release --locked -p lumen)
    bin="$w/lumen"
    cp "$CARGO_TARGET_DIR/release/lumen" "$bin"
    strip "$bin"

    echo "== Pruefungen am Binary"
    local hoch
    hoch="$(objdump -T "$bin" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)"
    [[ -n "$hoch" ]] || die "keine GLIBC-Symbole gefunden"
    echo "hoechstes GLIBC: $hoch"
    [[ "$(printf '%s\n%s\n' "$hoch" "$GLIBC_MAX" | sort -V | tail -1)" == "$GLIBC_MAX" ]] \
        || die "Binary verlangt $hoch > $GLIBC_MAX"
    if ldd "$bin" | grep -q 'not found'; then
        ldd "$bin" >&2
        die "ldd: fehlende Bibliothek"
    fi
    ldd "$bin"
    [[ "$("$bin" --version)" == "lumen $v" ]] || die "lumen --version: $("$bin" --version)"

    echo "== .desktop"
    write_desktop_entry "$w/lumen.desktop"
    desktop-file-validate "$w/lumen.desktop" || die "desktop-file-validate"
    echo "desktop-file-validate: ok"

    # Gemeinsamer usr/-Baum fuer .deb und AppImage.
    local usr="$w/usr" n
    install -Dm0755 "$bin" "$usr/bin/lumen"
    install -Dm0644 "$w/lumen.desktop" "$usr/share/applications/lumen.desktop"
    for n in $ICON_SIZES; do
        install -Dm0644 "/src/desktop/packaging/icons/lumen-$n.png" \
            "$usr/share/icons/hicolor/${n}x${n}/apps/lumen.png"
    done
    install -Dm0644 /src/desktop/packaging/icons/lumen.svg "$usr/share/icons/hicolor/scalable/apps/lumen.svg"
    mkdir -p "$usr/share/doc/lumen"
    cp -r /stage/licenses/. "$usr/share/doc/lumen/"
    chmod -R u=rwX,go=rX "$usr/share/doc/lumen"

    echo "== .deb"
    local root="$w/deb" sh dep
    mkdir -p "$root/DEBIAN"
    cp -a "$usr" "$root/usr"
    install -m0644 /src/desktop/packaging/linux/copyright "$root/usr/share/doc/lumen/copyright"
    # dpkg-shlibdeps braucht ein debian/control im Arbeitsordner.
    mkdir -p "$w/shlib/debian"
    printf 'Source: lumen\n\nPackage: lumen\nArchitecture: amd64\n' >"$w/shlib/debian/control"
    sh="$(cd "$w/shlib" && dpkg-shlibdeps -O "$root/usr/bin/lumen")"
    sh="${sh#shlibs:Depends=}"
    [[ -n "$sh" ]] || die "dpkg-shlibdeps lieferte nichts"
    echo "dpkg-shlibdeps: $sh"
    dep="$sh"
    local d
    IFS=',' read -ra extra <<<"$DLOPEN_DEPENDS"
    for d in "${extra[@]}"; do
        d="${d# }"
        [[ ", $dep," == *", ${d%% *}"[,\ ]* ]] || dep="$dep, $d"
    done
    for d in $SPEC_DEPENDS; do
        [[ ", $dep," == *", $d"[,\ ]* ]] || die "Depends ohne $d (Spec-Startliste): $dep"
    done
    echo "Depends: $dep"
    sed -e "s/@VERSION@/$v/" -e "s/@DEPENDS@/$dep/" \
        -e "s/@INSTALLED_SIZE@/$(du -sk --apparent-size "$root/usr" | cut -f1)/" \
        /src/desktop/packaging/linux/deb-control.in >"$root/DEBIAN/control"
    grep -q '@[A-Z_]*@' "$root/DEBIAN/control" && die "Platzhalter in control"
    chmod 0644 "$root/DEBIAN/control"
    dpkg-deb --root-owner-group --build "$root" "$pkg/$deb"
    dpkg-deb --info "$pkg/$deb"
    dpkg-deb --contents "$pkg/$deb" | tee "$w/deb-contents.txt"
    if awk '{print $6}' "$w/deb-contents.txt" | grep -v -e '^\./$' -e '^\./usr/'; then
        die ".deb enthaelt Dateien ausserhalb von usr/"
    fi
    mkdir -p "$w/deb-x"
    dpkg-deb -x "$pkg/$deb" "$w/deb-x"
    [[ "$("$w/deb-x/usr/bin/lumen" --version)" == "lumen $v" ]] || die "--version aus entpacktem .deb"

    echo "== AppImage"
    local ad="$w/Lumen.AppDir" gomp
    mkdir -p "$ad"
    cp -a "$usr" "$ad/usr"
    install -m0755 /src/desktop/packaging/linux/AppRun "$ad/AppRun"
    install -m0644 "$w/lumen.desktop" "$ad/lumen.desktop"
    install -m0644 /src/desktop/packaging/icons/lumen-256.png "$ad/lumen.png"
    ln -s lumen.png "$ad/.DirIcon"
    gomp="$(ldd "$bin" | awk '$1 == "libgomp.so.1" {print $3}')"
    [[ -f "$gomp" ]] || die "libgomp.so.1 nicht gefunden"
    install -Dm0644 "$(readlink -f "$gomp")" "$ad/usr/lib/libgomp.so.1"
    # libgomp (GPL-3.0-or-later WITH GCC-exception-3.1) wird mitverteilt: Lizenz + Quelle dazu
    # (nur AppImage; das .deb haengt von libgomp1 ab). Ubuntu-Copyright verweist fuer den
    # GPL-Text auf common-licenses, darum GPL-3 mitkopieren.
    local gsrc gpkg gver
    gpkg="$(dpkg -S "$(readlink -f "$gomp")" | head -1 | cut -d: -f1)"
    [[ "$gpkg" == libgomp1 ]] || die "libgomp.so.1 gehoert zu '$gpkg', nicht libgomp1"
    gsrc="$(dpkg-query -W -f='${source:Package} ${source:Version}' libgomp1)"
    read -r gpkg gver <<<"$gsrc"
    [[ -n "$gpkg" && -n "$gver" ]] || die "Quellpaket von libgomp1 unbekannt: $gsrc"
    [[ -s /usr/share/doc/libgomp1/copyright ]] || die "/usr/share/doc/libgomp1/copyright fehlt"
    [[ -s /usr/share/common-licenses/GPL-3 ]] || die "/usr/share/common-licenses/GPL-3 fehlt"
    install -Dm0644 /usr/share/doc/libgomp1/copyright "$ad/usr/share/doc/libgomp1/copyright"
    install -Dm0644 /usr/share/common-licenses/GPL-3 "$ad/usr/share/doc/libgomp1/GPL-3"
    install -m0644 /usr/share/doc/libgomp1/copyright "$ad/usr/share/doc/lumen/libgomp1-copyright"
    install -m0644 /usr/share/common-licenses/GPL-3 "$ad/usr/share/doc/lumen/libgomp1-GPL-3"
    printf 'libgomp.so.1 (GPL-3.0-or-later WITH GCC-exception-3.1) from Ubuntu 22.04 package libgomp1, source package %s %s: https://launchpad.net/ubuntu/+source/%s/%s\n' \
        "$gpkg" "$gver" "$gpkg" "$gver" >>"$ad/usr/share/doc/lumen/SOURCE"
    echo "libgomp-Quelle: $gpkg $gver"
    ARCH=x86_64 /opt/appimage/appimagetool --appimage-extract-and-run \
        --runtime-file /opt/appimage/runtime-x86_64 --no-appstream "$ad" "$pkg/$app"
    [[ "$("$pkg/$app" --appimage-extract-and-run --version)" == "lumen $v" ]] \
        || die "--version aus AppImage"
    echo "AppImage --version: ok"
    mkdir -p "$w/app-x"
    (cd "$w/app-x" && "$pkg/$app" --appimage-extract >/dev/null) || die "AppImage --appimage-extract"
    [[ -s "$w/app-x/squashfs-root/.DirIcon" ]] \
        || die ".DirIcon fehlt im AppImage"
    ls -la "$w/app-x/squashfs-root/.DirIcon"
    local sq="$w/app-x/squashfs-root/usr/share/doc" lf
    for lf in libgomp1/copyright libgomp1/GPL-3 lumen/libgomp1-copyright lumen/libgomp1-GPL-3; do
        [[ -s "$sq/$lf" ]] || die "$lf fehlt im AppImage"
    done
    grep -q '^libgomp\.so\.1 .*launchpad\.net/ubuntu/+source/' "$sq/lumen/SOURCE" \
        || die "SOURCE ohne libgomp-Zeile im AppImage"
    if grep -q 'libgomp' "$usr/share/doc/lumen/SOURCE"; then
        die "libgomp-Zeile im gemeinsamen usr/ (.deb)"
    fi
    echo "libgomp-Lizenz + SOURCE im AppImage: ok"

    # Alles geprueft: mit Host-Besitzer unter Temp-Namen kopieren, dann umbenennen.
    local f m
    for f in "$deb" "$app"; do
        m=0644
        [[ "$f" == "$app" ]] && m=0755
        install -o "$HOST_UID" -g "$HOST_GID" -m "$m" "$pkg/$f" "$out/.$f.tmp" || die "Kopieren nach $out"
        mv -n "$out/.$f.tmp" "$out/$f" || die "Umbenennen $f"
        [[ ! -e "$out/.$f.tmp" ]] || die "$out/$f gibt es schon"
    done
}

if [[ "${1:-}" == "--in-container" ]]; then
    in_container
    exit 0
fi

# ---------------------------------------------------------------- Host
[[ $# -eq 1 ]] || { echo "Aufruf: release-linux.sh <out-dir>" >&2; exit 2; }
start=$SECONDS
v="$(release_version)"
[[ -n "$v" ]] || die "Version nicht gefunden"
mkdir -p "$1"
OUT="$(cd "$1" && pwd)"
DEB="lumen_${v}_amd64.deb"
APP="Lumen-${v}-x86_64.AppImage"
for f in "$DEB" "$APP"; do
    [[ ! -e "$OUT/$f" ]] || die "$OUT/$f gibt es schon (wird nie ueberschrieben)"
done

command -v docker >/dev/null || die "docker fehlt"
[[ "$(cargo about --version 2>/dev/null)" == "cargo-about $CARGO_ABOUT_VERSION" ]] \
    || die "cargo-about $CARGO_ABOUT_VERSION fehlt"
[[ -f "$_RC_DESKTOP/crates/libraw-sys/vendor/LibRaw/libraw/libraw.h" ]] \
    || die "LibRaw-Submodule fehlt (git submodule update --init)"
CHANNEL="${LUMEN_RUST_CHANNEL:-$(awk -F'"' '/^channel[[:space:]]*=/ {print $2; exit}' "$_RC_DESKTOP/rust-toolchain.toml")}"
[[ -n "$CHANNEL" ]] || die "Rust-Kanal nicht gefunden"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
echo "== Lizenzbuendel (Host, cargo-about $CARGO_ABOUT_VERSION)"
write_licenses "$STAGE/licenses" linux || die "write_licenses"

IMAGE="lumen-release-linux:$CHANNEL"
echo "== Image $IMAGE"
docker build -t "$IMAGE" \
    --build-arg "RUST_CHANNEL=$CHANNEL" \
    --build-arg "APPIMAGETOOL_URL=$APPIMAGETOOL_URL" \
    --build-arg "APPIMAGETOOL_SHA256=$APPIMAGETOOL_SHA256" \
    --build-arg "APPIMAGE_RUNTIME_URL=$APPIMAGE_RUNTIME_URL" \
    --build-arg "APPIMAGE_RUNTIME_SHA256=$APPIMAGE_RUNTIME_SHA256" \
    "$_RC_DESKTOP/packaging/linux"

docker run --rm \
    -v "$_RC_ROOT:/src:ro" \
    -v "$VOLUME:/build" \
    -v "$STAGE:/stage:ro" \
    -v "$OUT:/out" \
    -e "LUMEN_VERSION=$v" -e "HOST_UID=$(id -u)" -e "HOST_GID=$(id -g)" \
    "$IMAGE" bash /src/desktop/scripts/release-linux.sh --in-container

echo "== Ergebnis ($((SECONDS - start)) s)"
for f in "$APP" "$DEB"; do
    [[ -s "$OUT/$f" ]] || die "$f fehlt"
    printf '%s %s %s\n' "$f" "$(stat -c %s "$OUT/$f")" "$(sha256sum "$OUT/$f" | cut -d' ' -f1)"
done
