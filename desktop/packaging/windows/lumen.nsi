; Lumen Windows-Installer (N10 Task 10, N11 Task 12): Installationsart „Nur für mich“ oder „Für alle“.
;   makensis -WX -INPUTCHARSET UTF8 -DVERSION=<v> -DVI_VERSION=<a.b.c.0> -DSRC=<stage> lumen.nsi
; Gebaut von desktop/scripts/release-windows.sh. <stage> enthaelt:
;   app\               installierte Dateien (lumen.exe, libomp.dll, VC-Laufzeit-DLLs,
;                      SOURCE.txt, licenses\*)
;   install-files.nsh  File-Zeilen (aus app\ erzeugt)
;   uninstall-files.nsh Delete-/RMDir-Zeilen fuer genau diese Dateien
;   license-page.txt   LICENSE mit UTF-8-BOM fuer die Lizenzseite
;   lumen.ico          Symbol von Installer und Uninstaller
; Ergebnis: <stage>\Lumen-<v>-setup.exe
;
; Zwei Arten (Spec N11 Abschnitt 1):
;   Nur fuer mich  $LOCALAPPDATA\Programs\Lumen, HKCU\...\Uninstall\Lumen, Startmenue/Desktop des Benutzers.
;   Fuer alle      $PROGRAMFILES64\Lumen, HKLM\...\Uninstall\Lumen (64-Bit-Ansicht), SetShellVarContext all.
; Das Setup startet immer ohne Adminrechte (RequestExecutionLevel user). Bei „Fuer alle“ startet es sich
; selbst per ExecShellWait "runas" mit /AllUsers /S [/Desktop] /D=<Ordner> erhoeht neu und wartet; die
; Abschlussseite zeigt der nicht erhoehte Elternprozess, „Lumen starten“ laeuft ueber explorer.exe und
; damit nie erhoeht. Registry-Schreiben nur ueber SHCTX.
; Kommandozeile: /S (ohne Schalter = Nur fuer mich), /AllUsers, /CurrentUser, /Desktop, /D=<Ordner> (zuletzt).
; Exit-Codes: 0 ok, 2 Lumen laeuft, 3 vorhandene Installation „fuer alle“ nicht entfernt (/S ohne
; Adminrechte), 4 /AllUsers bei /S ohne Adminrechte (ebenso Deinstallation „fuer alle“ mit /S ohne Adminrechte).
; Artwechsel: die andere Installation wird entfernt, es bleibt genau eine Kopie. Bei „Nur fuer mich“ ->
; „Fuer alle“ entfernt der erhoehte Kindprozess die Installation seines HKCU; meldet sich zur UAC ein anderes
; Konto an, entfernt der Elternprozess seine erst nach bestaetigtem Erfolg (Spec-Nachtrag, Pre-Flight F17).
; Die Deinstallation loescht nur Dateien, die der Installer kennt, und nie den Datenordner des
; Benutzers (Katalog, Einstellungen, Begleitdateien im Ausweichordner).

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
; Kein InstallDir/InstallDirRegKey: $INSTDIR ist in .onInit genau dann leer, wenn /D= fehlt.
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "Lumen ${VERSION}"

!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "Sections.nsh"

; user | all
Var Mode
; InstallLocation der vorhandenen Installation „Nur fuer mich“ (HKCU) bzw. „Fuer alle“ (HKLM, 64 Bit)
Var OldUser
Var OldAll
; 1 = Zielordner kam per /D=
Var DirFromCmd
; 1 = der erhoehte Kindprozess hat „Fuer alle“ installiert
Var ElevatedDone
; 1 = UserInfo::GetAccountType == "Admin" (erhoeht)
Var IsAdmin
; Art, fuer die $INSTDIR zuletzt vorbelegt wurde (eigene Aenderung auf der Zielordner-Seite bleibt)
Var DirMode
Var RadioUser
Var RadioAll

!define MUI_ICON "${SRC}/lumen.ico"
!define MUI_UNICON "${SRC}/lumen.ico"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_NODESC

Page custom ModePageCreate ModePageLeave
!insertmacro MUI_PAGE_LICENSE "${SRC}/license-page.txt"
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE ComponentsLeave
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Lumen starten"
!define MUI_FINISHPAGE_RUN_FUNCTION StartLumenAsUser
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

