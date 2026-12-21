@echo off
rem N10 Task 10: Installationstest des NSIS-Setups (Muster .win-test\oem\install.bat).
rem N11 Task 13: Schritt 0 (erhoeht?) und 10-17 (eigener Ordner, fuer alle Benutzer, Wechsel der Art).
rem Final-Review install-1: 11b/13c gleiche Art an anderen Ort (/D=), danach genau eine Kopie.
rem Laeuft beim ersten Boot der tb-win-Kopie. Share = \\host.lan\Data (= .win-test-install\share,
rem gefuellt von desktop/scripts/release-windows.sh --vm-share: Setup + VERSION.txt).
rem Jeder Schritt schreibt "EXIT <schritt> <rc>", jeder Fehler setzt FAILED=1.
rem install-result.txt wird erst ganz am Ende geschrieben (tb-win wartet darauf).
setlocal EnableDelayedExpansion

set SHARE=\\host.lan\Data
set WORK=C:\lumen-install-test
set LOG=%WORK%\result.log
set FAILED=0
set INST=%LOCALAPPDATA%\Programs\Lumen
set KEY=HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Lumen
set LNK=%APPDATA%\Microsoft\Windows\Start Menu\Programs\Lumen.lnk
set DESK_LNK=%USERPROFILE%\Desktop\Lumen.lnk
set DATA=%LOCALAPPDATA%\Lumen
set MARKER=%DATA%\marker.txt
rem N11: Installation fuer alle Benutzer und eigener Ordner
set AINST=%ProgramFiles%\Lumen
set AKEY=HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\Lumen
set WOWKEY=HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Lumen
set ALNK=%ProgramData%\Microsoft\Windows\Start Menu\Programs\Lumen.lnk
set ADESK=%PUBLIC%\Desktop\Lumen.lnk
set EIGEN=C:\LumenEigen
set AEIGEN=C:\LumenAlle
set ELEV=0

if exist %WORK% rmdir /s /q %WORK%
mkdir %WORK%
echo === lumen Installationstest %DATE% %TIME% > %LOG%
ver >> %LOG%
echo INST=%INST% >> %LOG%
echo AINST=%AINST% EIGEN=%EIGEN% >> %LOG%

set V=
if exist %SHARE%\VERSION.txt set /p V=<%SHARE%\VERSION.txt
rem Kanarienvoegel: findet cmd.exe eine Sprungmarke nicht (z. B. LF statt CRLF), kehrt call still
rem zurueck; dann gingen Fehler (:fail) oder Werte (:regval) unbemerkt verloren. Jede Marke einmal
rem anspringen, auch die letzte der Datei; jede setzt ihren Merker.
set K_FAIL=0
set K_SCHRITT=0
set K_ENDE=0
set RV=__alt__
call :fail __kanarie__
call :schritt 00 "Kanarienvogel"
call :regval "HKLM\Software\Microsoft\Windows NT\CurrentVersion" CurrentBuild
call :kanarie_ende
echo Kanarien: fail=!K_FAIL! schritt=!K_SCHRITT! regval=[!RV!] ende=!K_ENDE! >> %LOG%
set K_BAD=
if not "!K_FAIL!"=="1" set K_BAD=!K_BAD! :fail
if not "!K_SCHRITT!"=="1" set K_BAD=!K_BAD! :schritt
if "!RV!"=="__alt__" set K_BAD=!K_BAD! :regval
if "!RV!"=="" set K_BAD=!K_BAD! :regval-leer
if not "!K_ENDE!"=="1" set K_BAD=!K_BAD! :kanarie_ende
if not "!K_BAD!"=="" (
    echo FEHLER: Sprungmarken nicht angesprungen:!K_BAD! - install.bat mit CRLF speichern >> %LOG%
    set FAILED=1
    goto ende
)

echo Version laut VERSION.txt: [%V%] >> %LOG%
if "%V%"=="" (
    call :fail "VERSION.txt fehlt oder leer"
    goto ende
)
set SETUP=Lumen-%V%-setup.exe
copy /y "%SHARE%\%SETUP%" "%WORK%\%SETUP%" >nul
set RC=!ERRORLEVEL!
echo EXIT kopieren !RC! >> %LOG%
if not "!RC!"=="0" (
    call :fail "%SETUP% nicht kopiert"
    goto ende
)

