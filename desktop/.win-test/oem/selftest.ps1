# Selbsttest von lumen.exe in der Windows-VM (Plan Task 21, Ruling 8 und 18).
#
# Aus install.bat:              selftest.ps1 -Work C:\lumen-test
# Ein Versuch (auch schtasks):  selftest.ps1 -Work C:\lumen-test -Run <Ordner> [-Headless]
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
    [switch]$Headless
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