; Laufpruefung fuer den Ordner in $R9. Ein laufendes Programm laesst sich unter Windows umbenennen
; (der Lader teilt FILE_SHARE_DELETE), aber nicht zum Schreiben oeffnen: darum
; prueft FileOpen im Modus "a" (Schreiben ohne Kuerzen), nicht Rename.
; Abbrechen (und /S) beendet mit Exit-Code 2. CheckRunning prueft $INSTDIR.
!macro CHECK_RUNNING un
Function ${un}CheckRunningAt
  IfFileExists "$R9\lumen.exe" 0 done
  retry:
    ClearErrors
    FileOpen $0 "$R9\lumen.exe" a
    IfErrors 0 frei
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Lumen läuft noch. Bitte schließen und „Wiederholen“ wählen." /SD IDCANCEL IDRETRY retry
    SetErrorLevel 2
    Quit
  frei:
    FileClose $0
  done:
FunctionEnd

Function ${un}CheckRunning
  StrCpy $R9 $INSTDIR
  Call ${un}CheckRunningAt
FunctionEnd
!macroend
!insertmacro CHECK_RUNNING ""
!insertmacro CHECK_RUNNING "un."

Section "Lumen" SecMain
  SectionIn RO
  ${If} $ElevatedDone == 1
    DetailPrint "Lumen wurde für alle Benutzer installiert."
    Return
  ${EndIf}
  ; (1) „Fuer alle“ ohne Adminrechte erreicht nur /S /AllUsers (interaktiv installiert der Kindprozess)
  ${If} $Mode == all
  ${AndIf} $IsAdmin != 1
    SetErrorLevel 4
    Quit
  ${EndIf}
  ; (2) Laufpruefung fuer jeden vorhandenen Ort
  Call CheckRunning
  ${If} $OldUser != ""
    StrCpy $R9 $OldUser
    Call CheckRunningAt
  ${EndIf}
  ${If} $OldAll != ""
    StrCpy $R9 $OldAll
    Call CheckRunningAt
  ${EndIf}
  ; (3) die andere Art entfernen
  ${If} $Mode == all
    ${If} $OldUser != ""
      Call RemoveOldUser
    ${EndIf}
  ${ElseIf} $OldAll != ""
    ${If} $IsAdmin == 1
      Call RemoveOldAll
    ${Else}
      ; interaktiv hat ModePageLeave sie schon entfernt (oder abgebrochen): bleibt nur /S
      SetErrorLevel 3
      Quit
    ${EndIf}
  ${EndIf}
  ; (4) Dateien
  SetOutPath "$INSTDIR"
  !include "${SRC}/install-files.nsh"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Lumen.lnk" "$INSTDIR\lumen.exe"

  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayName" "Lumen"
  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr SHCTX "${UNINST_KEY}" "Publisher" "MR Development"
  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\lumen.exe"
  WriteRegStr SHCTX "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr SHCTX "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr SHCTX "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD SHCTX "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD SHCTX "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD SHCTX "${UNINST_KEY}" "EstimatedSize" "$0"
SectionEnd

Section /o "Desktop-Verknüpfung" SecDesktop
  ${If} $ElevatedDone == 1
    Return
  ${EndIf}
  CreateShortcut "$DESKTOP\Lumen.lnk" "$INSTDIR\lumen.exe"
SectionEnd

; Liest beide vorhandenen Installationen (SetRegView 64 ist aus .onInit gesetzt).
Function ReadOld
  ReadRegStr $OldUser HKCU "${UNINST_KEY}" "InstallLocation"
  ReadRegStr $OldAll HKLM "${UNINST_KEY}" "InstallLocation"
FunctionEnd

Function ApplyMode
  ${If} $Mode == all
    SetShellVarContext all
  ${Else}
    SetShellVarContext current
  ${EndIf}
FunctionEnd

; Zielordner der gewaehlten Art: vorhandene InstallLocation, sonst der Standardort (Pre-Flight F16:
; gemeinsam fuer .onInit bei /S und ModePageLeave).
Function SetDefaultDir
  ${If} $Mode == all
    ${If} $OldAll != ""
      StrCpy $INSTDIR $OldAll
    ${Else}
      StrCpy $INSTDIR "$PROGRAMFILES64\Lumen"
    ${EndIf}
  ${ElseIf} $OldUser != ""
    StrCpy $INSTDIR $OldUser
  ${Else}
    ; $LOCALAPPDATA haengt am Kontext: der des Benutzers
    SetShellVarContext current
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Lumen"
    Call ApplyMode
  ${EndIf}
  StrCpy $DirMode $Mode
