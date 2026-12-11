#!/usr/bin/env bash
# N6 Task 17: kleines ext4-Dateisystem fuer den Test `platte_voll`.
# 64 MiB Loop-Abbild unter /tmp/n6-loop, eingehaengt an /tmp/n6-loop/mnt
# und dem Aufrufer gehoerend; sudo nur fuer losetup/mount/umount/chown.
#
# Aufruf (auf testbox, aus desktop/):
#   scripts/n6-loopfs.sh up|down
set -euo pipefail

basis=/tmp/n6-loop
abbild="$basis/fs.img"
mnt="$basis/mnt"
devdatei="$basis/dev"

up() {
    down
    mkdir -p "$mnt"
    truncate -s 64M "$abbild"
    mkfs.ext4 -q -F -m 0 "$abbild"
    dev="$(sudo losetup --find --show "$abbild")"
    printf '%s\n' "$dev" >"$devdatei"
    sudo mount "$dev" "$mnt"
    sudo chown "$(id -u):$(id -g)" "$mnt"
    echo "[n6-loopfs] $mnt auf $dev"
}

down() {
    if mountpoint -q "$mnt" 2>/dev/null; then
        sudo umount "$mnt"
    fi
    if [ -f "$devdatei" ]; then
        dev="$(cat "$devdatei")"
        if sudo losetup "$dev" >/dev/null 2>&1; then
            sudo losetup -d "$dev"
        fi
    fi
    rm -rf "$basis"
}

case "${1:-}" in
    up) up ;;
    down) down ;;
    *)
        echo "Aufruf: scripts/n6-loopfs.sh up|down" >&2
        exit 2
        ;;
esac
