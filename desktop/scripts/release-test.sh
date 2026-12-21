#!/usr/bin/env bash
# shellcheck disable=SC2015  # A && ok || fail: ok() scheitert nie
# Test fuer release.sh build und publish (N10 Task 11/12). Ohne Netz, ohne Docker: Paket-Skripte sind Fakes.
# Braucht git, python3, node (>= 24) und sha256sum.
set -uo pipefail
HIER="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=release-common.sh disable=SC1091
source "$HIER/release-common.sh"
RELEASE="$HIER/release.sh"
V="$(release_version)"

OK=0 FAIL=0
ok() { OK=$((OK + 1)); echo "ok   $1"; }
fail() { FAIL=$((FAIL + 1)); echo "FAIL $1"; }

TMP="$(mktemp -d)"
SRV_PID=""
trap '[[ -z "$SRV_PID" ]] || kill "$SRV_PID" 2>/dev/null; rm -rf "$TMP"' EXIT

# Fakes: schreiben Dummy-Dateien in das erste Argument.
cat >"$TMP/fake-linux.sh" <<FAKE
#!/usr/bin/env bash
printf 'appimage-dummy' >"\$1/Lumen-${V}-x86_64.AppImage"
printf 'deb-dummy' >"\$1/lumen_${V}_amd64.deb"
FAKE
cat >"$TMP/fake-windows.sh" <<FAKE
#!/usr/bin/env bash
printf 'nsis-dummy' >"\$1/Lumen-${V}-setup.exe"
FAKE
chmod +x "$TMP/fake-linux.sh" "$TMP/fake-windows.sh"

export RELEASE_LINUX_CMD="$TMP/fake-linux.sh" RELEASE_WINDOWS_CMD="$TMP/fake-windows.sh"
unset RELEASE_ALLOW_BRANCH

# Neues Temp-Repo mit origin (Bare). Gibt den Pfad aus.
neues_repo() { # <name>
    local r="$TMP/$1"
    git init -q --bare "$TMP/$1.git"
    git init -q -b main "$r"
    git -C "$r" config user.email t@example.invalid
    git -C "$r" config user.name Test
    git -C "$r" remote add origin "$TMP/$1.git"
    echo a >"$r/a.txt"
    echo "dist/" >"$r/.gitignore"
    git -C "$r" add a.txt .gitignore
    git -C "$r" commit -q -m eins
    git -C "$r" push -q origin main
    printf '%s' "$r"
}

lauf() { # <repo> [args...]  (Ausgabe in $TMP/out.txt)
    local r="$1"; shift
    RELEASE_REPO="$r" bash "$RELEASE" build "$@" >"$TMP/out.txt" 2>&1
}

# --- schmutziger Baum
R="$(neues_repo schmutzig)"
echo b >"$R/b.txt"
lauf "$R" && fail "schmutziger Baum bricht ab" || ok "schmutziger Baum bricht ab"
[[ ! -e "$R/dist/release-$V" ]] && ok "schmutziger Baum legt nichts an" || fail "schmutziger Baum legt nichts an"

# --- .superpowers und .claude stoeren nicht
R="$(neues_repo ignoriert)"
mkdir -p "$R/.superpowers/x" "$R/.claude"
echo x >"$R/.superpowers/x/y" && echo x >"$R/.claude/z"
lauf "$R" && ok ".superpowers/.claude gelten als sauber" || { fail ".superpowers/.claude gelten als sauber"; cat "$TMP/out.txt"; }

# --- Commit nicht auf origin/main
R="$(neues_repo abseits)"
echo c >"$R/c.txt"
git -C "$R" add c.txt
git -C "$R" commit -q -m lokal
lauf "$R" && fail "Commit nicht auf origin/main bricht ab" || ok "Commit nicht auf origin/main bricht ab"
[[ ! -e "$R/dist/release-$V" ]] && ok "abseits legt nichts an" || fail "abseits legt nichts an"

# --- RELEASE_ALLOW_BRANCH schreibt PARTIAL
RELEASE_ALLOW_BRANCH=1 lauf "$R" && ok "ALLOW_BRANCH baut" || { fail "ALLOW_BRANCH baut"; cat "$TMP/out.txt"; }
[[ -f "$R/dist/release-$V/PARTIAL" ]] && ok "ALLOW_BRANCH schreibt PARTIAL" || fail "ALLOW_BRANCH schreibt PARTIAL"

