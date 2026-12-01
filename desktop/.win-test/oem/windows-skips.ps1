# SKIP-Zeilen der Testbinaries unter Windows (Ruling 17): jede Zeile
# "SKIP <test> (Windows)" wird gezaehlt und gelistet; die Menge muss genau
# windows-skips.expected entsprechen (build-windows.sh schreibt sie aus den
# Quellen). Exit 0 = gleich, 1 = Abweichung.
param(
    [Parameter(Mandatory = $true)][string]$Out,
    [Parameter(Mandatory = $true)][string]$Expected
)

$ist = @(Get-ChildItem -Path $Out -Filter *.txt | ForEach-Object {
        Get-Content $_.FullName | ForEach-Object {
            [regex]::Matches($_, 'SKIP [A-Za-z0-9_/]+ \(Windows\)') | ForEach-Object { $_.Value }
        }
    } | Sort-Object)
if (-not (Test-Path $Expected)) {
    Write-Output "FEHLER: $Expected fehlt, build-windows.sh unvollstaendig?"
    exit 1
}
$soll = @(Get-Content $Expected | ForEach-Object { $_.Trim() } | Where-Object { $_ -ne '' } | Sort-Object)
Write-Output ('SKIP (Windows) gezaehlt: ' + $ist.Count + ', erwartet: ' + $soll.Count)
$ist | ForEach-Object { Write-Output ('  ' + $_) }
# Compare-Object bindet kein leeres Feld: dann ist alles eine Abweichung.
if ($ist.Count -eq 0) {
    $soll | ForEach-Object { Write-Output ('FEHLER: SKIP fehlt: ' + $_) }
    exit 1
}
$diff = @(Compare-Object -ReferenceObject $soll -DifferenceObject $ist)
if ($diff.Count -gt 0) {
    # <= nur erwartet, => nur gezaehlt
    $diff | ForEach-Object { Write-Output ('FEHLER: SKIP-Abweichung ' + $_.SideIndicator + ' ' + $_.InputObject) }
    exit 1
}
exit 0
