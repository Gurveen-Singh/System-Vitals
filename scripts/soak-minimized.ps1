# Looks for CPU spikes while the window is minimized. Launches the release app several times, minimizes it after
# different delays (including right after start), then records CPU per process type in 10-second slices.
# Slices above -SpikePercent (share of the whole machine) are listed with the process type responsible, and the
# app's log is searched for the "backend calls while the window was minimized" warning.
# Usage: powershell -ExecutionPolicy Bypass -File scripts\soak-minimized.ps1 -Exe <copy of the exe>
param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\src-tauri\target\release\system-vitals.exe'),
    [int[]]$MinimizeAfterSeconds = @(8, 30, 8, 60, 15, 30),
    [int]$MinimizedSeconds = 300,
    [double]$SpikePercent = 0.3
)
$ErrorActionPreference = 'Stop'
if (Get-Process system-vitals -ErrorAction SilentlyContinue) { throw 'Close the running System Vitals first.' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Sk { [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd); }
'@
$cores = [Environment]::ProcessorCount
$logDir = Join-Path $env:LOCALAPPDATA 'dev.systemvitals.app\logs'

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
    if ([int]$p.ProcessId -eq $script:rootId) { return 'app' }
    if ($p.CommandLine -match '--type=([a-z-]+)') {
        $t = $Matches[1]
        if ($t -eq 'utility' -and $p.CommandLine -match '--utility-sub-type=[^.]*\.mojom\.(\w+)') { return $Matches[1] }
        return $t
    }
    return 'browser'
}
function Get-Cpu([int]$RootId) {
    $cpu = @{}
    foreach ($p in Get-Tree $RootId) { $cpu[[int]$p.ProcessId] = @{ Kind = (Get-Kind $p); Sec = ($p.KernelModeTime + $p.UserModeTime) / 1e7 } }
    $cpu
}

$launch = 0
foreach ($delay in $MinimizeAfterSeconds) {
    $launch++
    $logFile = Join-Path $logDir 'system-vitals.log'
    $linesBefore = if (Test-Path $logFile) { @(Get-Content $logFile).Count } else { 0 }
    $app = Start-Process -FilePath (Resolve-Path $Exe) -PassThru
    $script:rootId = $app.Id
    try {
        $deadline = (Get-Date).AddSeconds(20)
        while ($app.MainWindowHandle -eq [IntPtr]::Zero -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200; $app.Refresh() }
        [void][Sk]::ShowWindow($app.MainWindowHandle, 3)
        Start-Sleep -Seconds $delay
        [void][Sk]::ShowWindow($app.MainWindowHandle, 6)
        Start-Sleep -Seconds 20   # let the page notice, and the start-up collections finish
        $prev = Get-Cpu $app.Id
        $slices = @(); $byKind = @{}
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $last = 0.0
        while ($clock.Elapsed.TotalSeconds -lt $MinimizedSeconds) {
            Start-Sleep -Seconds 10
            $now = Get-Cpu $app.Id
            $t = $clock.Elapsed.TotalSeconds; $dt = $t - $last; $last = $t
            $slice = @{}
            foreach ($id in $now.Keys) {
                $before = if ($prev.ContainsKey($id)) { $prev[$id].Sec } else { 0 }
                $k = $now[$id].Kind
                $slice[$k] += ($now[$id].Sec - $before) / $dt / $cores * 100
            }
            $total = ($slice.Values | Measure-Object -Sum).Sum
            $slices += [pscustomobject]@{ At = [int]$t; Total = [math]::Round($total, 3); Detail = (($slice.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 3 | ForEach-Object { '{0}={1:N2}' -f $_.Key, $_.Value }) -join ' ') }
            $prev = $now
        }
        $avg = [math]::Round(($slices.Total | Measure-Object -Average).Average, 3)
        $max = ($slices | Sort-Object Total -Descending | Select-Object -First 1)
        $spikes = @($slices | Where-Object { $_.Total -gt $SpikePercent })
        "launch $launch (minimized after ${delay}s): average $avg%  worst slice $($max.Total)% at +$($max.At)s [$($max.Detail)]  slices over ${SpikePercent}%: $($spikes.Count)"
        foreach ($s in $spikes) { "    +$($s.At)s total $($s.Total)%  $($s.Detail)" }
        # What the app logged during this launch (counts and states only).
        $new = if (Test-Path $logFile) { @(Get-Content $logFile | Select-Object -Skip $linesBefore) } else { @() }
        $hits = @($new | Where-Object { $_ -match 'while the window was minimized' })
        $odd = @($new | Where-Object { $_ -match '"level":"WARN"' -and $_ -notmatch 'could not report window state|window state not readable' })
        "    log: $($hits.Count) 'calls while minimized' warning(s); $($odd.Count) other warning(s)"
        foreach ($h in $hits) { "    " + ($h -replace '.*"msg":"', '' -replace '"}$', '') }
    }
    finally {
        $app.Refresh()
        if (-not $app.HasExited) {
            [void][Sk]::ShowWindow($app.MainWindowHandle, 9)
            [void]$app.CloseMainWindow()
            if (-not $app.WaitForExit(10000)) { $app.Kill() }
        }
        Start-Sleep -Seconds 3
    }
}
