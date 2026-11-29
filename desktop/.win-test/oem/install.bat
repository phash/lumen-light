@echo off
rem Windows-Check (N0 S4, erweitert in N2 Task 14): Testbinaries von lumen-raw,
rem lumen-gpu und lumen-core plus lumen-bench auf DX12 (in der VM: WARP).
rem Laeuft beim ersten Boot der tb-win-Kopie. Share = \\host.lan\Data (= .win-test\share).
rem install-result.txt wird erst ganz am Ende geschrieben (tb-win wartet darauf).
rem FAILED=1 bei: Kopierfehler, keinen Testbinaries, einem Testbinary mit
rem Exit ungleich 0 oder mit 0 Tests, fehlendem Golden-Ordner, fehlender Bench-JSON.
setlocal EnableDelayedExpansion

set SHARE=\\host.lan\Data
set WORK=C:\lumen-test
set LOG=%WORK%\result.log
set FAILED=0

if exist %WORK% rmdir /s /q %WORK%
mkdir %WORK%
mkdir %WORK%\out
echo === lumen Windows-Check %DATE% %TIME% > %LOG%
ver >> %LOG%

rem Lokal kopieren: Netzpfad ist langsam und manche Tests oeffnen Dateien mehrfach.
rem robocopy: Exit-Code ab 8 = Fehler, 0 bis 7 = Erfolg.
robocopy %SHARE%\bin %WORK%\bin /e /njh /njs /nfl /ndl >nul
set RC=!ERRORLEVEL!
echo robocopy bin: Exit !RC! >> %LOG%
if !RC! GEQ 8 (
    echo FEHLER: robocopy bin fehlgeschlagen >> %LOG%
    set FAILED=1
)
robocopy %SHARE%\repo %WORK%\repo /e /njh /njs /nfl /ndl >nul
set RC=!ERRORLEVEL!
echo robocopy repo: Exit !RC! >> %LOG%
if !RC! GEQ 8 (
    echo FEHLER: robocopy repo fehlgeschlagen >> %LOG%
    set FAILED=1
)

rem Gilt fuer jedes Testbinary: Fixtures unter repo\, fehlende Korpus-Dateien
rem sind ein Fehler (kein SKIP), insta-Snapshots unter repo\desktop.
set LUMEN_REPO_ROOT=%WORK%\repo
set LUMEN_REQUIRE_FIXTURES=1
set INSTA_WORKSPACE_ROOT=%WORK%\repo\desktop
set INSTA_UPDATE=no
rem Nur DX12 zulassen, damit das Ergebnis wirklich fuer DX12 gilt.
set WGPU_BACKEND=dx12
set RUST_BACKTRACE=1

echo LUMEN_REPO_ROOT=%LUMEN_REPO_ROOT% LUMEN_REQUIRE_FIXTURES=%LUMEN_REQUIRE_FIXTURES% INSTA_WORKSPACE_ROOT=%INSTA_WORKSPACE_ROOT% WGPU_BACKEND=%WGPU_BACKEND% >> %LOG%
echo --- Grafikadapter WMI >> %LOG%
powershell -NoProfile -Command "Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name + ' / ' + $_.DriverVersion }" >> %LOG% 2>&1
echo --- Binaries >> %LOG%
dir /b %WORK%\bin >> %LOG% 2>&1
echo --- RAW-Fixtures >> %LOG%
dir /b %WORK%\repo\tests-fixtures\raw-samples >> %LOG% 2>&1

echo --- Golden-Fixtures >> %LOG%
set GOLDEN_LIST=%WORK%\repo\tests-fixtures\goldens.expected
set GOLDEN_DIR=%WORK%\repo\tests-fixtures\goldens
if not exist %GOLDEN_DIR%\sets.json (
    echo FEHLER: goldens\sets.json fehlt >> %LOG%
    set FAILED=1
)
if not exist %GOLDEN_LIST% (
    echo FEHLER: goldens.expected fehlt, build-windows.sh unvollstaendig? >> %LOG%
    set FAILED=1
) else (
    set GCOUNT=0
    for /f "usebackq delims=" %%G in ("%GOLDEN_LIST%") do (
        if exist "%GOLDEN_DIR%\%%G\source.rgb16" (
            set /a GCOUNT+=1
            echo %%G >> %LOG%
        ) else (
            echo FEHLER: Golden-Ordner %%G fehlt oder ohne source.rgb16 >> %LOG%
            set FAILED=1
        )
    )
    echo Golden-Ordner vorhanden: !GCOUNT! >> %LOG%
    if !GCOUNT! EQU 0 (
        echo FEHLER: keine Golden-Ordner >> %LOG%
        set FAILED=1
    )
)

