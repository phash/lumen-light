#!/usr/bin/env bash
# shellcheck disable=SC2015  # A && ok || fail: ok() scheitert nie
# Test fuer release.sh build (N10 Task 11). Ohne Netz, ohne Docker: Paket-Skripte sind Fakes.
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
trap 'rm -rf "$TMP"' EXIT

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

echo "== $OK ok, $FAIL FAIL"
[[ "${RELEASE_TEST_KEEP_EXAMPLE:-}" ]] && cp "$TMP/beispiel-releases.json" "$RELEASE_TEST_KEEP_EXAMPLE"
[[ "$FAIL" == 0 ]]