FunctionEnd

Function RemoveOldUser
  ExecWait '"$OldUser\uninstall.exe" /S _?=$OldUser'
  Delete "$OldUser\uninstall.exe"
  RMDir "$OldUser"
  Call ReadOld
FunctionEnd

Function RemoveOldAll
  ExecWait '"$OldAll\uninstall.exe" /S _?=$OldAll'
  Delete "$OldAll\uninstall.exe"
  RMDir "$OldAll"
  Call ReadOld
FunctionEnd

Function .onInit
  SetRegView 64
  StrCpy $ElevatedDone 0
  StrCpy $DirMode ""
  ${If} $INSTDIR == ""
    StrCpy $DirFromCmd 0
  ${Else}
    StrCpy $DirFromCmd 1
  ${EndIf}
  Call ReadOld
  UserInfo::GetAccountType
  Pop $0
  ${If} $0 == "Admin"
    StrCpy $IsAdmin 1
  ${Else}
    StrCpy $IsAdmin 0
  ${EndIf}
  ; Vorauswahl: /AllUsers vor /CurrentUser, /S ohne Schalter = user, sonst die Art der vorhandenen Installation
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/AllUsers" $R1
  ${IfNot} ${Errors}
    StrCpy $Mode all
  ${Else}
    ClearErrors
    ${GetOptions} $R0 "/CurrentUser" $R1
    ${IfNot} ${Errors}
      StrCpy $Mode user
    ${ElseIf} ${Silent}
      StrCpy $Mode user
    ${ElseIf} $OldAll != ""
    ${AndIf} $OldUser == ""
      StrCpy $Mode all
    ${Else}
      StrCpy $Mode user
    ${EndIf}
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/Desktop" $R1
  ${IfNot} ${Errors}
    !insertmacro SelectSection ${SecDesktop}
  ${EndIf}
  Call ApplyMode
  ; Seiten laufen bei /S nicht: Ziel hier vorbelegen (Pre-Flight F16)
  ${If} ${Silent}
  ${AndIf} $DirFromCmd == 0
    Call SetDefaultDir
  ${EndIf}
FunctionEnd

Function ModePageCreate
  !insertmacro MUI_HEADER_TEXT "Installationsart" "Für wen soll Lumen installiert werden?"
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}
  ${NSD_CreateRadioButton} 0 12u 100% 12u "Nur für mich (empfohlen, keine Adminrechte nötig)"
  Pop $RadioUser
  ${NSD_CreateRadioButton} 0 32u 100% 12u "Für alle Benutzer dieses PCs (Adminrechte nötig)"
  Pop $RadioAll
  ${If} $Mode == all
    ${NSD_Check} $RadioAll
  ${Else}
    ${NSD_Check} $RadioUser
  ${EndIf}
  nsDialogs::Show
FunctionEnd

Function ModePageLeave
  ${NSD_GetState} $RadioAll $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $Mode all
  ${Else}
    StrCpy $Mode user
  ${EndIf}
  ; Wechsel „Fuer alle“ -> „Nur fuer mich“: die Installation fuer alle zuerst erhoeht entfernen
  ${If} $Mode == user
  ${AndIf} $OldAll != ""
    StrCpy $R9 $OldAll
    Call CheckRunningAt
    MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "Die vorhandene Installation (Für alle Benutzer, $OldAll) wird zuerst entfernt. Lumen wird damit für alle Benutzer dieses PCs entfernt." IDOK entfernen
    Abort
  entfernen:
    ClearErrors
    ExecShellWait "runas" "$OldAll\uninstall.exe" "/S"
    IfErrors nicht_entfernt
    ; Der Deinstaller kopiert sich nach %TEMP% und kehrt sofort zurueck: auf den Schluessel warten (60 s).
    StrCpy $1 0
  warten:
    ReadRegStr $2 HKLM "${UNINST_KEY}" "InstallLocation"
    StrCmp $2 "" entfernt
    IntOp $1 $1 + 1
    IntCmp $1 120 nicht_entfernt
    Sleep 500
    Goto warten
  nicht_entfernt:
    MessageBox MB_OK|MB_ICONSTOP "Die vorhandene Installation für alle Benutzer wurde nicht entfernt. Es wurde nichts installiert. Bitte „Für alle Benutzer dieses PCs“ wählen, um sie zu aktualisieren."
    StrCpy $Mode all
    ${NSD_Uncheck} $RadioUser
    ${NSD_Check} $RadioAll
    Abort
  entfernt:
    Call ReadOld
  ${EndIf}
  Call ApplyMode
  ${If} $DirFromCmd == 0
  ${AndIf} $DirMode != $Mode
    Call SetDefaultDir
  ${EndIf}