rem ---------------------------------------------------------------- 0 erhoeht?
rem N11: die golden-Platte startet install.bat per schtasks /RL HIGHEST. Nur erhoeht sind die
rem Durchgaenge fuer alle Benutzer pruefbar (S-1-16-12288 = High Mandatory Level).
echo. >> %LOG%
echo === 0 Erhoehung %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
whoami /groups | findstr S-1-16-12288 >nul
if errorlevel 1 (set ELEV=0) else (set ELEV=1)
echo ELEV=%ELEV% >> %LOG%
reg query "HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\System" /v EnableLUA >> %LOG% 2>&1
if "%ELEV%"=="0" call :fail "install.bat nicht erhoeht, Durchgaenge fuer alle Benutzer nicht pruefbar"

rem ---------------------------------------------------------------- 1 stille Installation
echo. >> %LOG%
echo === 1 %SETUP% /S START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
start "" /wait "%WORK%\%SETUP%" /S
set RC=!ERRORLEVEL!
echo EXIT 1 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "Setup /S Exit !RC!"
dir /s /b "%INST%" >> %LOG% 2>&1

rem ---------------------------------------------------------------- 2 Binary und Version
echo. >> %LOG%
echo === 2 lumen.exe --version START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
if not exist "%INST%\lumen.exe" call :fail "%INST%\lumen.exe fehlt"
"%INST%\lumen.exe" --version > %WORK%\version.txt 2>&1
set RC=!ERRORLEVEL!
set GOT=
set /p GOT=<%WORK%\version.txt
echo --version: [!GOT!] >> %LOG%
echo EXIT 2 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "lumen.exe --version Exit !RC!"
if not "!GOT!"=="lumen %V%" call :fail "--version ist [!GOT!], erwartet [lumen %V%]"

rem ---------------------------------------------------------------- 3 Verknuepfung und Registry
echo. >> %LOG%
echo === 3 Startmenue und Registry START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
if exist "%LNK%" (
    echo Startmenue-Verknuepfung vorhanden >> %LOG%
) else (
    call :fail "Startmenue-Verknuepfung fehlt"
)
if exist "%DESK_LNK%" call :fail "Desktop-Verknuepfung angelegt, Standard ist aus"
reg query "%KEY%" >> %LOG% 2>&1
set RC=!ERRORLEVEL!
echo EXIT 3 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "Uninstall-Schluessel fehlt"
set RV=
for /f "tokens=3" %%A in ('reg query "%KEY%" /v DisplayVersion 2^>nul ^| findstr /c:"DisplayVersion"') do set RV=%%A
echo DisplayVersion: [!RV!] >> %LOG%
if not "!RV!"=="%V%" call :fail "DisplayVersion ist [!RV!], erwartet [%V%]"

rem ---------------------------------------------------------------- 4 Systemlaufzeit (nur Bericht)
echo. >> %LOG%
echo === 4 where vcruntime140.dll, nur Bericht START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
where vcruntime140.dll >> %LOG% 2>&1
echo EXIT 4 !ERRORLEVEL! nicht gewertet >> %LOG%
where /r "%INST%" vcruntime140.dll >> %LOG% 2>&1

rem ---------------------------------------------------------------- 5 Start des installierten Binarys
rem Ruling Task 10: --selftest braucht Korpus und Goldens (Repo-Fixtures), darum
rem --selftest-catalog auf einen leeren Ordner. Gewertet: catalog-selftest.json
rem existiert und Schritt katalog_anlegen ist ok (Katalog in eigenem Temp-Ordner).
rem Die weiteren Schritte brauchen Bilder bzw. eine Karte und scheitern hier erwartet.
echo. >> %LOG%
echo === 5 lumen.exe --selftest-catalog leerer Ordner START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
mkdir %WORK%\st\leer
set LUMEN_SELFTEST_HEADLESS=1
pushd %WORK%\st
"%INST%\lumen.exe" --selftest-catalog %WORK%\st\leer >> %LOG% 2>&1
set RC=!ERRORLEVEL!
popd
set LUMEN_SELFTEST_HEADLESS=
echo EXIT 5 !RC! Gesamtergebnis nicht gewertet, ENDE %TIME% >> %LOG%
if not exist %WORK%\st\catalog-selftest.json (
    call :fail "catalog-selftest.json fehlt"
) else (
    type %WORK%\st\catalog-selftest.json >> %LOG%
    powershell -NoProfile -Command "$j = Get-Content '%WORK%\st\catalog-selftest.json' -Raw | ConvertFrom-Json; $s = $j.steps | Where-Object { $_.name -eq 'katalog_anlegen' }; if ($s -and $s.ok) { 'katalog_anlegen ok: ' + $s.detail; exit 0 } else { 'FEHLER: katalog_anlegen nicht ok'; exit 1 }" >> %LOG% 2>&1
    if errorlevel 1 call :fail "katalog_anlegen nicht ok"
)