# --- Erfolg
R="$(neues_repo erfolg)"
lauf "$R" && ok "Erfolg: Lauf Exit 0" || { fail "Erfolg: Lauf Exit 0"; cat "$TMP/out.txt"; }
D="$R/dist/release-$V"
[[ -f "$D/releases.json" ]] && ok "releases.json da" || fail "releases.json da"
node "$HIER/../../frontend/scripts/check-releases.mjs" "$D/releases.json" "$D" >/dev/null 2>&1 \
    && ok "releases.json gueltig" || fail "releases.json gueltig"
(cd "$D" && sha256sum -c SHA256SUMS >/dev/null 2>&1) && ok "SHA256SUMS stimmt" || fail "SHA256SUMS stimmt"
[[ "$(wc -l <"$D/SHA256SUMS")" == 3 ]] && ok "SHA256SUMS hat drei Zeilen" || fail "SHA256SUMS hat drei Zeilen"
DEB_SHA="$(sha256sum "$D/lumen_${V}_amd64.deb" | cut -d' ' -f1)"
grep -q "^sha256sums=('$DEB_SHA')" "$D/PKGBUILD" && ok "PKGBUILD mit deb-SHA" || fail "PKGBUILD mit deb-SHA"
grep -q "^pkgver=$V\$" "$D/PKGBUILD" && ok "PKGBUILD mit Version" || fail "PKGBUILD mit Version"
grep -q "^pkgname=lumen-bin\$" "$D/PKGBUILD" && ok "PKGBUILD pkgname" || fail "PKGBUILD pkgname"
grep -q "downloads/lumen_${V}_amd64.deb\"" "$D/PKGBUILD" && ok "PKGBUILD source" || fail "PKGBUILD source"
! grep -q '@[A-Z_0-9]*@' "$D/PKGBUILD" && ok "PKGBUILD ohne Platzhalter" || fail "PKGBUILD ohne Platzhalter"
[[ "$(cat "$D/COMMIT")" == "$(git -C "$R" rev-parse HEAD)" ]] && ok "COMMIT ist HEAD" || fail "COMMIT ist HEAD"
[[ ! -e "$D/PARTIAL" ]] && ok "kein PARTIAL im Normalfall" || fail "kein PARTIAL im Normalfall"
python3 - "$D/releases.json" "$V" <<'PY' && ok "Reihenfolge appimage, deb, nsis" || fail "Reihenfolge appimage, deb, nsis"
import json, sys
j = json.load(open(sys.argv[1]))
assert [f["kind"] for f in j["files"]] == ["appimage", "deb", "nsis"]
assert j["version"] == sys.argv[2]
PY
cp "$D/releases.json" "$TMP/beispiel-releases.json"

# --- zweiter Lauf
lauf "$R" && fail "zweiter Lauf bricht ab" || ok "zweiter Lauf bricht ab"
grep -q "gibt es schon" "$TMP/out.txt" && ok "zweiter Lauf nennt den Grund" || fail "zweiter Lauf nennt den Grund"

# --- skip-windows
R="$(neues_repo ohnewin)"
lauf "$R" --skip-windows && ok "skip-windows baut" || { fail "skip-windows baut"; cat "$TMP/out.txt"; }
D="$R/dist/release-$V"
[[ -f "$D/PARTIAL" ]] && ok "skip-windows schreibt PARTIAL" || fail "skip-windows schreibt PARTIAL"
[[ ! -e "$D/Lumen-${V}-setup.exe" ]] && ok "skip-windows ohne Installer" || fail "skip-windows ohne Installer"

# --- Fehler im Paketbau hinterlaesst nichts
R="$(neues_repo kaputt)"
RELEASE_LINUX_CMD=false lauf "$R" && fail "Paketbau-Fehler bricht ab" || ok "Paketbau-Fehler bricht ab"
[[ ! -e "$R/dist/release-$V" && -z "$(find "$R/dist" -name '.release-*' 2>/dev/null)" ]] \
    && ok "Paketbau-Fehler hinterlaesst nichts" || fail "Paketbau-Fehler hinterlaesst nichts"


