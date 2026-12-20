@echo off
rem N10 Task 10: Installationstest des NSIS-Setups (Muster .win-test\oem\install.bat).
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

if exist %WORK% rmdir /s /q %WORK%
mkdir %WORK%
echo === lumen Installationstest %DATE% %TIME% > %LOG%
ver >> %LOG%
echo INST=%INST% >> %LOG%

set V=
if exist %SHARE%\VERSION.txt set /p V=<%SHARE%\VERSION.txt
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

rem ---------------------------------------------------------------- 1 stille Installation
echo. >> %LOG%
echo === 1 %SETUP% /S START %TIME% >> %LOG%
start "" /wait "%WORK%\%SETUP%" /S
set RC=!ERRORLEVEL!
echo EXIT 1 !RC! >> %LOG%
if not "!RC!"=="0" call :fail "Setup /S Exit !RC!"
dir /s /b "%INST%" >> %LOG% 2>&1

rem ---------------------------------------------------------------- 2 Binary und Version
echo. >> %LOG%
echo === 2 lumen.exe --version >> %LOG%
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
echo === 3 Startmenue und Registry >> %LOG%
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
echo === 4 where vcruntime140.dll, nur Bericht >> %LOG%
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
echo === 6 Marker in %DATA% >> %LOG%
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
echo === 9 nach der Deinstallation >> %LOG%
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

:ende
echo. >> %LOG%
echo GESAMT FAILED=!FAILED! >> %LOG%
if exist %WORK%\st\catalog-selftest.json copy /y %WORK%\st\catalog-selftest.json %SHARE%\catalog-selftest.json >nul
copy /y %LOG% %SHARE%\install-result.txt >nul
endlocal
exit /b 0

:fail
echo FEHLER: %~1 >> %LOG%
set FAILED=1
exit /b 0