rem ---------------------------------------------------------------- 6 Nutzerdaten-Marker
echo. >> %LOG%
echo === 6 Marker in %DATA% START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
if not exist "%DATA%" mkdir "%DATA%"
echo Nutzerdaten, darf die Deinstallation nicht loeschen> "%MARKER%"
if exist "%MARKER%" (
    echo marker.txt angelegt >> %LOG%
) else (
    call :fail "marker.txt nicht angelegt"
)

rem ---------------------------------------------------------------- 7 Laufpruefung
rem uninstall.exe kopiert sich sonst nach %%TEMP%% und kehrt sofort mit 0 zurueck;
rem mit _?= laeuft es an Ort und Stelle und liefert seinen echten Exit-Code.
echo. >> %LOG%
echo === 7 Laufpruefung START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
start "" "%INST%\lumen.exe"
powershell -NoProfile -Command "Start-Sleep -Seconds 5"
tasklist /fi "imagename eq lumen.exe" >> %LOG% 2>&1
tasklist /fi "imagename eq lumen.exe" | find /i "lumen.exe" >nul
if errorlevel 1 call :fail "lumen.exe laeuft nicht"
rem Nur Bericht: laesst sich das laufende Programm umbenennen? (Grund fuer FileOpen statt Rename)
ren "%INST%\lumen.exe" lumen.exe.chk >nul 2>&1
set RC=!ERRORLEVEL!
echo Umbenennen der laufenden lumen.exe: Exit !RC!, nicht gewertet >> %LOG%
if exist "%INST%\lumen.exe.chk" ren "%INST%\lumen.exe.chk" lumen.exe
start "" /wait "%INST%\uninstall.exe" /S _?=%INST%
set RC=!ERRORLEVEL!
echo EXIT 7 !RC! >> %LOG%
if not "!RC!"=="2" call :fail "uninstall.exe /S bei laufendem Lumen: Exit !RC!, erwartet 2"
if not exist "%INST%\lumen.exe" call :fail "lumen.exe nach abgebrochener Deinstallation weg"
taskkill /IM lumen.exe /F >> %LOG% 2>&1
powershell -NoProfile -Command "Start-Sleep -Seconds 3"

rem ---------------------------------------------------------------- 8 Deinstallation
echo. >> %LOG%
echo === 8 uninstall.exe /S START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
start "" /wait "%INST%\uninstall.exe" /S
set RC=!ERRORLEVEL!
echo EXIT 8 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "uninstall.exe /S Exit !RC!"
rem Die Kopie in %%TEMP%% arbeitet weiter: warten, bis der Installationsordner weg ist.
set N=0
:warte
if not exist "%INST%\" goto warte_ende
set /a N+=1
if !N! GEQ 30 goto warte_ende
powershell -NoProfile -Command "Start-Sleep -Seconds 1"
goto warte
:warte_ende
echo gewartet: !N! s >> %LOG%
if exist "%INST%\uninstall.exe" call :fail "uninstall.exe nach 30 s noch da"

rem ---------------------------------------------------------------- 9 Ergebnis der Deinstallation
echo. >> %LOG%
echo === 9 nach der Deinstallation START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
if exist "%INST%\" (
    call :fail "Installationsordner noch da"
    dir /s /b "%INST%" >> %LOG% 2>&1
)
reg query "%KEY%" >nul 2>&1
if not errorlevel 1 call :fail "Uninstall-Schluessel noch da"
if exist "%LNK%" call :fail "Startmenue-Verknuepfung noch da"
if exist "%MARKER%" (
    echo marker.txt noch da >> %LOG%
) else (
    call :fail "marker.txt geloescht, Nutzerdaten angefasst"
)
dir /b "%DATA%" >> %LOG% 2>&1

