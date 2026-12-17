# Where the WebView spends CPU: per page, per WebView2 process type, plus the page's main-thread work.
# Starts its own release instance with a localhost debugging port, maximized, and closes it afterwards.
param(
    [string[]]$Pages = @('Dashboard', 'Diagnostic Center', 'Settings'),
    [int]$Seconds = 60,
    [int]$WarmupSeconds = 60,
    # Added to the WebView2 arguments, for comparing browser options.
    [string]$ExtraArgs = '',
    [string]$Exe = (Join-Path $PSScriptRoot '..\src-tauri\target\release\system-vitals.exe')
)
$ErrorActionPreference = 'Stop'
if (Get-Process system-vitals -ErrorAction SilentlyContinue) { throw 'Close the running System Vitals first.' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Rc { [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd); }
'@
$cores = [Environment]::ProcessorCount
$node = Join-Path $PSScriptRoot 'cdp-metrics.mjs'

function Get-Tree([int]$RootId) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, CommandLine, KernelModeTime, UserModeTime
    $ids = New-Object 'System.Collections.Generic.HashSet[int]'
    [void]$ids.Add($RootId)
    do {
        $added = $false
        foreach ($p in $all) { if ($ids.Contains([int]$p.ParentProcessId) -and $ids.Add([int]$p.ProcessId)) { $added = $true } }
    } while ($added)
    $all | Where-Object { $ids.Contains([int]$_.ProcessId) }
}

function Get-Kind($p) {
    if ([int]$p.ProcessId -eq $script:rootId) { return 'app (Rust)' }
    if ($p.CommandLine -match '--type=([a-z-]+)') {
        $t = $Matches[1]
        if ($t -eq 'utility' -and $p.CommandLine -match '--utility-sub-type=[^.]*\.mojom\.(\w+)') { return "utility:$($Matches[1])" }
        return $t
    }
    return 'browser'
}

$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = ('--remote-debugging-port=9223 ' + $ExtraArgs).Trim()
$app = Start-Process -FilePath (Resolve-Path $Exe) -PassThru
Remove-Item Env:\WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$script:rootId = $app.Id
try {
    Start-Sleep -Seconds 5
    $app.Refresh()
    [void][Rc]::ShowWindow($app.MainWindowHandle, 3)
    Start-Sleep -Seconds $WarmupSeconds
    foreach ($page in $Pages) {
        $before = @{}
        # The script first clicks and waits 10 s; measure only its own window, so start CPU
        # accounting when the page has settled by sampling after the click inside the window.
        $job = Start-Job -ScriptBlock { param($n, $s, $p) node $n $s $p } -ArgumentList $node, $Seconds, $page
        Start-Sleep -Seconds 11
        Get-Tree $script:rootId | ForEach-Object { $before[[int]$_.ProcessId] = $_ }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $result = Receive-Job $job -Wait -AutoRemoveJob
        $elapsed = $clock.Elapsed.TotalSeconds
        $byKind = [ordered]@{}
        foreach ($p in Get-Tree $script:rootId) {
            $b = $before[[int]$p.ProcessId]
            if (-not $b) { continue }
            $cpu = (($p.KernelModeTime + $p.UserModeTime) - ($b.KernelModeTime + $b.UserModeTime)) / 1e7
            $k = Get-Kind $p
            $byKind[$k] = [math]::Round(($byKind[$k] + $cpu / $elapsed / $cores * 100), 3)
        }
        "=== $page"
        "page work: $result"
        "CPU % of machine by process: " + (($byKind.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ', ')
        "total: " + [math]::Round(($byKind.Values | Measure-Object -Sum).Sum, 3)
    }
}
finally {
    $app.Refresh()
    if (-not $app.HasExited) {
        [void]$app.CloseMainWindow()
        if (-not $app.WaitForExit(10000)) { $app.Kill() }
    }
}
