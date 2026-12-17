# Compares WebView2 browser arguments by launching the release app several times, interleaved, and measuring
# private memory and CPU of the app plus its WebView2 processes with the window maximized.
# Arguments are passed through WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, so nothing in the app changes.
# Usage: powershell -ExecutionPolicy Bypass -File scripts\memory-compare.ps1 -ConfigList 'none|--disable-gpu' -Repeats 4
# Use a copy of the exe (-Exe) if you want to keep building while it runs.
param(
    # Browser-argument sets separated by '|'; the word none means no extra arguments.
    [string]$ConfigList = 'none',
    [int]$Repeats = 3,
    [int]$WarmupSeconds = 45,
    [int]$PhaseSeconds = 60,
    [string]$Exe = (Join-Path $PSScriptRoot '..\src-tauri\target\release\system-vitals.exe')
)
$ErrorActionPreference = 'Stop'
if (Get-Process system-vitals -ErrorAction SilentlyContinue) { throw 'Close the running System Vitals first.' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Mc { [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd); }
'@
$cores = [Environment]::ProcessorCount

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

function Measure-Run([string]$Args1) {
    if ($Args1) { $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $Args1 }
    $app = Start-Process -FilePath (Resolve-Path $Exe) -PassThru
    Remove-Item Env:\WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue
    $script:rootId = $app.Id
    try {
        Start-Sleep -Seconds 5
        $app.Refresh()
        [void][Mc]::ShowWindow($app.MainWindowHandle, 3)
        Start-Sleep -Seconds $WarmupSeconds
        $before = @{}
        Get-Tree $script:rootId | ForEach-Object { $before[[int]$_.ProcessId] = $_ }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $mem = @(); $kinds = @{}
        while ($clock.Elapsed.TotalSeconds -lt $PhaseSeconds) {
            Start-Sleep -Seconds 5
            $tree = Get-Tree $script:rootId
            $ids = @($tree | ForEach-Object { [int]$_.ProcessId })
            $perf = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property IDProcess, WorkingSetPrivate |
                Where-Object { $ids -contains [int]$_.IDProcess }
            $mem += ($perf | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB
            foreach ($x in $perf) {
                $k = Get-Kind ($tree | Where-Object { [int]$_.ProcessId -eq [int]$x.IDProcess })
                $kinds[$k] += $x.WorkingSetPrivate / 1MB / 1
            }
        }
        $after = @(Get-Tree $script:rootId)
        $cpu = 0.0
        foreach ($p in $after) {
            $b = $before[[int]$p.ProcessId]
            if ($b) { $cpu += (($p.KernelModeTime + $p.UserModeTime) - ($b.KernelModeTime + $b.UserModeTime)) / 1e7 }
        }
        $sorted = @($mem | Sort-Object)
        $n = $mem.Count
        [pscustomobject]@{
            Args      = $Args1
            Processes = $after.Count
            Median    = [math]::Round($sorted[[int][math]::Floor($n / 2)], 1)
            Max       = [math]::Round($sorted[-1], 1)
            CpuPct    = [math]::Round($cpu / $clock.Elapsed.TotalSeconds / $cores * 100, 2)
            ByKind    = (($kinds.GetEnumerator() | Sort-Object Value -Descending |
                ForEach-Object { '{0}={1:N0}' -f $_.Key, ($_.Value / $n) }) -join ' ')
        }
    }
    finally {
        $app.Refresh()
        if (-not $app.HasExited) {
            [void][Mc]::ShowWindow($app.MainWindowHandle, 9)
            [void]$app.CloseMainWindow()
            if (-not $app.WaitForExit(10000)) { $app.Kill() }
        }
        Start-Sleep -Seconds 3
    }
}

$Configs = @($ConfigList -split '\|' | ForEach-Object { if ($_ -eq 'none') { '' } else { $_ } })
$rows = @()
for ($i = 1; $i -le $Repeats; $i++) {
    foreach ($c in $Configs) {
        $r = Measure-Run $c
        $r | Add-Member -NotePropertyName Run -NotePropertyValue $i
        $rows += $r
        '{0} [{1}] procs={2} median={3} max={4} cpu={5}% | {6}' -f $i, $c, $r.Processes, $r.Median, $r.Max, $r.CpuPct, $r.ByKind
    }
}
''
'Summary (median of run medians / worst max / mean CPU):'
$rows | Group-Object Args | ForEach-Object {
    $m = @($_.Group.Median | Sort-Object); $x = @($_.Group.Max | Sort-Object)
    '[{0}] runs={1} median={2} maxOfMax={3} minOfMax={4} cpu={5}%' -f $_.Name, $_.Count, $m[[int][math]::Floor($m.Count / 2)], $x[-1], $x[0],
        [math]::Round(($_.Group.CpuPct | Measure-Object -Average).Average, 2)
}