rem ================================================================ N11: Installationsart
rem Schritte 10-17 brauchen einen erhoehten Prozess (Schritt 0). UAC-Rueckfrage, runas-Neustart und
rem "Lumen starten" prueft die VM nicht: Handabnahme. Registry-Abfragen mit /reg:64.
if not "%ELEV%"=="1" goto ende

rem ---------------------------------------------------------------- 10 eigener Ordner
call :schritt 10 "Setup /S /D=%EIGEN%"
if exist "%EIGEN%" rmdir /s /q "%EIGEN%"
start "" /wait "%WORK%\%SETUP%" /S /D=%EIGEN%
set RC=!ERRORLEVEL!
echo EXIT 10 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "10: Setup /S /D= Exit !RC!"
if not exist "%EIGEN%\lumen.exe" call :fail "10: %EIGEN%\lumen.exe fehlt"
set RV=
call :regval "%KEY%" InstallLocation
echo HKCU InstallLocation: [!RV!] >> %LOG%
if /i not "!RV!"=="%EIGEN%" call :fail "10: HKCU InstallLocation ist [!RV!], erwartet [%EIGEN%]"

rem ---------------------------------------------------------------- 11 Aktualisieren gleiche Art
call :schritt 11 "Setup /S, Aktualisieren Nur fuer mich"
start "" /wait "%WORK%\%SETUP%" /S
set RC=!ERRORLEVEL!
echo EXIT 11 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "11: Setup /S Exit !RC!"
if not exist "%EIGEN%\lumen.exe" call :fail "11: %EIGEN%\lumen.exe fehlt"
if exist "%INST%\lumen.exe" call :fail "11: %INST%\lumen.exe angelegt, erwartet eigener Ordner"
set RV=
call :regval "%KEY%" DisplayVersion
echo HKCU DisplayVersion: [!RV!] >> %LOG%
if not "!RV!"=="%V%" call :fail "11: HKCU DisplayVersion ist [!RV!], erwartet [%V%]"

rem ---------------------------------------------------------------- 11b gleiche Art, anderer Ordner
call :schritt 11b "Setup /S /D=%INST%, Umzug Nur fuer mich"
start "" /wait "%WORK%\%SETUP%" /S /D=%INST%
set RC=!ERRORLEVEL!
echo EXIT 11b !RC! >> %LOG%
if not "!RC!"=="0" call :fail "11b: Setup /S /D=%INST% Exit !RC!"
if not exist "%INST%\lumen.exe" call :fail "11b: %INST%\lumen.exe fehlt"
if exist "%EIGEN%\" (
    call :fail "11b: %EIGEN% noch da, zwei Kopien"
    dir /s /b "%EIGEN%" >> %LOG% 2>&1
)
set RV=
call :regval "%KEY%" InstallLocation
echo HKCU InstallLocation: [!RV!] >> %LOG%
if /i not "!RV!"=="%INST%" call :fail "11b: HKCU InstallLocation ist [!RV!], erwartet [%INST%]"
if not exist "%LNK%" call :fail "11b: Startmenue-Verknuepfung fehlt"

rem ---------------------------------------------------------------- 12 Wechsel zu fuer alle
call :schritt 12 "Setup /AllUsers /S /Desktop"
start "" /wait "%WORK%\%SETUP%" /AllUsers /S /Desktop
set RC=!ERRORLEVEL!
echo EXIT 12 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "12: Setup /AllUsers /S /Desktop Exit !RC!"
dir /s /b "%AINST%" >> %LOG% 2>&1
set GOT=
"%AINST%\lumen.exe" --version > %WORK%\version12.txt 2>&1
set /p GOT=<%WORK%\version12.txt
echo --version: [!GOT!] >> %LOG%
if not "!GOT!"=="lumen %V%" call :fail "12: --version ist [!GOT!], erwartet [lumen %V%]"
reg query "%AKEY%" /reg:64 >> %LOG% 2>&1
set RV=
call :regval "%AKEY%" DisplayVersion
echo HKLM DisplayVersion: [!RV!] >> %LOG%
if not "!RV!"=="%V%" call :fail "12: HKLM DisplayVersion ist [!RV!], erwartet [%V%]"
reg query "%WOWKEY%" /reg:64 >nul 2>&1
if not errorlevel 1 call :fail "12: WOW6432Node-Schluessel angelegt"
if not exist "%ALNK%" call :fail "12: Startmenue-Verknuepfung fuer alle fehlt"
if not exist "%ADESK%" call :fail "12: Desktop-Verknuepfung fuer alle fehlt"
reg query "%KEY%" /reg:64 >nul 2>&1
if not errorlevel 1 call :fail "12: HKCU-Schluessel noch da"
if exist "%EIGEN%\" (
    call :fail "12: %EIGEN% noch da"
    dir /s /b "%EIGEN%" >> %LOG% 2>&1
)
if exist "%LNK%" call :fail "12: Startmenue-Verknuepfung Nur fuer mich noch da"
if exist "%INST%\" call :fail "12: %INST% noch da"

