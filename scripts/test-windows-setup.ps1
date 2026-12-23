# Installs rlogg twice, checks that a running program is not replaced, and
# uninstalls it.
#
# usage: scripts/test-windows-setup.ps1 SETUP PROGRAM VERSION
#
# PROGRAM is the version without installation. This changes the account that
# runs it, so use a computer for tests.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [Parameter(Mandatory)] [string] $Program,
    [Parameter(Mandatory)] [string] $Version
)
$ErrorActionPreference = 'Stop'
$directory = "$env:LOCALAPPDATA\Programs\rlogg"
$installed = "$directory\rlogg.exe"
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'rlogg.lnk'
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\rlogg'
$openWith = 'HKCU:\Software\Classes\Applications\rlogg.exe'
$all = $directory, $shortcut, $uninstall, $openWith

function Check([bool] $Condition, [string] $Problem) {
    if (-not $Condition) { throw $Problem }
}

function Run([string] $File) {
    $process = Start-Process $File -ArgumentList '/S' -Wait -PassThru
    return $process.ExitCode
}

$Setup = (Resolve-Path $Setup).Path
foreach ($file in $Setup, $Program) {
    $found = (Get-Item $file).VersionInfo.ProductVersion
    Check ($found -eq $Version) "$file has the version $found"
}
foreach ($item in $all) { Check (-not (Test-Path $item)) "$item is there already" }

foreach ($time in 'first', 'second') {
    $code = Run $Setup
    Check ($code -eq 0) "The $time installation ended with code $code"
    foreach ($item in $all) { Check (Test-Path $item) "$item is missing" }
    $hashes = $installed, $Program | ForEach-Object { (Get-FileHash $_).Hash }
    Check ($hashes[0] -eq $hashes[1]) 'The installed program is a different one'
    $found = (Get-ItemProperty $uninstall).DisplayVersion
    Check ($found -eq $Version) "Windows lists the version $found"
}

$process = Start-Process $installed -PassThru
try {
    Start-Sleep 3
    Check (-not $process.HasExited) 'The installed program ended'
    Check ((Run $Setup) -ne 0) 'The setup ignores a running program'
    Check ((Run "$directory\Uninstall.exe") -eq 0) 'The uninstaller did not start'
    foreach ($item in $all) { Check (Test-Path $item) "$item was removed too early" }
}
finally {
    $process.Kill()
    $process.WaitForExit()
}

$command = (Get-ItemProperty $uninstall).QuietUninstallString
Check ($command -eq "`"$directory\Uninstall.exe`" /S") "Wrong command: $command"
Run "$directory\Uninstall.exe" | Out-Null
foreach ($item in $all) { Check (-not (Test-Path $item)) "$item is still there" }
'passed'
