# Selbsttest von lumen.exe in der Windows-VM (Plan Task 21, Ruling 8 und 18).
#
# Aus install.bat:              selftest.ps1 -Work C:\lumen-test
# Ein Versuch (auch schtasks):  selftest.ps1 -Work C:\lumen-test -Run <Ordner> [-Headless]
# Katalog (N6 Task 22):         selftest.ps1 -Work C:\lumen-test -Catalog
#   (install.bat hat vorher K: per subst auf C:\lumen-card mit DCIM\100NIKON\
#   gelegt; hier: Referenz-Ordner C:\lumen-ref, Watcher-Baum C:\lumen-watch mit
#   10 000 leeren Dateien in 50 Unterordnern, Lauf, Pruefung der Zahlen.)
#
# Reihenfolge nach Ruling 18: (1) direkt im Kontext von install.bat; scheitert
# dort der Schritt `window` (oder fehlt selftest.json), (2) in der Sitzung des
# angemeldeten Nutzers per `schtasks /it`; scheitert auch das, (3) ohne
# Fenster mit LUMEN_SELFTEST_HEADLESS=1 (`window` = "nicht pruefbar", BEFUND).
# Ein anderer gescheiterter Schritt beendet sofort mit Fehler.
# Exit 0 = Selbsttest ok, 1 = Fehler. Der entscheidende Bericht liegt danach
# unter <Work>\selftest.json.
param(
    [Parameter(Mandatory = $true)][string]$Work,
    [string]$Run = '',
    [switch]$Headless,
    [switch]$Catalog
)

$Bild = Join-Path $Work 'repo\tests-fixtures\raw-samples\Nikon_D7100.NEF'
$Exe = Join-Path $Work 'bin\lumen.exe'

# Ein Lauf von lumen.exe in $Dir (selftest.json landet im aktuellen Ordner).
# Daten- und Konfigordner liegen im Versuchsordner, nie im Profil.
function Invoke-Versuch([string]$Dir, [bool]$Ohne) {
    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    $env:LUMEN_REPO_ROOT = Join-Path $Work 'repo'
    $env:LUMEN_DATA_DIR = Join-Path $Dir 'data'
    $env:LUMEN_CONFIG_DIR = Join-Path $Dir 'config'
    $env:WGPU_BACKEND = 'dx12'
    $env:RUST_BACKTRACE = '1'
    if ($Ohne) {
        $env:LUMEN_SELFTEST_HEADLESS = '1'
    } else {
        Remove-Item Env:LUMEN_SELFTEST_HEADLESS -ErrorAction SilentlyContinue
    }
    Push-Location $Dir
    cmd /c "`"$Exe`" --selftest `"$Bild`" > ausgabe.txt 2>&1"
    $rc = $LASTEXITCODE
    Pop-Location
    # Zuletzt: exit.txt meldet dem Wartenden (schtasks) das Ende.
    Set-Content -Path (Join-Path $Dir 'exit.txt') -Value $rc
}

# Bericht auswerten: $script:Rc = 0 ok, 1 Fehler, 2 Fenster gescheitert,
# 3 kein Bericht.
function Test-Bericht([string]$Dir) {
    $aus = Join-Path $Dir 'ausgabe.txt'
    if (Test-Path $aus) {
        Write-Output '  Ausgabe (letzte 40 Zeilen):'
        Get-Content $aus -Tail 40 | ForEach-Object { Write-Output ('    ' + $_) }
    }
    $exit = Join-Path $Dir 'exit.txt'
    if (Test-Path $exit) { Write-Output ('  Exit lumen.exe: ' + (Get-Content $exit -Raw).Trim()) }
    $f = Join-Path $Dir 'selftest.json'
    if (-not (Test-Path $f)) {
        Write-Output "  selftest.json fehlt in $Dir"
        $script:Rc = 3
        return
    }
    $j = Get-Content $f -Raw | ConvertFrom-Json
    Write-Output ('  ok=' + $j.ok + ' adapter=' + $j.adapter)
    foreach ($s in $j.steps) {
        Write-Output ('    ' + $s.name + ' ok=' + $s.ok + ' ' + $s.detail)
    }
    $w = $j.steps | Where-Object { $_.name -eq 'window' }
    # Fenster zuerst: ohne Frame ist auch der Adapter leer (Ruling 18).
    # Die VM hat keine GPU: ein anderer Adapter als WARP ist ein Fehler.
    if ((-not $w.ok) -and ($w.detail -ne 'nicht pruefbar')) {
        $script:Rc = 2
    } elseif ($j.adapter -ne 'Microsoft Basic Render Driver') {
        Write-Output ('  FEHLER: Adapter ist nicht Microsoft Basic Render Driver: ' + $j.adapter)
        $script:Rc = 1
    } elseif ($j.ok) {
        $script:Rc = 0
    } else {
        $script:Rc = 1
    }
    Copy-Item -Force $f (Join-Path $Work 'selftest.json')
}