rem ---------------------------------------------------------------- 13 Aktualisieren fuer alle
call :schritt 13 "Setup /AllUsers /S, Aktualisieren fuer alle"
start "" /wait "%WORK%\%SETUP%" /AllUsers /S
set RC=!ERRORLEVEL!
echo EXIT 13 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "13: Setup /AllUsers /S Exit !RC!"
set NH_OK=0
call :nur_hklm 13
if not "!NH_OK!"=="1" call :fail "13: nur_hklm nicht zu Ende gelaufen"
rem Fix-Runde Task 12 (Ruling M4): /S ohne Schalter behaelt die Art der einzigen Installation.
echo --- 13b Setup /S ohne Schalter bei nur fuer alle >> %LOG%
start "" /wait "%WORK%\%SETUP%" /S
set RC=!ERRORLEVEL!
echo EXIT 13b !RC! >> %LOG%
if not "!RC!"=="0" call :fail "13b: Setup /S Exit !RC!"
set NH_OK=0
call :nur_hklm 13b
if not "!NH_OK!"=="1" call :fail "13b: nur_hklm nicht zu Ende gelaufen"
if exist "%INST%\lumen.exe" call :fail "13b: %INST%\lumen.exe angelegt, Art gewechselt"
if not exist "%AINST%\lumen.exe" call :fail "13b: %AINST%\lumen.exe fehlt"
rem Final-Review install-1: fuer alle an anderen Ort und zurueck, jeweils genau eine Kopie.
echo --- 13c Setup /AllUsers /S /D=%AEIGEN% >> %LOG%
if exist "%AEIGEN%" rmdir /s /q "%AEIGEN%"
start "" /wait "%WORK%\%SETUP%" /AllUsers /S /D=%AEIGEN%
set RC=!ERRORLEVEL!
echo EXIT 13c !RC! >> %LOG%
if not "!RC!"=="0" call :fail "13c: Setup /AllUsers /S /D=%AEIGEN% Exit !RC!"
if not exist "%AEIGEN%\lumen.exe" call :fail "13c: %AEIGEN%\lumen.exe fehlt"
if exist "%AINST%\" (
    call :fail "13c: %AINST% noch da, zwei Kopien"
    dir /s /b "%AINST%" >> %LOG% 2>&1
)
set RV=
call :regval "%AKEY%" InstallLocation
echo HKLM InstallLocation: [!RV!] >> %LOG%
if /i not "!RV!"=="%AEIGEN%" call :fail "13c: HKLM InstallLocation ist [!RV!], erwartet [%AEIGEN%]"
if not exist "%ALNK%" call :fail "13c: Startmenue-Verknuepfung fuer alle fehlt"
echo --- 13c zurueck: Setup /AllUsers /S /D=%AINST% >> %LOG%
start "" /wait "%WORK%\%SETUP%" /AllUsers /S /D=%AINST%
set RC=!ERRORLEVEL!
echo EXIT 13c zurueck !RC! >> %LOG%
if not "!RC!"=="0" call :fail "13c: Setup /AllUsers /S /D=%AINST% Exit !RC!"
if not exist "%AINST%\lumen.exe" call :fail "13c: %AINST%\lumen.exe fehlt"
if exist "%AEIGEN%\" (
    call :fail "13c: %AEIGEN% noch da, zwei Kopien"
    dir /s /b "%AEIGEN%" >> %LOG% 2>&1
)
set RV=
call :regval "%AKEY%" InstallLocation
echo HKLM InstallLocation: [!RV!] >> %LOG%
if /i not "!RV!"=="%AINST%" call :fail "13c: HKLM InstallLocation ist [!RV!], erwartet [%AINST%]"

