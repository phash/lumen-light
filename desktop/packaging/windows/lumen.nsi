; Lumen Windows-Installer (N10 Task 10): Installation pro Benutzer ohne Adminrechte.
;   makensis -WX -INPUTCHARSET UTF8 -DVERSION=<v> -DVI_VERSION=<a.b.c.0> -DSRC=<stage> lumen.nsi
; Gebaut von desktop/scripts/release-windows.sh. <stage> enthaelt:
;   app\               installierte Dateien (lumen.exe, libomp.dll, VC-Laufzeit-DLLs,
;                      SOURCE.txt, licenses\*)
;   install-files.nsh  File-Zeilen (aus app\ erzeugt)
;   uninstall-files.nsh Delete-/RMDir-Zeilen fuer genau diese Dateien
;   license-page.txt   LICENSE mit UTF-8-BOM fuer die Lizenzseite
;   lumen.ico          Symbol von Installer und Uninstaller
; Ergebnis: <stage>\Lumen-<v>-setup.exe
; Die Deinstallation loescht nur Dateien, die der Installer kennt, und nie
; $LOCALAPPDATA\Lumen (Katalog, Einstellungen, Begleitdateien im Ausweichordner).

Unicode true

!ifndef VERSION
  !error "VERSION fehlt (-DVERSION=<v>)"
!endif
!ifndef VI_VERSION
  !error "VI_VERSION fehlt (-DVI_VERSION=<a.b.c.0>)"
!endif
!ifndef SRC
  !error "SRC fehlt (-DSRC=<stage>)"
!endif

!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lumen"

Name "Lumen"
OutFile "${SRC}/Lumen-${VERSION}-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\Lumen"
# Folge-Setup ueber eine Installation in einem eigenen Ordner: denselben Ordner vorschlagen
# (Wert schreibt der Abschnitt Install unten, gleicher Schluessel).
InstallDirRegKey HKCU "${UNINST_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "Lumen ${VERSION}"

!include "MUI2.nsh"
!include "FileFunc.nsh"

!define MUI_ICON "${SRC}/lumen.ico"
!define MUI_UNICON "${SRC}/lumen.ico"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_NODESC

!insertmacro MUI_PAGE_LICENSE "${SRC}/license-page.txt"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "German"

VIProductVersion "${VI_VERSION}"
VIFileVersion "${VI_VERSION}"
VIAddVersionKey /LANG=${LANG_GERMAN} "ProductName" "Lumen"
VIAddVersionKey /LANG=${LANG_GERMAN} "CompanyName" "MR Development"
VIAddVersionKey /LANG=${LANG_GERMAN} "FileDescription" "Lumen-Installationsprogramm"
VIAddVersionKey /LANG=${LANG_GERMAN} "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_GERMAN} "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_GERMAN} "LegalCopyright" "AGPL-3.0-or-later"

; Laufpruefung. Ein laufendes Programm laesst sich unter Windows umbenennen
; (der Lader teilt FILE_SHARE_DELETE), aber nicht zum Schreiben oeffnen: darum
; prueft FileOpen im Modus "a" (Schreiben ohne Kuerzen), nicht Rename.
; Abbrechen (und /S) beendet mit Exit-Code 2.
!macro CHECK_RUNNING un
Function ${un}CheckRunning
  IfFileExists "$INSTDIR\lumen.exe" 0 done
  retry:
    ClearErrors
    FileOpen $0 "$INSTDIR\lumen.exe" a
    IfErrors 0 frei
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Lumen läuft noch. Bitte schließen und „Wiederholen“ wählen." /SD IDCANCEL IDRETRY retry
    SetErrorLevel 2
    Quit
  frei:
    FileClose $0
  done:
FunctionEnd
!macroend
!insertmacro CHECK_RUNNING ""
!insertmacro CHECK_RUNNING "un."

Section "Lumen" SecMain
  SectionIn RO
  Call CheckRunning
  SetOutPath "$INSTDIR"
  !include "${SRC}/install-files.nsh"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Lumen.lnk" "$INSTDIR\lumen.exe"

  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "Lumen"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "MR Development"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\lumen.exe"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"
SectionEnd

Section /o "Desktop-Verknüpfung" SecDesktop
  CreateShortcut "$DESKTOP\Lumen.lnk" "$INSTDIR\lumen.exe"
SectionEnd

Section "Uninstall"
  Call un.CheckRunning
  !include "${SRC}/uninstall-files.nsh"
  Delete "$INSTDIR\uninstall.exe"
  ; Arbeitsordner verlassen, sonst scheitert RMDir am eigenen Ordner.
  SetOutPath "$TEMP"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Lumen.lnk"
  Delete "$DESKTOP\Lumen.lnk"
  DeleteRegKey HKCU "${UNINST_KEY}"
SectionEnd