# --- build: Ref origin/main fehlt
R="$TMP/ohnemain"
git init -q --bare "$TMP/ohnemain.git"
git init -q -b main "$R"
git -C "$R" config user.email t@example.invalid
git -C "$R" config user.name Test
git -C "$R" remote add origin "$TMP/ohnemain.git"
echo a >"$R/a.txt" && echo "dist/" >"$R/.gitignore"
git -C "$R" add a.txt .gitignore && git -C "$R" commit -q -m eins
lauf "$R" && fail "fehlendes origin/main bricht ab" || ok "fehlendes origin/main bricht ab"
grep -q "main" "$TMP/out.txt" && ok "fehlendes origin/main nennt den Ref" || fail "fehlendes origin/main nennt den Ref"

# ===== publish =====
# Lokaler http.server auf freiem Port: $TMP/www/downloads ist ein Symlink auf das jeweilige Ziel.
mkdir -p "$TMP/www"
PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$TMP/www" >/dev/null 2>&1 &
SRV_PID=$!
for _ in $(seq 50); do curl -fs "http://127.0.0.1:$PORT/" >/dev/null 2>&1 && break; sleep 0.1; done

# Fake-SSH: zaehlt mv-Aufrufe, scheitert beim FAIL_MV_AT-ten.
cat >"$TMP/fake-ssh.sh" <<'FAKE'
#!/usr/bin/env bash
case "$1" in
    mv\ *)
        n=$(($(cat "$FAKE_CNT" 2>/dev/null || echo 0) + 1))
        echo "$n" >"$FAKE_CNT"
        [[ "$n" != "${FAIL_MV_AT:-0}" ]] || { echo "fake: mv $n scheitert" >&2; exit 1; }
        ;;
esac
exec bash -c "$1"
FAKE
export FAKE_CNT="$TMP/mvcount"

# Repo mit gebautem Release. Setzt R, D und Ziel Z (mit Leerzeichen und Sonderzeichen).
publish_vorbereiten() { # <name>
    R="$(neues_repo "$1")"
    lauf "$R" || { fail "Vorbereitung $1"; cat "$TMP/out.txt"; }
    D="$R/dist/release-$V"
    Z="$TMP/ziel $1 'q' \$x"
    mkdir -p "$Z"
    ln -sfn "$Z" "$TMP/www/downloads"
    rm -f "$FAKE_CNT"
    unset FAIL_MV_AT
}
pub() { # [stdin-Eingabe als Variable PUB_IN]  (Ausgabe in $TMP/out.txt)
    RELEASE_REPO="$R" RELEASE_SSH="bash $TMP/fake-ssh.sh" RELEASE_DIR="$Z" \
        RELEASE_URL="http://127.0.0.1:$PORT" RELEASE_GIT_REMOTE=origin \
        bash "$RELEASE" publish "$V" >"$TMP/out.txt" 2>&1 <<<"${PUB_IN:-}"
}
tag_im_remote() { git --git-dir="$TMP/$1.git" rev-parse -q --verify "refs/tags/v$V^{commit}" 2>/dev/null; }
anzahl_ziel() { find "$Z" -maxdepth 1 -type f -not -name '.*' | wc -l; }

# --- Erfolg
publish_vorbereiten pub-ok
RELEASE_YES="$V" pub && ok "publish Erfolg: Exit 0" || { fail "publish Erfolg: Exit 0"; cat "$TMP/out.txt"; }
[[ "$(anzahl_ziel)" == 4 ]] && ok "Ziel hat vier Dateien" || fail "Ziel hat vier Dateien"
[[ -z "$(find "$Z" -name '*.part')" ]] && ok "Ziel ohne .part" || fail "Ziel ohne .part"
[[ "$(tag_im_remote pub-ok)" == "$(cat "$D/COMMIT")" ]] && ok "Tag liegt im Bare-Remote auf COMMIT" || fail "Tag liegt im Bare-Remote auf COMMIT"
[[ -z "$(find "$Z" -type f ! -perm 644)" ]] && ok "Dateien auf dem Ziel mit 644" || fail "Dateien auf dem Ziel mit 644"
cmp -s "$D/releases.json" "$Z/releases.json" && ok "releases.json auf dem Ziel gleich" || fail "releases.json auf dem Ziel gleich"