set COUNT=0
for %%F in (%WORK%\bin\test_*.exe) do (
    set /a COUNT+=1
    set OUT=%WORK%\out\%%~nF.txt
    echo. >> %LOG%
    echo === %%~nF >> %LOG%
    "%%F" --nocapture --test-threads=1 > "!OUT!" 2>&1
    set RC=!ERRORLEVEL!
    type "!OUT!" >> %LOG%
    echo EXIT %%~nF !RC! >> %LOG%
    if not "!RC!"=="0" set FAILED=1
    rem Ein Binary ohne Tests prueft nichts: das ist ein Fehler.
    findstr /r /c:"^running 0 tests" "!OUT!" >nul
    if not errorlevel 1 (
        echo FEHLER: %%~nF hat 0 Tests >> %LOG%
        set FAILED=1
    )
    findstr /c:"test result: ok" "!OUT!" >nul
    if errorlevel 1 (
        echo FEHLER: %%~nF ohne "test result: ok" >> %LOG%
        set FAILED=1
    )
)
echo. >> %LOG%
echo Testbinaries ausgefuehrt: !COUNT! >> %LOG%
if !COUNT! EQU 0 (
    echo FEHLER: keine Testbinaries gefunden, share\bin leer? >> %LOG%
    set FAILED=1
)

echo. >> %LOG%
echo === lumen-bench >> %LOG%
rem Ohne Klammer-Block: eine ")" in echo/rem wuerde einen Block vorzeitig schliessen.
if exist %WORK%\repo\tests-fixtures\raw-samples\ goto bench_run
echo FEHLER: raw-samples fehlt, lumen-bench uebersprungen >> %LOG%
set FAILED=1
goto bench_done
:bench_run
rem pushd setzt ERRORLEVEL bei Erfolg nicht zurueck, daher vorher pruefen.
pushd %WORK%\repo\tests-fixtures\raw-samples
%WORK%\bin\lumen-bench.exe --runs 3 --out %WORK%\bench-windows.json Nikon_D7100.NEF Sony_A7M3.ARW Nikon_Z6III_lossless.NEF >> %LOG% 2>&1
set RC=!ERRORLEVEL!
echo EXIT lumen-bench !RC! >> %LOG%
if not "!RC!"=="0" set FAILED=1
rem Gate auf WARP nur zur Information, Ruling 12: Software-Adapter gibt
rem SKIP core_p95, Decode-Zeiten in der VM sind kein Ziel. Exit wird nicht gewertet.
echo --- lumen-bench --gate testbox, nur Information >> %LOG%
%WORK%\bin\lumen-bench.exe --gate testbox --runs 3 --out %WORK%\bench-windows-gate.json Nikon_Z6III_lossless.NEF >> %LOG% 2>&1
echo EXIT lumen-bench-gate !ERRORLEVEL! nicht gewertet >> %LOG%
popd
:bench_done
if not exist %WORK%\bench-windows.json (
    echo FEHLER: bench-windows.json fehlt >> %LOG%
    set FAILED=1
)

echo. >> %LOG%
echo === bench-windows.json >> %LOG%
if exist %WORK%\bench-windows.json type %WORK%\bench-windows.json >> %LOG%

echo. >> %LOG%
echo GESAMT FAILED=!FAILED! >> %LOG%

if exist %WORK%\bench-windows.json copy /y %WORK%\bench-windows.json %SHARE%\bench-windows.json >nul
if exist %WORK%\bench-windows-gate.json copy /y %WORK%\bench-windows-gate.json %SHARE%\bench-windows-gate.json >nul
copy /y %LOG% %SHARE%\install-result.txt >nul
endlocal