FunctionEnd

; „Fuer alle“ ohne Adminrechte: erhoehter Kindprozess installiert, dieser Prozess zeigt danach den Abschluss.
Function ComponentsLeave
  ${If} $Mode != all
  ${OrIf} $IsAdmin == 1
    Return
  ${EndIf}
  Call CheckRunning
  ${If} $OldUser != ""
    StrCpy $R9 $OldUser
    Call CheckRunningAt
    MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "Die vorhandene Installation (Nur für mich, $OldUser) wird zuerst entfernt." IDOK weiter
    Abort
  weiter:
  ${EndIf}
  StrCpy $1 "/AllUsers /S"
  ${If} ${SectionIsSelected} ${SecDesktop}
    StrCpy $1 "$1 /Desktop"
  ${EndIf}
  StrCpy $1 "$1 /D=$INSTDIR"
  ClearErrors
  ExecShellWait "runas" "$EXEPATH" "$1"
  ${If} ${Errors}
    ; UAC abgelehnt: zurueck zur Seite Installationsart, alte Installation bleibt
    SendMessage $HWNDPARENT 0x408 -3 0
    Abort
  ${EndIf}
  ; ExecShellWait liefert keinen Exit-Code: Erfolg ueber Registry und Datei pruefen
  ReadRegStr $2 HKLM "${UNINST_KEY}" "DisplayVersion"
  ${If} $2 != "${VERSION}"
  ${OrIfNot} ${FileExists} "$INSTDIR\lumen.exe"
    MessageBox MB_OK|MB_ICONSTOP "Die Installation für alle Benutzer ist fehlgeschlagen."
    Abort
  ${EndIf}
  StrCpy $ElevatedDone 1
  ; Gleiches Konto: der Kindprozess hat die Installation „Nur fuer mich“ schon entfernt.
  ; Anderes Admin-Konto in der UAC: hier entfernen, erst nach bestaetigtem Erfolg (Pre-Flight F17).
  Call ReadOld
  ${If} $OldUser != ""
    Call RemoveOldUser
  ${EndIf}
FunctionEnd

; Explorer startet Lumen als angemeldeten Benutzer, nie erhoeht.
Function StartLumenAsUser
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\lumen.exe"'
FunctionEnd

Function un.onInit
  SetRegView 64
  StrCpy $Mode user
  ReadRegStr $0 HKLM "${UNINST_KEY}" "InstallLocation"
  ; LogicLib == vergleicht ohne Gross-/Kleinschreibung
  ${If} $0 != ""
  ${AndIf} $0 == $INSTDIR
    StrCpy $Mode all
  ${EndIf}
  ${If} $Mode == all
    SetShellVarContext all
    UserInfo::GetAccountType
    Pop $1
    ${If} $1 != "Admin"
      ${If} ${Silent}
        SetErrorLevel 4
        Quit
      ${EndIf}
      ClearErrors
      ExecShellWait "runas" "$EXEPATH" "_?=$INSTDIR"
      ${If} ${Errors}
        MessageBox MB_OK|MB_ICONSTOP "Zum Entfernen von Lumen für alle Benutzer sind Adminrechte nötig."
      ${EndIf}
      Quit
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Uninstall"
  Call un.CheckRunning
  !include "${SRC}/uninstall-files.nsh"
  Delete "$INSTDIR\uninstall.exe"
  ; Arbeitsordner verlassen, sonst scheitert RMDir am eigenen Ordner.
  SetOutPath "$TEMP"
  RMDir "$INSTDIR"
  ; Verknuepfungen im Kontext aus un.onInit (Benutzer bzw. alle)
  Delete "$SMPROGRAMS\Lumen.lnk"
  Delete "$DESKTOP\Lumen.lnk"
  DeleteRegKey SHCTX "${UNINST_KEY}"
SectionEnd
