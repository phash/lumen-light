@echo off
rem Windows-Check (N0 S4, erweitert in N2 Task 14 und N3 Task 21): Testbinaries
rem von lumen-raw, lumen-gpu, lumen-core, lumen-sidecar und der App (kittest)
rem plus lumen-bench und der Selbsttest von lumen.exe auf DX12 (in der VM: WARP).
rem Laeuft beim ersten Boot der tb-win-Kopie. Share = \\host.lan\Data (= .win-test\share).
rem install-result.txt wird erst ganz am Ende geschrieben (tb-win wartet darauf).
rem FAILED=1 bei: Kopierfehler, keinen Testbinaries, einem Testbinary mit
rem Exit ungleich 0 oder mit 0 Tests, fehlendem Golden-Ordner, fehlender Bench-JSON,
rem SKIP-Zeilen "(Windows)" ungleich windows-skips.expected (Ruling 17),
rem fehlendem selftest.json oder einem Fehler darin (selftest.ps1, Ruling 18),
rem N6 (Task 22): fehlendem catalog-selftest.json oder falschen Zahlen darin
rem (selftest.ps1 -Catalog, Karte per subst K:); N7 (Task 16): fehlenden bzw.
rem falschen Feldern loupe_tile_hash, loupe_tile_colors, presets_default, batch_applied.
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
rem N4: jede Golden-PNG einzeln (goldens-png.expected aus build-windows.sh).
set PNG_LIST=%WORK%\repo\tests-fixtures\goldens-png.expected
if not exist %PNG_LIST% (
    echo FEHLER: goldens-png.expected fehlt, build-windows.sh unvollstaendig? >> %LOG%
    set FAILED=1
) else (
    set PCOUNT=0
    for /f "usebackq delims=" %%P in ("%PNG_LIST%") do (
        if exist "%GOLDEN_DIR%\%%P" (
            set /a PCOUNT+=1
        ) else (
            echo FEHLER: Golden-PNG %%P fehlt >> %LOG%
            set FAILED=1
        )
    )
    echo Golden-PNGs vorhanden: !PCOUNT! >> %LOG%
    if !PCOUNT! EQU 0 (
        echo FEHLER: keine Golden-PNGs >> %LOG%
        set FAILED=1
    )
)

