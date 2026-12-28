# Starts the Windows program on a real desktop, searches with the keyboard,
# rotates the log, changes the font, quits, and checks the settings that it
# saved.
#
# usage: scripts/smoke.ps1 PROGRAM SCREENSHOT_DIRECTORY
param(
    [Parameter(Mandatory)] [string] $Program,
    [Parameter(Mandatory)] [string] $Screenshots
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Native -Name User32 -MemberDefinition @'
[DllImport("user32.dll")]
public static extern bool GetWindowRect(IntPtr window, int[] sides);
'@

$work = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
New-Item -ItemType Directory $work, $Screenshots -Force | Out-Null
$log = Join-Path $work 'app.log'
$settings = Join-Path $work 'settings.toml'
1..5000 | ForEach-Object {
    $level = if ($_ % 100) { 'INFO' } else { 'ERROR' }
    "2026-01-01 00:00:00 $level request $_ 完成 完了 완료"
} | Set-Content $log -Encoding utf8NoBOM
Set-Content $settings ''

function Save-Screenshot([string] $Name) {
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = [Drawing.Bitmap]::new($area.Width, $area.Height)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
    $bitmap.Save((Join-Path (Resolve-Path $Screenshots) "$Name.png"))
}

function Send([string] $Keys) {
    [Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Milliseconds 700
}

$process = Start-Process $Program -ArgumentList '--settings', $settings, $log -PassThru
try {
    foreach ($i in 1..100) {
        $process.Refresh()
        if ($process.HasExited) { throw "The program ended with code $($process.ExitCode)" }
        if ($process.MainWindowHandle -ne 0) { break }
        Start-Sleep -Milliseconds 100
    }
    Start-Sleep 1
    if (-not (New-Object -ComObject WScript.Shell).AppActivate($process.Id)) {
        throw 'No window appeared'
    }
    Start-Sleep 1
    $sides = [int[]]::new(4)
    [Native.User32]::GetWindowRect($process.MainWindowHandle, $sides) | Out-Null
    "window: $sides"
    if ($sides[1] -lt 0) { throw 'The title bar is above the screen' }

    Send '^+f'
    Send 'ERROR.*4200{ENTER}'
    Save-Screenshot 'search'

    # A window that nobody uses should take next to no processor time.
    $process.Refresh()
    $before = $process.TotalProcessorTime
    Start-Sleep 5
    $process.Refresh()
    $used = ($process.TotalProcessorTime - $before).TotalMilliseconds
    '{0}: {1} ms of CPU time in 5 idle seconds, {2:n1} MiB of memory' -f `
        [Environment]::OSVersion.VersionString, $used, ($process.WorkingSet64 / 1MB)

    # An open file must not get in the way of log rotation.
    Rename-Item $log 'app.log.1'
    Set-Content $log 'ERROR 4200 in the next file' -Encoding utf8NoBOM
    Start-Sleep 2
    Save-Screenshot 'rotated'

    Send '%t'
    Send 'p'
    Send '^a'
    Send 'Courier New{TAB}{TAB}'
    Send '^a'
    Send '20{TAB}'
    Save-Screenshot 'preferences'
    Send '{ENTER}'
    $process.Refresh()
    if ($process.HasExited) { throw "The preferences ended the program with code $($process.ExitCode)" }
    Save-Screenshot 'font'

    Send '^q'
    if (-not $process.WaitForExit(20000)) { throw 'The program does not end' }
}
finally {
    if (-not $process.HasExited) {
        Save-Screenshot 'failure'
        $process.Kill()
    }
}
$saved = Get-Content $settings -Raw
foreach ($line in 'search = "ERROR.*4200"', 'font = "Courier New"', 'font_size = 20') {
    if (-not $saved.Contains($line)) { throw "Not in the settings: $line`n$saved" }
}
Remove-Item $work -Recurse
'passed'
