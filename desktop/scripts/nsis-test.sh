#!/usr/bin/env bash
# shellcheck disable=SC2015  # A && ok || fail: ok() scheitert nie
# Test fuer den Windows-Installer lumen.nsi (N11 Task 12): Regeln auf dem Skript (ohne Kommentarzeilen)
# und ein Probe-Kompilat mit makensis -WX. Laeuft auf testbox (makensis, GNU grep); ohne makensis FAIL.
set -uo pipefail
HIER="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DESKTOP="$(cd "$HIER/.." && pwd)"
NSI="$DESKTOP/packaging/windows/lumen.nsi"

OK=0 FAIL=0
ok() { OK=$((OK + 1)); echo "ok   $1"; }
fail() { FAIL=$((FAIL + 1)); echo "FAIL $1"; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# Skript ohne Kommentarzeilen (; oder # am Zeilenanfang)
C="$(grep -Ev '^[[:space:]]*[;#]' "$NSI")"

# Rumpf einer Funktion (ohne Kommentarzeilen)
rumpf() { # <name>
    awk -v n="$1" '$1 == "Function" && $2 == n { an = 1; next } an && $1 == "FunctionEnd" { exit } an' <<<"$C"
}

[[ $(grep -c 'RequestExecutionLevel user' <<<"$C") == 1 ]] && ok "genau einmal RequestExecutionLevel user" ||
    fail "genau einmal RequestExecutionLevel user"
! grep -Eq 'RequestExecutionLevel (admin|highest)' <<<"$C" && ok "kein RequestExecutionLevel admin/highest" ||
    fail "kein RequestExecutionLevel admin/highest"
! grep -q 'RMDir /r' <<<"$C" && ok "kein RMDir /r" || fail "kein RMDir /r"
! grep -q 'LOCALAPPDATA\\Lumen' <<<"$C" && ok "Datenordner LOCALAPPDATA\\Lumen unberuehrt" ||
    fail "Datenordner LOCALAPPDATA\\Lumen unberuehrt"
! grep -q 'MultiUser' <<<"$C" && ok "kein MultiUser.nsh" || fail "kein MultiUser.nsh"
grep -q 'SetRegView 64' <<<"$C" && ok "SetRegView 64" || fail "SetRegView 64"
grep -q 'PROGRAMFILES64\\Lumen' <<<"$C" && ok "Ziel fuer alle PROGRAMFILES64\\Lumen" ||
    fail "Ziel fuer alle PROGRAMFILES64\\Lumen"
grep -q 'LOCALAPPDATA\\Programs\\Lumen' <<<"$C" && ok "Ziel nur fuer mich LOCALAPPDATA\\Programs\\Lumen" ||
    fail "Ziel nur fuer mich LOCALAPPDATA\\Programs\\Lumen"
grep -q 'MUI_FINISHPAGE_RUN_FUNCTION StartLumenAsUser' <<<"$C" && ok "Abschluss startet ueber StartLumenAsUser" ||
    fail "Abschluss startet ueber StartLumenAsUser"
grep -q 'MUI_FINISHPAGE_RUN_TEXT "Lumen starten"' <<<"$C" && ok "Haekchen Lumen starten" || fail "Haekchen Lumen starten"
FREMD="$(grep -oE '[A-Za-z]+::' <<<"$C" | sort -u | grep -vxE 'UserInfo::|nsDialogs::')"
[[ -z "$FREMD" ]] && ok "nur Plugins UserInfo und nsDialogs" || fail "nur Plugins UserInfo und nsDialogs ($FREMD)"
OHNE_EXPLORER="$(grep -v 'explorer\.exe' <<<"$C")"
! grep -Eq 'Exec[A-Za-z]* .*lumen\.exe' <<<"$OHNE_EXPLORER" && ok "lumen.exe startet nur ueber explorer.exe" ||
    fail "lumen.exe startet nur ueber explorer.exe"
! grep -Eq 'Write[A-Za-z]+ HK(CU|LM) ' <<<"$C" && ok "Registry-Schreiben nur ueber SHCTX" ||
    fail "Registry-Schreiben nur ueber SHCTX"
grep -q 'WriteRegStr SHCTX' <<<"$C" && ok "Uninstall-Schluessel in SHCTX" || fail "Uninstall-Schluessel in SHCTX"
grep -q 'DeleteRegKey SHCTX' <<<"$C" && ok "Deinstaller loescht Schluessel in SHCTX" ||
    fail "Deinstaller loescht Schluessel in SHCTX"
! grep -Eq '^[[:space:]]*InstallDir(RegKey)?[[:space:]]' <<<"$C" && ok "kein InstallDir/InstallDirRegKey" ||
    fail "kein InstallDir/InstallDirRegKey"
grep -q 'Page custom ModePageCreate ModePageLeave' <<<"$C" && ok "Seite Installationsart" || fail "Seite Installationsart"
grep -q 'MUI_PAGE_CUSTOMFUNCTION_LEAVE ComponentsLeave' <<<"$C" && ok "Komponenten-Seite mit ComponentsLeave" ||
    fail "Komponenten-Seite mit ComponentsLeave"
grep -q 'Nur für mich (empfohlen, keine Adminrechte nötig)' <<<"$C" &&
    grep -q 'Für alle Benutzer dieses PCs (Adminrechte nötig)' <<<"$C" && ok "Radioknoepfe laut Spec" ||
    fail "Radioknoepfe laut Spec"
# Pre-Flight F16: /S ohne /D= bekommt in .onInit dasselbe Ziel wie die Seite Installationsart
R_INIT="$(rumpf .onInit)" R_LEAVE="$(rumpf ModePageLeave)" R_UNINIT="$(rumpf un.onInit)"
grep -q 'Call SetDefaultDir' <<<"$R_INIT" && ok ".onInit ruft SetDefaultDir" || fail ".onInit ruft SetDefaultDir"
grep -q 'Call SetDefaultDir' <<<"$R_LEAVE" && ok "ModePageLeave ruft SetDefaultDir" ||
    fail "ModePageLeave ruft SetDefaultDir"
grep -q 'SetRegView 64' <<<"$R_INIT" && ok ".onInit SetRegView 64" || fail ".onInit SetRegView 64"
grep -q 'SetRegView 64' <<<"$R_UNINIT" && ok "un.onInit SetRegView 64" || fail "un.onInit SetRegView 64"
for s in '/AllUsers' '/CurrentUser' '/Desktop'; do
    grep -q "\"$s\"" <<<"$C" && ok "Schalter $s" || fail "Schalter $s"
done
for e in 2 3 4; do
    grep -q "SetErrorLevel $e" <<<"$C" && ok "Exit-Code $e" || fail "Exit-Code $e"
done
grep -q 'GetAccountType' <<<"$C" && ok "Adminpruefung ueber UserInfo::GetAccountType" ||
    fail "Adminpruefung ueber UserInfo::GetAccountType"

# Probe-Kompilat mit Dummy-Stage
if ! command -v makensis >/dev/null; then
    fail "makensis fehlt (sudo apt install nsis)"
else
    S="$TMP/stage"
    mkdir -p "$S/app"
    printf 'MZ' >"$S/app/lumen.exe"
    printf 'File "%s"\n' "$S/app/lumen.exe" >"$S/install-files.nsh"
    # shellcheck disable=SC2016  # $INSTDIR ist eine NSIS-Variable
    printf 'Delete "$INSTDIR\\lumen.exe"\n' >"$S/uninstall-files.nsh"
    printf '\xef\xbb\xbfProbe-Lizenz\n' >"$S/license-page.txt"
    cp "$DESKTOP/packaging/icons/lumen.ico" "$S/lumen.ico"
    if makensis -WX -V2 -INPUTCHARSET UTF8 -DVERSION=0.0.0 -DVI_VERSION=0.0.0.0 -DSRC="$S" "$NSI" >"$TMP/makensis.txt" 2>&1; then
        ok "makensis -WX kompiliert"
    else
        fail "makensis -WX kompiliert"
        cat "$TMP/makensis.txt"
    fi
    [[ "$(head -c2 "$S/Lumen-0.0.0-setup.exe" 2>/dev/null)" == "MZ" ]] && ok "Lumen-0.0.0-setup.exe ist ein PE-Binary" ||
        fail "Lumen-0.0.0-setup.exe ist ein PE-Binary"
fi

echo "== $OK ok, $FAIL FAIL"
[[ "$FAIL" == 0 ]]