set COUNT=0
for %%F in (%WORK%\bin\test_*.exe) do (
    set /a COUNT+=1
    set OUT=%WORK%\out\%%~nF.txt
    echo. >> %LOG%
    echo === %%~nF >> %LOG%
    echo START %%~nF !TIME! >> %LOG%
    "%%F" --nocapture --test-threads=1 > "!OUT!" 2>&1
    set RC=!ERRORLEVEL!
    type "!OUT!" >> %LOG%
    echo EXIT %%~nF !RC! ENDE !TIME! >> %LOG%
    rem N5: Zwischenstand nach jedem Binary auf den Share (Laufzeit je Binary
    rem sichtbar, auch wenn tb-win vor install-result.txt aufgibt).
    copy /y %LOG% %SHARE%\progress.log >nul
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

rem Ruling 17: Rechte-Tests gibt es unter Windows nicht; ihre SKIP-Zeilen
rem werden gezaehlt und gelistet, nur eine Abweichung ist ein Fehler.
echo. >> %LOG%
echo === SKIP-Zeilen Windows >> %LOG%
copy /y "%~dp0windows-skips.ps1" %WORK%\windows-skips.ps1 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File %WORK%\windows-skips.ps1 -Out %WORK%\out -Expected %WORK%\repo\windows-skips.expected >> %LOG% 2>&1
set RC=!ERRORLEVEL!
echo EXIT windows-skips !RC! >> %LOG%
if not "!RC!"=="0" set FAILED=1

rem Selbsttest: Fenster, Laden, Render gegen Golden, Begleitdatei, Datenordner,
rem Software-Adapter (Fallback auf Nutzersitzung bzw. ohne Fenster: Ruling 18).
echo. >> %LOG%
echo === lumen --selftest START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
copy /y "%~dp0selftest.ps1" %WORK%\selftest.ps1 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File %WORK%\selftest.ps1 -Work %WORK% >> %LOG% 2>&1
set RC=!ERRORLEVEL!
echo EXIT selftest !RC! >> %LOG%
if not "!RC!"=="0" set FAILED=1
if not exist %WORK%\selftest.json echo FEHLER: selftest.json fehlt >> %LOG%
if not exist %WORK%\selftest.json set FAILED=1

rem N6 Katalog-Selbsttest: "Karte" K: = subst auf C:\lumen-card mit
rem DCIM\100NIKON\ und 3 Korpus-Dateien (subst meldet DRIVE_FIXED wie ein
rem CFexpress-Leser, A48). Referenz-Ordner, Watcher-Baum und Pruefung der
rem Zahlen in selftest.ps1 -Catalog.
echo. >> %LOG%
echo === lumen --selftest-catalog START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
set CARD=C:\lumen-card
if exist %CARD% rmdir /s /q %CARD%
mkdir %CARD%\DCIM\100NIKON
set RAWS=%WORK%\repo\tests-fixtures\raw-samples
copy /y %RAWS%\Nikon_1_S2_portrait.NEF %CARD%\DCIM\100NIKON\ >nul
copy /y %RAWS%\Olympus_E-M5.ORF %CARD%\DCIM\100NIKON\ >nul
copy /y %RAWS%\Canon_EOS_R.CR3 %CARD%\DCIM\100NIKON\ >nul
dir /b %CARD%\DCIM\100NIKON >> %LOG% 2>&1
subst K: /D >nul 2>&1
subst K: %CARD%
set RC=!ERRORLEVEL!
echo subst K: Exit !RC! >> %LOG%
subst >> %LOG% 2>&1
if not "!RC!"=="0" set FAILED=1
powershell -NoProfile -ExecutionPolicy Bypass -File %WORK%\selftest.ps1 -Work %WORK% -Catalog >> %LOG% 2>&1
set RC=!ERRORLEVEL!
echo EXIT selftest-catalog !RC! ENDE %TIME% >> %LOG%
if not "!RC!"=="0" set FAILED=1
if not exist %WORK%\catalog-selftest.json echo FEHLER: catalog-selftest.json fehlt >> %LOG%
if not exist %WORK%\catalog-selftest.json set FAILED=1
rem N7 Task 16: neue Felder loupe_tile_hash (64 hex), loupe_tile_colors > 1 (R2 tooling), presets_default 20, batch_applied 2.
powershell -NoProfile -Command "$j = Get-Content '%WORK%\catalog-selftest.json' -Raw | ConvertFrom-Json; if (($j.loupe_tile_hash -match '^[0-9a-f]{64}$') -and ($j.loupe_tile_colors -gt 1) -and ($j.presets_default -eq 20) -and ($j.batch_applied -eq 2)) { 'N7-Felder ok: ' + $j.loupe_tile_hash; exit 0 } else { 'FEHLER: N7-Felder loupe_tile_hash=' + $j.loupe_tile_hash + ' loupe_tile_colors=' + $j.loupe_tile_colors + ' presets_default=' + $j.presets_default + ' batch_applied=' + $j.batch_applied; exit 1 }" >> %LOG% 2>&1
set RC=!ERRORLEVEL!
if not "!RC!"=="0" set FAILED=1
subst K: /D >nul 2>&1
rmdir /s /q %CARD%

echo. >> %LOG%
echo === lumen-bench START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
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
echo --- lumen-bench --gate testbox, nur Information, START %TIME% >> %LOG%
copy /y %LOG% %SHARE%\progress.log >nul
%WORK%\bin\lumen-bench.exe --gate testbox --allow-software --runs 3 --out %WORK%\bench-windows-gate.json Nikon_Z6III_lossless.NEF >> %LOG% 2>&1
echo EXIT lumen-bench-gate !ERRORLEVEL! nicht gewertet, ENDE %TIME% >> %LOG%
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
if exist %WORK%\selftest.json copy /y %WORK%\selftest.json %SHARE%\selftest.json >nul
if exist %WORK%\catalog-selftest.json copy /y %WORK%\catalog-selftest.json %SHARE%\catalog-selftest.json >nul
copy /y %LOG% %SHARE%\install-result.txt >nul
endlocal
