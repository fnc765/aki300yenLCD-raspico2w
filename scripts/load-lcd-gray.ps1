param(
    [Parameter(Mandatory)][ValidatePattern('^[0-9A-Fa-f]{16}$')][string]$Serial,
    [Parameter(Mandatory)][string]$Elf,
    [Parameter(Mandatory)][string]$Backup
)
$ErrorActionPreference = 'Stop'
$grayRepo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$grayElf = (Resolve-Path -LiteralPath $Elf).Path
$grayBackup = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Backup)
if (-not $grayBackup.StartsWith($grayRepo + [System.IO.Path]::DirectorySeparatorChar, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw 'Keep the diagnostic backup inside this repository'
}
if (Test-Path -LiteralPath $grayBackup) { throw 'Refusing to overwrite an existing backup' }
$grayHash = (Get-FileHash -LiteralPath $grayElf -Algorithm SHA256).Hash
& python (Join-Path $PSScriptRoot 'check-ram-elf.py') $grayElf
if ($LASTEXITCODE -ne 0) { throw 'Not an SRAM-only ELF; no device operation was performed' }
if (-not (Test-Path -LiteralPath (Split-Path -Parent $grayBackup) -PathType Container)) {
    throw 'Create the backup directory before loading'
}
if (Test-Path -LiteralPath $grayBackup) { throw 'Backup path conflicts with the ELF report' }
& picotool reboot -u --ser $Serial -f
if ($LASTEXITCODE -ne 0) { throw 'Selected Pico did not enter BOOTSEL' }
$grayDeadline = [DateTime]::UtcNow.AddSeconds(15)
do {
    Start-Sleep -Milliseconds 500
    $grayInfo = & picotool info -a --ser $Serial 2>&1
    $grayReady = $LASTEXITCODE -eq 0
} while (-not $grayReady -and [DateTime]::UtcNow -lt $grayDeadline)
if (-not $grayReady -or ($grayInfo -join "`n") -notmatch 'type:\s+RP2350') {
    throw 'Expected the identified RP2350 in BOOTSEL'
}
& picotool save -r 0x10000000 0x10400000 $grayBackup -t bin --ser $Serial
if ($LASTEXITCODE -ne 0 -or (Get-Item -LiteralPath $grayBackup).Length -ne 4194304) {
    throw 'Flash backup failed; no diagnostic was loaded'
}
if ((Get-FileHash -LiteralPath $grayElf -Algorithm SHA256).Hash -ne $grayHash) {
    throw 'ELF changed after its SRAM validation'
}
& picotool load -v -x $grayElf -t elf --ser $Serial
if ($LASTEXITCODE -ne 0) { throw 'SRAM load, readback verification or launch failed' }
Write-Output "SRAM diagnostic load requested for $Serial; confirm LCD_GRAY_STATUS over USB."
