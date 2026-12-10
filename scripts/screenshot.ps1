# Opens a page of the release build and saves a PNG of the app window, then closes the app.
# Usage: powershell -File scripts\screenshot.ps1 -Page Startup -Out C:\path\shot.png
param(
    [Parameter(Mandatory)][string]$Page,
    [Parameter(Mandatory)][string]$Out,
    [int]$WaitSeconds = 25,
    [string]$Exe = (Join-Path $PSScriptRoot '..\src-tauri\target\release\system-vitals.exe')
)
$ErrorActionPreference = 'Stop'
if (Get-Process system-vitals -ErrorAction SilentlyContinue) { throw 'Close the running System Vitals first.' }
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Shot {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[void][Shot]::SetProcessDPIAware()
# Debugging port for this launched instance only, used to click the navigation button.
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9223'
$app = Start-Process -FilePath (Resolve-Path $Exe) -PassThru
Remove-Item Env:\WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
try {
    Start-Sleep -Seconds 8
    $app.Refresh()
    $window = $app.MainWindowHandle
    [void][Shot]::ShowWindow($window, 3)
    node (Join-Path $PSScriptRoot 'ipc-probe.mjs') $WaitSeconds $Page | Out-Null
    $r = New-Object Shot+RECT
    [void][Shot]::GetWindowRect($window, [ref]$r)
    $bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    [void][Shot]::PrintWindow($window, $hdc, 2)
    $g.ReleaseHdc($hdc)
    $bmp.Save($Out, [Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}
finally {
    $app.Refresh()
    if (-not $app.HasExited) {
        [void]$app.CloseMainWindow()
        if (-not $app.WaitForExit(10000)) { $app.Kill() }
    }
}
