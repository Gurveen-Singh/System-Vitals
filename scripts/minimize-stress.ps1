# Minimizes and restores the release build repeatedly with varied timing, and compares the page's
# pause state (data-window-shown) with Windows' real window state. Reports every mismatch.
param(
    [int]$Cycles = 40,
    [string]$Exe = (Join-Path $PSScriptRoot '..\src-tauri\target\release\system-vitals.exe')
)
$ErrorActionPreference = 'Stop'
if (Get-Process system-vitals -ErrorAction SilentlyContinue) { throw 'Close the running System Vitals first.' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Ms {
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
}
'@
$eval = Join-Path $PSScriptRoot 'cdp-eval.mjs'
function PageState { (node $eval "document.documentElement.dataset.windowShown ?? 'unset'") -replace '"', '' }

$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9223'
$app = Start-Process -FilePath (Resolve-Path $Exe) -PassThru
Remove-Item Env:\WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$rng = New-Object Random 7
$checks = 0; $mismatches = @()
try {
    Start-Sleep -Seconds 10
    $app.Refresh(); $w = $app.MainWindowHandle
    "initial page state: $(PageState) (Windows minimized: $([Ms]::IsIconic($w)))"
    for ($i = 1; $i -le $Cycles; $i++) {
        # Mix of commands: minimize, minimize without activating, restore, show normal.
        $minimize = @(6, 7, 2)[$rng.Next(3)]
        $restore = @(9, 1)[$rng.Next(2)]
        foreach ($cmd in $minimize, $restore) {
            [void][Ms]::ShowWindow($w, $cmd)
            # Sometimes check almost at once, sometimes after the page has had time.
            Start-Sleep -Milliseconds (@(50, 300, 1500)[$rng.Next(3)])
            Start-Sleep -Milliseconds 1200  # allow delivery; a correct design converges within this
            $expected = (-not [Ms]::IsIconic($w)).ToString().ToLower()
            $actual = PageState
            $checks++
            if ($actual -ne $expected) { $mismatches += "cycle $i, ShowWindow($cmd): Windows says shown=$expected, page says $actual" }
        }
    }
    # Leave it minimized for a while, as the benchmark does, and check again.
    [void][Ms]::ShowWindow($w, 6); Start-Sleep -Seconds 20
    $checks++
    if ((PageState) -ne 'false') { $mismatches += "final 20 s minimized: page says $(PageState)" }
    "checks: $checks, mismatches: $($mismatches.Count)"
    $mismatches
}
finally {
    $app.Refresh()
    if (-not $app.HasExited) { [void][Ms]::ShowWindow($app.MainWindowHandle, 9); [void]$app.CloseMainWindow(); if (-not $app.WaitForExit(10000)) { $app.Kill() } }
}
