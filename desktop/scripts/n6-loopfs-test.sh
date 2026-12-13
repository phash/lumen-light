#!/usr/bin/env bash
# Review r2 EXPORTBENCH-4: `n6-loopfs.sh up` raeumt bei Teilfehler selbst
# auf. Fake-sudo/-losetup/-mount im PATH, `mount` scheitert: danach kein
# `n6-loop.*`-Ordner mehr und das eigene Loop-Geraet abgehaengt.
#
# Aufruf (aus desktop/, ohne Root): scripts/n6-loopfs-test.sh
set -euo pipefail

hier="$(cd "$(dirname "$0")" && pwd)"
arbeit="$(mktemp -d)"
trap 'rm -rf "$arbeit"' EXIT
fake="$arbeit/bin"
tmp="$arbeit/tmp"
mkdir "$fake" "$tmp"
log="$arbeit/log"
: >"$log"

schreibe() {
    printf '%s\n' "#!/usr/bin/env bash" "$2" >"$fake/$1"
    chmod +x "$fake/$1"
}
schreibe sudo 'exec "$@"'
schreibe mkfs.ext4 'exit 0'
schreibe mountpoint 'exit 1'
schreibe umount "echo \"umount \$*\" >>'$log'"
schreibe chown 'exit 0'
schreibe mount "echo \"mount \$*\" >>'$log'; exit 1"
schreibe losetup "case \"\$1\" in
    --find) echo /dev/loop99 ;;
    -d) echo \"detach \$2\" >>'$log' ;;
    -j) echo '/dev/loop99: []: (x)' ;;
esac"

fehler=0
if PATH="$fake:$PATH" TMPDIR="$tmp" "$hier/n6-loopfs.sh" up >"$arbeit/out" 2>/dev/null; then
    echo "FAIL: up meldet Erfolg trotz mount-Fehler" >&2
    fehler=1
fi
if [ -s "$arbeit/out" ]; then
    echo "FAIL: up gab trotz Fehler einen Ordner aus" >&2
    fehler=1
fi
if compgen -G "$tmp/n6-loop.*" >/dev/null; then
    echo "FAIL: n6-loop.*-Ordner liegt noch in $tmp" >&2
    fehler=1
fi
if ! grep -qx 'detach /dev/loop99' "$log"; then
    echo "FAIL: Loop-Geraet nicht abgehaengt (log: $(tr '\n' ';' <"$log"))" >&2
    fehler=1
fi
if [ "$fehler" -eq 0 ]; then
    echo "ok n6-loopfs-test"
fi
exit "$fehler"