# --- Eingabe per stdin
publish_vorbereiten pub-eingabe
PUB_IN="$V" RELEASE_YES='' pub && ok "Rueckfrage mit exakter Eingabe geht weiter" || { fail "Rueckfrage mit exakter Eingabe geht weiter"; cat "$TMP/out.txt"; }
publish_vorbereiten pub-falsch
PUB_IN="ja" RELEASE_YES='' pub && fail "falsche Eingabe bricht ab" || ok "falsche Eingabe bricht ab"
[[ "$(anzahl_ziel)" == 0 && -z "$(ls -A "$Z")" ]] && ok "falsche Eingabe schreibt nichts" || fail "falsche Eingabe schreibt nichts"
[[ -z "$(tag_im_remote pub-falsch)" ]] && ok "falsche Eingabe setzt keinen Tag" || fail "falsche Eingabe setzt keinen Tag"

# --- PARTIAL
publish_vorbereiten pub-partial
echo x >"$D/PARTIAL"
RELEASE_YES="$V" pub && fail "PARTIAL bricht ab" || ok "PARTIAL bricht ab"
grep -q "PARTIAL" "$TMP/out.txt" && ok "PARTIAL nennt den Grund" || fail "PARTIAL nennt den Grund"
[[ -z "$(ls -A "$Z")" && -z "$(tag_im_remote pub-partial)" ]] && ok "PARTIAL schreibt nichts, kein Tag" || fail "PARTIAL schreibt nichts, kein Tag"

# --- Konflikt
publish_vorbereiten pub-konflikt
printf 'fremd' >"$Z/lumen_${V}_amd64.deb"
RELEASE_YES="$V" pub && fail "Konflikt bricht ab" || ok "Konflikt bricht ab"
[[ "$(ls -A "$Z")" == "lumen_${V}_amd64.deb" && "$(cat "$Z/lumen_${V}_amd64.deb")" == fremd ]] \
    && ok "Konflikt: vor jedem Upload, Datei unveraendert" || fail "Konflikt: vor jedem Upload, Datei unveraendert"
[[ -z "$(tag_im_remote pub-konflikt)" ]] && ok "Konflikt setzt keinen Tag" || fail "Konflikt setzt keinen Tag"

# --- Fortsetzen
publish_vorbereiten pub-fort
cp "$D/lumen_${V}_amd64.deb" "$Z/"
RELEASE_YES="$V" pub && ok "Fortsetzen mit vorhandenem Paket" || { fail "Fortsetzen mit vorhandenem Paket"; cat "$TMP/out.txt"; }
[[ "$(anzahl_ziel)" == 4 ]] && ok "Fortsetzen: vier Dateien" || fail "Fortsetzen: vier Dateien"

# --- Abbruch beim dritten mv, danach erneuter Lauf
publish_vorbereiten pub-abbruch
FAIL_MV_AT=3 RELEASE_YES="$V" pub && fail "Abbruch beim dritten mv bricht ab" || ok "Abbruch beim dritten mv bricht ab"
[[ ! -e "$Z/releases.json" ]] && ok "Abbruch: keine releases.json auf dem Ziel" || fail "Abbruch: keine releases.json auf dem Ziel"
rm -f "$FAKE_CNT"; unset FAIL_MV_AT
RELEASE_YES="$V" pub && ok "erneuter Lauf nach Abbruch gelingt" || { fail "erneuter Lauf nach Abbruch gelingt"; cat "$TMP/out.txt"; }
[[ "$(anzahl_ziel)" == 4 && -z "$(find "$Z" -name '*.part')" ]] && ok "nach Wiederholung vier Dateien ohne .part" || fail "nach Wiederholung vier Dateien ohne .part"

# --- Tag auf anderem Commit
publish_vorbereiten pub-tag
echo z >"$R/z.txt" && git -C "$R" add z.txt && git -C "$R" commit -q -m zwei
git -C "$R" tag "v$V"
RELEASE_YES="$V" pub && fail "Tag auf anderem Commit bricht ab" || ok "Tag auf anderem Commit bricht ab"
[[ -z "$(ls -A "$Z")" ]] && ok "Tag-Konflikt: nichts hochgeladen" || fail "Tag-Konflikt: nichts hochgeladen"

# --- Tag existiert schon auf demselben Commit
publish_vorbereiten pub-tag-gleich
git -C "$R" tag "v$V" "$(cat "$D/COMMIT")"
RELEASE_YES="$V" pub && ok "Tag auf demselben Commit ist ok" || { fail "Tag auf demselben Commit ist ok"; cat "$TMP/out.txt"; }