rem ---------------------------------------------------------------- 14 Laufpruefung fuer alle
call :schritt 14 "Laufpruefung fuer alle"
start "" "%AINST%\lumen.exe"
powershell -NoProfile -Command "Start-Sleep -Seconds 5"
tasklist /fi "imagename eq lumen.exe" | find /i "lumen.exe" >nul
if errorlevel 1 call :fail "14: lumen.exe laeuft nicht"
start "" /wait "%AINST%\uninstall.exe" /S _?=%AINST%
set RC=!ERRORLEVEL!
echo EXIT 14 uninstall !RC! >> %LOG%
if not "!RC!"=="2" call :fail "14: uninstall.exe /S bei laufendem Lumen: Exit !RC!, erwartet 2"
if not exist "%AINST%\lumen.exe" call :fail "14: lumen.exe nach abgebrochener Deinstallation weg"
start "" /wait "%WORK%\%SETUP%" /S /CurrentUser
set RC=!ERRORLEVEL!
echo EXIT 14 setup !RC! >> %LOG%
if not "!RC!"=="2" call :fail "14: Setup /S /CurrentUser bei laufendem Lumen: Exit !RC!, erwartet 2"
if exist "%INST%\" call :fail "14: %INST% angelegt"
reg query "%AKEY%" /reg:64 >nul 2>&1
if errorlevel 1 call :fail "14: HKLM-Schluessel weg"
taskkill /IM lumen.exe /F >> %LOG% 2>&1
powershell -NoProfile -Command "Start-Sleep -Seconds 3"

rem ---------------------------------------------------------------- 15 Wechsel zurueck
call :schritt 15 "Setup /S /CurrentUser, Wechsel zurueck"
start "" /wait "%WORK%\%SETUP%" /S /CurrentUser
set RC=!ERRORLEVEL!
echo EXIT 15 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "15: Setup /S /CurrentUser Exit !RC!"
set WW_OK=0
call :warte_weg "%AINST%" "%AKEY%"
if not "!WW_OK!"=="1" call :fail "warte_weg %AINST% nicht zu Ende gelaufen"
if exist "%AINST%\" (
    call :fail "15: %AINST% noch da"
    dir /s /b "%AINST%" >> %LOG% 2>&1
)
reg query "%AKEY%" /reg:64 >nul 2>&1
if not errorlevel 1 call :fail "15: HKLM-Schluessel noch da"
if exist "%ALNK%" call :fail "15: Startmenue-Verknuepfung fuer alle noch da"
if exist "%ADESK%" call :fail "15: Desktop-Verknuepfung fuer alle noch da"
if not exist "%INST%\lumen.exe" call :fail "15: %INST%\lumen.exe fehlt"
set RV=
call :regval "%KEY%" DisplayVersion
echo HKCU DisplayVersion: [!RV!] >> %LOG%
if not "!RV!"=="%V%" call :fail "15: HKCU DisplayVersion ist [!RV!], erwartet [%V%]"

rem ---------------------------------------------------------------- 16 Deinstallation Nur fuer mich
call :schritt 16 "uninstall.exe /S Nur fuer mich"
start "" /wait "%INST%\uninstall.exe" /S
set RC=!ERRORLEVEL!
echo EXIT 16 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "16: uninstall.exe /S Exit !RC!"
set WW_OK=0
call :warte_weg "%INST%" "%KEY%"
if not "!WW_OK!"=="1" call :fail "warte_weg %INST% nicht zu Ende gelaufen"
if exist "%INST%\" call :fail "16: %INST% noch da"
reg query "%KEY%" /reg:64 >nul 2>&1
if not errorlevel 1 call :fail "16: HKCU-Schluessel noch da"
if exist "%LNK%" call :fail "16: Startmenue-Verknuepfung noch da"