# N6 Katalog-Selbsttest ohne Fenster: Exit 0 = alle Schritte ok und die
# erwarteten Zahlen (2 Referenz-Bilder, 3 kopiert, 3 beim zweiten Lauf
# uebersprungen, 3 Sterne, Karte path:K:\, Watcher <= 5000 ms).
function Invoke-Katalog {
    $korpus = Join-Path $Work 'repo\tests-fixtures\raw-samples'
    $ref = 'C:\lumen-ref'
    $watch = 'C:\lumen-watch'
    $dir = Join-Path $Work 'st-katalog'
    foreach ($d in @($ref, $watch, $dir)) {
        if (Test-Path $d) { Remove-Item -Recurse -Force $d }
        New-Item -ItemType Directory -Force -Path $d | Out-Null
    }
    foreach ($n in @('Nikon_D7100.NEF', 'Sony_A7M3.ARW')) {
        Copy-Item (Join-Path $korpus $n) $ref
    }
    $t0 = Get-Date
    for ($i = 0; $i -lt 10000; $i++) {
        $sub = Join-Path $watch ('{0:D2}' -f [int][math]::Floor($i / 200))
        if (($i % 200) -eq 0) { New-Item -ItemType Directory -Force -Path $sub | Out-Null }
        New-Item -ItemType File -Path (Join-Path $sub ('IMG_{0:D5}.JPG' -f ($i + 1))) | Out-Null
    }
    Write-Output ('  Watcher-Baum angelegt: ' + (Get-ChildItem -Recurse -File $watch).Count + ' Dateien in ' + [int]((Get-Date) - $t0).TotalSeconds + ' s')
    # N7 Task 16: Bestand des Referenz-Ordners (Name, Groesse, SHA-256) vor dem Lauf.
    $vorher = Get-ChildItem -File $ref | Sort-Object Name | ForEach-Object { $_.Name + ' ' + $_.Length + ' ' + (Get-FileHash -Algorithm SHA256 $_.FullName).Hash }
    $env:LUMEN_REPO_ROOT = Join-Path $Work 'repo'
    $env:LUMEN_DATA_DIR = Join-Path $dir 'data'
    $env:LUMEN_CACHE_DIR = Join-Path $dir 'cache'
    $env:LUMEN_CONFIG_DIR = Join-Path $dir 'config'
    $env:LUMEN_SELFTEST_WATCH = $watch
    $env:RUST_BACKTRACE = '1'
    Remove-Item Env:LUMEN_CARD_ROOTS -ErrorAction SilentlyContinue
    Push-Location $dir
    cmd /c "`"$Exe`" --selftest-catalog `"$ref`" > ausgabe.txt 2>&1"
    $rc = $LASTEXITCODE
    Pop-Location
    Write-Output ('  Exit lumen.exe: ' + $rc)
    Get-Content (Join-Path $dir 'ausgabe.txt') -Tail 40 | ForEach-Object { Write-Output ('    ' + $_) }
    Write-Output '  XMP im Referenz-Ordner:'
    Get-ChildItem $ref | ForEach-Object { Write-Output ('    ' + $_.Name) }
    # Referenz-Ordner unveraendert bis auf das N6-XMP, keine .lumen darin.
    $nachher = Get-ChildItem -File $ref | Where-Object { $_.Name -ne 'Nikon_D7100.xmp' } | Sort-Object Name | ForEach-Object { $_.Name + ' ' + $_.Length + ' ' + (Get-FileHash -Algorithm SHA256 $_.FullName).Hash }
    $refFehler = 0
    if ((@($vorher) -join '|') -ne (@($nachher) -join '|')) {
        Write-Output ('  FEHLER: Referenz-Ordner veraendert: vorher ' + (@($vorher) -join '; ') + ' / nachher ' + (@($nachher) -join '; '))
        $refFehler = 1
    }
    $lumenRef = @(Get-ChildItem -Recurse -File $ref -Filter '*.lumen')
    if ($lumenRef.Count -ne 0) {
        Write-Output ('  FEHLER: .lumen im Referenz-Ordner: ' + ($lumenRef.Name -join ', '))
        $refFehler = 1
    }
    Remove-Item -Recurse -Force $watch, $ref -ErrorAction SilentlyContinue
    $f = Join-Path $dir 'catalog-selftest.json'
    if (-not (Test-Path $f)) {
        Write-Output '  FEHLER: catalog-selftest.json fehlt'
        $script:KatalogRc = 1
        return
    }
    Copy-Item -Force $f (Join-Path $Work 'catalog-selftest.json')
    $j = Get-Content $f -Raw | ConvertFrom-Json
    $fehler = $refFehler
    foreach ($s in $j.steps) {
        Write-Output ('    ' + $s.name + ' ok=' + $s.ok + ' value=' + $s.value + ' ' + $s.detail)
        if (-not $s.ok) { $fehler = 1 }
    }
    $soll = @{ referenz_import = 2; kamera_import = 3; duplikat_zweiter_lauf = 3; bewertung = 3; presets_default = 20; batch_applied = 2 }
    foreach ($k in $soll.Keys) {
        $s = $j.steps | Where-Object { $_.name -eq $k }
        if ($s.value -ne $soll[$k]) {
            Write-Output ('  FEHLER: ' + $k + ' = ' + $s.value + ', erwartet ' + $soll[$k])
            $fehler = 1
        }
    }
    # N7 Task 16: Felder der Lupe, Presets und des Batch.
    if (-not ($j.loupe_tile_hash -match '^[0-9a-f]{64}$')) {
        Write-Output ('  FEHLER: loupe_tile_hash = ' + $j.loupe_tile_hash)
        $fehler = 1
    }
    # Abschluss-Review R2 tooling: leere/einfarbige Kachel hat auch einen Hash.
    if (-not ($j.loupe_tile_colors -gt 1)) {
        Write-Output ('  FEHLER: loupe_tile_colors = ' + $j.loupe_tile_colors + ', erwartet > 1')
        $fehler = 1
    }
    if ($j.presets_default -ne 20) {
        Write-Output ('  FEHLER: presets_default = ' + $j.presets_default + ', erwartet 20')
        $fehler = 1
    }
    if ($j.batch_applied -ne 2) {
        Write-Output ('  FEHLER: batch_applied = ' + $j.batch_applied + ', erwartet 2')
        $fehler = 1
    }
    $neben = (@($j.batch_sidecars) -join ',')
    if ($neben -ne 'Canon_EOS_R.CR3.lumen,Nikon_1_S2_portrait.NEF.lumen') {
        Write-Output ('  FEHLER: batch_sidecars = ' + $neben)
        $fehler = 1
    }
    Write-Output ('  loupe_tile_hash=' + $j.loupe_tile_hash + ' loupe_tile_colors=' + $j.loupe_tile_colors + ' presets_default=' + $j.presets_default + ' batch_applied=' + $j.batch_applied + ' batch_sidecars=' + $neben)
    $karte = ($j.steps | Where-Object { $_.name -eq 'karte_erkannt' }).detail
    if ($karte -ne 'path:K:\') {
        Write-Output ('  FEHLER: Karte ' + $karte + ', erwartet path:K:\')
        $fehler = 1
    }
    $w = $j.steps | Where-Object { $_.name -eq 'watcher_start_ms' }
    $ms = $w.value
    if (-not ($w.detail -like '* fuer 10000 Dateien *')) {
        Write-Output ('  FEHLER: Watcher-Baum nicht 10000 Dateien: ' + $w.detail)
        $fehler = 1
    }
    Write-Output ('  watcher_start_ms=' + $ms + ' (A72: > 5000 -> NoCache)')
    if ((-not $j.ok) -or ($rc -ne 0)) { $fehler = 1 }
    if ($fehler -eq 0) { Write-Output 'Katalog-Selbsttest ok' } else { Write-Output 'FEHLER: Katalog-Selbsttest gescheitert' }
    $script:KatalogRc = $fehler
}

if ($Catalog) {
    $script:KatalogRc = 1
    Invoke-Katalog
    exit $script:KatalogRc
}

if ($Run -ne '') {
    Invoke-Versuch $Run $Headless.IsPresent
    exit 0
}

Remove-Item -Force (Join-Path $Work 'selftest.json') -ErrorAction SilentlyContinue

Write-Output '--- Versuch 1: direkt im Kontext von install.bat'
$d = Join-Path $Work 'st-direkt'
Invoke-Versuch $d $false
Test-Bericht $d
if ($script:Rc -eq 0) { Write-Output 'Selbsttest ok (Fenster geprueft)'; exit 0 }
if ($script:Rc -eq 1) { Write-Output 'FEHLER: Selbsttest gescheitert'; exit 1 }

Write-Output '--- Versuch 2: Sitzung des angemeldeten Nutzers (schtasks /it)'
$d = Join-Path $Work 'st-nutzer'
New-Item -ItemType Directory -Force -Path $d | Out-Null
$tr = "powershell -NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Work $Work -Run $d"
schtasks /create /tn LumenSelftest /tr $tr /sc once /st 23:59 /it /ru $env:USERNAME /f 2>&1 | ForEach-Object { Write-Output ('  ' + $_) }
schtasks /run /tn LumenSelftest 2>&1 | ForEach-Object { Write-Output ('  ' + $_) }
$bis = (Get-Date).AddSeconds(420)
while ((-not (Test-Path (Join-Path $d 'exit.txt'))) -and ((Get-Date) -lt $bis)) {
    Start-Sleep -Seconds 2
}
schtasks /delete /tn LumenSelftest /f 2>&1 | Out-Null
Test-Bericht $d
if ($script:Rc -eq 0) { Write-Output 'Selbsttest ok (Fenster in der Nutzersitzung geprueft)'; exit 0 }
if ($script:Rc -eq 1) { Write-Output 'FEHLER: Selbsttest gescheitert'; exit 1 }

Write-Output '--- Versuch 3: ohne Fenster (LUMEN_SELFTEST_HEADLESS=1)'
$d = Join-Path $Work 'st-headless'
Invoke-Versuch $d $true
Test-Bericht $d
if ($script:Rc -eq 0) {
    Write-Output 'BEFUND: Fenster unter Windows nicht pruefbar (Ruling 18), Selbsttest ohne Fenster ok'
    exit 0
}
Write-Output 'FEHLER: Selbsttest gescheitert'
exit 1