# --- COMMIT lokal unbekannt
publish_vorbereiten pub-commit
echo 1111111111111111111111111111111111111111 >"$D/COMMIT"
RELEASE_YES="$V" pub && fail "unbekannter COMMIT bricht ab" || ok "unbekannter COMMIT bricht ab"
[[ -z "$(ls -A "$Z")" ]] && ok "unbekannter COMMIT: nichts hochgeladen" || fail "unbekannter COMMIT: nichts hochgeladen"

# --- Paket passt nicht zu SHA256SUMS
publish_vorbereiten pub-kaputt
printf 'manipuliert' >"$D/Lumen-${V}-setup.exe"
RELEASE_YES="$V" pub && fail "manipuliertes Paket bricht ab" || ok "manipuliertes Paket bricht ab"
[[ -z "$(ls -A "$Z")" ]] && ok "manipuliertes Paket: nichts hochgeladen" || fail "manipuliertes Paket: nichts hochgeladen"

# --- releases.json nennt Datei, die in SHA256SUMS fehlt
publish_vorbereiten pub-abgleich
grep -v "setup.exe" "$D/SHA256SUMS" >"$TMP/sums" && cp "$TMP/sums" "$D/SHA256SUMS"
RELEASE_YES="$V" pub && fail "Abgleich json/SHA256SUMS bricht ab" || ok "Abgleich json/SHA256SUMS bricht ab"
[[ -z "$(ls -A "$Z")" && -z "$(tag_im_remote pub-abgleich)" ]] && ok "Abgleich: nichts geschrieben, kein Tag" || fail "Abgleich: nichts geschrieben, kein Tag"

# --- boese Namen (in json und SHA256SUMS einheitlich)
for boese in "../evil" "sub/evil" ".versteckt"; do
    publish_vorbereiten pub-name
    sed -i "s|Lumen-${V}-setup.exe|$boese|" "$D/SHA256SUMS" "$D/releases.json"
    RELEASE_YES="$V" pub && fail "Name $boese bricht ab" || ok "Name $boese bricht ab"
    grep -q "ungültiger Dateiname" "$TMP/out.txt" && ok "Name $boese: Meldung" || fail "Name $boese: Meldung"
    [[ -z "$(ls -A "$Z")" && ! -e "$TMP/evil" && -z "$(tag_im_remote pub-name)" ]] && ok "Name $boese: nichts geschrieben" || fail "Name $boese: nichts geschrieben"
    rm -rf "$TMP/pub-name" "$TMP/pub-name.git"
done

# --- VM-Skripte mit CRLF (N11 Task 13): win_check_crlf
printf '@echo off\r\ncall :x\r\n:x\r\nexit /b 0\r\n' >"$TMP/crlf.bat"
printf '@echo off\ncall :x\n:x\nexit /b 0\n' >"$TMP/lf.bat"
printf '@echo off\r\n\ncall :x\r\n' >"$TMP/leer-lf.bat"
printf '@echo off\r\nexit /b 0' >"$TMP/ohne-ende.bat"
win_check_crlf "$TMP/crlf.bat" 2>/dev/null && ok "CRLF-Datei gilt" || fail "CRLF-Datei gilt"
win_check_crlf "$TMP/lf.bat" 2>/dev/null && fail "LF-Datei abgelehnt" || ok "LF-Datei abgelehnt"
win_check_crlf "$TMP/leer-lf.bat" 2>/dev/null && fail "leere LF-Zeile abgelehnt" || ok "leere LF-Zeile abgelehnt"
win_check_crlf "$TMP/ohne-ende.bat" 2>/dev/null && fail "letzte Zeile ohne CRLF abgelehnt" || ok "letzte Zeile ohne CRLF abgelehnt"
win_check_crlf "$TMP/fehlt.bat" 2>/dev/null && fail "fehlende Datei abgelehnt" || ok "fehlende Datei abgelehnt"
for b in "$_RC_DESKTOP"/.win-test*/oem/install.bat; do
    win_check_crlf "$b" && ok "CRLF ${b#"$_RC_DESKTOP"/}" || fail "CRLF ${b#"$_RC_DESKTOP"/}"
done

echo "== $OK ok, $FAIL FAIL"
[[ "${RELEASE_TEST_KEEP_EXAMPLE:-}" ]] && cp "$TMP/beispiel-releases.json" "$RELEASE_TEST_KEEP_EXAMPLE"
[[ "$FAIL" == 0 ]]