rem ---------------------------------------------------------------- 17 Deinstallation fuer alle
call :schritt 17 "Setup /AllUsers /S, dann uninstall.exe /S fuer alle"
start "" /wait "%WORK%\%SETUP%" /AllUsers /S
set RC=!ERRORLEVEL!
echo EXIT 17 setup !RC! >> %LOG%
if not "!RC!"=="0" call :fail "17: Setup /AllUsers /S Exit !RC!"
if not exist "%AINST%\uninstall.exe" call :fail "17: %AINST%\uninstall.exe fehlt"
start "" /wait "%AINST%\uninstall.exe" /S
set RC=!ERRORLEVEL!
echo EXIT 17 uninstall !RC! >> %LOG%
if not "!RC!"=="0" call :fail "17: uninstall.exe /S fuer alle Exit !RC!"
set WW_OK=0
call :warte_weg "%AINST%" "%AKEY%"
if not "!WW_OK!"=="1" call :fail "warte_weg %AINST% nicht zu Ende gelaufen"
if exist "%AINST%\" call :fail "17: %AINST% noch da"
reg query "%AKEY%" /reg:64 >nul 2>&1
if not errorlevel 1 call :fail "17: HKLM-Schluessel noch da"
if exist "%ALNK%" call :fail "17: Startmenue-Verknuepfung fuer alle noch da"
if exist "%MARKER%" (
    echo marker.txt noch da >> %LOG%
) else (
    call :fail "17: marker.txt geloescht, Nutzerdaten angefasst"
)
set DATA_N=0
for /f %%F in ('dir /b /a "%DATA%" 2^>nul') do set /a DATA_N+=1
echo Eintraege in %DATA%: !DATA_N! >> %LOG%
if "!DATA_N!"=="0" call :fail "17: %DATA% leer"

:ende
echo. >> %LOG%
echo GESAMT FAILED=!FAILED! >> %LOG%
if exist %WORK%\st\catalog-selftest.json copy /y %WORK%\st\catalog-selftest.json %SHARE%\catalog-selftest.json >nul
copy /y %LOG% %SHARE%\install-result.txt >nul
endlocal
exit /b 0

:fail
if "%~1"=="__kanarie__" (
    set K_FAIL=1
    exit /b 0
)
echo FEHLER: %~1 >> %LOG%
set FAILED=1
exit /b 0

rem Schritt beginnen: Kopf und Zeit ins Log, Zwischenstand nach progress.log.
:schritt
echo. >> %LOG%
echo === %~1 %~2 START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
set K_SCHRITT=1
exit /b 0

rem RV = Wert %2 unter Schluessel %1, 64-Bit-Sicht; leer, wenn er fehlt.
:regval
set RV=
for /f "tokens=2,*" %%A in ('reg query "%~1" /v %~2 /reg:64 2^>nul ^| findstr /c:"%~2"') do set "RV=%%B"
exit /b 0

rem Genau ein Uninstall-Schluessel, der fuer alle (HKLM, 64 Bit), mit Version %V%.
:nur_hklm
set RV=
call :regval "%AKEY%" DisplayVersion
echo HKLM DisplayVersion: [!RV!] >> %LOG%
if not "!RV!"=="%V%" call :fail "%~1: HKLM DisplayVersion ist [!RV!], erwartet [%V%]"
reg query "%KEY%" /reg:64 >nul 2>&1
if not errorlevel 1 call :fail "%~1: HKCU-Schluessel da, erwartet nur HKLM"
reg query "%WOWKEY%" /reg:64 >nul 2>&1
if not errorlevel 1 call :fail "%~1: WOW6432Node-Schluessel da, erwartet nur HKLM"
set NH_OK=1
exit /b 0

rem Warten, bis Ordner %1 weg ist (bis 30 s; die Kopie des Deinstallers in %%TEMP%% arbeitet weiter),
rem danach bis 30 s, bis Schluessel %2 weg ist (DeleteRegKey laeuft nach RMDir). Der Aufrufer setzt
rem WW_OK vorher auf 0 und prueft danach den Merker und Ordner/Schluessel selbst.
:warte_weg
set WN=0
:warte_weg_schleife
if not exist "%~1\" goto warte_weg_ende
set /a WN+=1
if !WN! GEQ 30 goto warte_weg_ende
powershell -NoProfile -Command "Start-Sleep -Seconds 1"
goto warte_weg_schleife
:warte_weg_ende
echo gewartet auf %~1: !WN! s >> %LOG%
set WK=0
:warte_weg_schluessel
reg query "%~2" /reg:64 >nul 2>&1
if errorlevel 1 goto warte_weg_schluessel_ende
set /a WK+=1
if !WK! GEQ 30 goto warte_weg_schluessel_ende
powershell -NoProfile -Command "Start-Sleep -Seconds 1"
goto warte_weg_schluessel
:warte_weg_schluessel_ende
echo gewartet auf %~2: !WK! s >> %LOG%
set WW_OK=1
exit /b 0

rem Letzte Marke der Datei: Kanarienvogel fuer das Dateiende.
:kanarie_ende
set K_ENDE=1
exit /b 0
