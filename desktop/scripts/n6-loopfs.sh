#!/usr/bin/env bash
# N6 Task 17: kleines ext4-Dateisystem fuer die Tests `platte_voll`
# (lumen-catalog) und `platte_voll_temp_weg` (lumen-export).
# 64 MiB Loop-Abbild in einem eigenen `mktemp -d`-Ordner (0700, nur der
# Aufrufer kann dort etwas anlegen; Review r1 EB-9: frueher festes
# /tmp/n6-loop, ein fremder Nutzer konnte die Geraetedatei vorab anlegen),
# eingehaengt an <ordner>/mnt und dem Aufrufer gehoerend; sudo nur fuer
# losetup/mount/umount/chown.
#
# Aufruf (auf testbox, aus desktop/):
#   ordner="$(scripts/n6-loopfs.sh up)"    # stdout: der Ordner
#   scripts/n6-loopfs.sh down "$ordner"
set -euo pipefail

# Teilfehler in `up` (Review r2 EXPORTBENCH-4): der Aufrufer bekommt keinen
# Ordner und kann nicht `down` rufen, also raeumt `up` selbst auf (eigenes
# Geraet abhaengen, Ordner weg).
up_aufraeumen() {
    if [ -n "${mnt:-}" ] && mountpoint -q "$mnt" 2>/dev/null; then
        sudo umount "$mnt" || true
    fi
    if [ -n "${dev:-}" ]; then
        sudo losetup -d "$dev" || true
    fi
    if [ -n "${basis:-}" ]; then
        rm -rf "$basis"
    fi
    echo "[n6-loopfs] up gescheitert, aufgeraeumt" >&2
}

up() {
    basis="$(mktemp -d "${TMPDIR:-/tmp}/n6-loop.XXXXXXXX")"
    dev=""
    mnt=""
    trap up_aufraeumen ERR
    abbild="$basis/fs.img"
    mnt="$basis/mnt"
    mkdir "$mnt"
    truncate -s 64M "$abbild"
    mkfs.ext4 -q -F -m 0 "$abbild"
    dev="$(sudo losetup --find --show "$abbild")"
    printf '%s\n' "$dev" >"$basis/dev"
    sudo mount "$dev" "$mnt"
    sudo chown "$(id -u):$(id -g)" "$mnt"
    trap - ERR
    echo "[n6-loopfs] $mnt auf $dev" >&2
    printf '%s\n' "$basis"
}

down() {
    basis="${1:?Aufruf: n6-loopfs.sh down <ordner>}"
    # Nur einen Ordner, den `up` angelegt hat: eigener Besitz, kein Symlink.
    if [ -L "$basis" ] || [ ! -d "$basis" ] || [ ! -O "$basis" ]; then
        echo "[n6-loopfs] $basis ist kein eigener Ordner, nichts getan" >&2
        exit 1
    fi
    mnt="$basis/mnt"
    if mountpoint -q "$mnt" 2>/dev/null; then
        sudo umount "$mnt"
    fi
    if [ -f "$basis/dev" ]; then
        dev="$(cat "$basis/dev")"
        # Nur das Geraet abhaengen, das wirklich unser Abbild traegt.
        if sudo losetup -j "$basis/fs.img" | grep -q "^$dev:"; then
            sudo losetup -d "$dev"
        fi
    fi
    rm -rf "$basis"
}

case "${1:-}" in
    up) up ;;
    down) down "${2:-}" ;;
    *)
        echo "Aufruf: scripts/n6-loopfs.sh up | down <ordner>" >&2
        exit 2
        ;;
esac
