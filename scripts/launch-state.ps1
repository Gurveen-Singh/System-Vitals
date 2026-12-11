# Launches the release build several times, interacting immediately as a user might, and records
# each second Windows' minimized flag, the page's pause state and the app's log lines.
param(
    [int]$Launches = 4,
    [int]$Seconds = 20,
    [switch]$Interact,
    [string]$Exe = (Join-Path $PSScriptRoot '..\src-tauri\target\release\system-vitals.exe')
)
$ErrorActionPreference = 'Stop'
if (Get-Process system-vitals -ErrorAction SilentlyContinue) { throw 'Close the running System Vitals first.' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Ls { [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h); }
'@
$eval = Join-Path $PSScriptRoot 'cdp-eval.mjs'
$log = Join-Path $env:LOCALAPPDATA 'dev.systemvitals.app\logs\system-vitals.log'
foreach ($n in 1..$Launches) {
    $before = @(Get-Content $log -ErrorAction SilentlyContinue).Count
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9223'
    $app = Start-Process -FilePath (Resolve-Path $Exe) -PassThru
    Remove-Item Env:\WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
    $rows = @()
    try {
        foreach ($t in 1..$Seconds) {
            Start-Sleep -Milliseconds 1000
            $app.Refresh()
            $page = (node $eval "document.documentElement.dataset.windowShown ?? 'unset'" 2>$null) -replace '"', ''
            if ($Interact -and $t -in 2, 3, 4) {
                $label = @{ 2 = 'Diagnostic Center'; 3 = 'Startup'; 4 = 'Dashboard' }[$t]
                node $eval "[...document.querySelectorAll('nav button')].find(b => b.textContent.trim() === '$label')?.click()" 2>$null | Out-Null
            }
            $rows += "{0}{1}" -f $(if ([Ls]::IsIconic($app.MainWindowHandle)) { 'M' } else { '.' }), $(switch ($page) { 'true' { 's' } 'false' { 'm' } default { '?' } })
        }
    }
    finally { if (-not $app.HasExited) { [void]$app.CloseMainWindow(); if (-not $app.WaitForExit(10000)) { $app.Kill() } } }
    Start-Sleep 2
    $events = Get-Content $log | Select-Object -Skip $before | ConvertFrom-Json | Where-Object { $_.msg -match 'window|took' } | ForEach-Object { $_.msg }
    "launch {0}: per second (Windows . shown / M minimized; page s shown / m paused / ? unknown): {1}" -f $n, ($rows -join ' ')
    "          log: " + $(if ($events) { $events -join '; ' } else { 'no window events' })
}
