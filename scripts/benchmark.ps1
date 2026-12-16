# Measures System Vitals (release build) including its WebView2 child processes.
# Usage:  npm run tauri build -- --no-bundle
#         powershell -ExecutionPolicy Bypass -File scripts\benchmark.ps1
# It starts its own instance, minimizes it for the second phase and closes it afterwards.
param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\src-tauri\target\release\system-vitals.exe'),
    [int]$WarmupSeconds = 60,
    [int]$PhaseSeconds = 120,
    # Measure the visible phase maximized; window size affects drawing cost.
    [switch]$Maximize,
    # Optional PNG of the app window only, taken at the end of the visible phase.
    [string]$Screenshot
)
$ErrorActionPreference = 'Stop'
if (Get-Process system-vitals -ErrorAction SilentlyContinue) { throw 'Close the running System Vitals first.' }

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Win {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[void][Win]::SetProcessDPIAware()
$cores = [Environment]::ProcessorCount

function Get-Tree([int]$RootId) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name, CommandLine, WriteTransferCount, KernelModeTime, UserModeTime
    $ids = New-Object 'System.Collections.Generic.HashSet[int]'
    [void]$ids.Add($RootId)
    do {
        $added = $false
        foreach ($p in $all) {
            if ($ids.Contains([int]$p.ParentProcessId) -and $ids.Add([int]$p.ProcessId)) { $added = $true }
        }
    } while ($added)
    $all | Where-Object { $ids.Contains([int]$_.ProcessId) }
}

# The app itself, or the WebView2 process type from its command line.
function Get-Kind($p) {
    if ([int]$p.ProcessId -eq $script:rootId) { return 'app' }
    if ($p.CommandLine -match '--type=([a-z-]+)') {
        $type = $Matches[1]
        if ($type -eq 'utility' -and $p.CommandLine -match '--utility-sub-type=[^.]*\.mojom\.(\w+)') { return $Matches[1] }
        return $type
    }
    return 'browser'
}

function Get-Memory($Tree) {
    $ids = @($Tree | ForEach-Object { [int]$_.ProcessId })
    $perf = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property IDProcess, WorkingSetPrivate, WorkingSet |
        Where-Object { $ids -contains [int]$_.IDProcess }
    $kinds = @{}
    foreach ($p in $Tree) { $kinds[[int]$p.ProcessId] = Get-Kind $p }
    $byKind = @{}
    foreach ($x in $perf) { $k = $kinds[[int]$x.IDProcess]; $byKind[$k] += $x.WorkingSetPrivate / 1MB }
    [pscustomobject]@{
        ByKind    = $byKind
        PrivateMB = ($perf | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB
        # Counts pages shared between processes more than once.
        TotalWsMB = ($perf | Measure-Object WorkingSet -Sum).Sum / 1MB
        AppMB     = ($perf | Where-Object { [int]$_.IDProcess -eq $script:rootId }).WorkingSetPrivate / 1MB
    }
}

function Measure-Phase([string]$Name) {
    $before = @{}
    Get-Tree $script:rootId | ForEach-Object { $before[[int]$_.ProcessId] = $_ }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $memory = @()
    while ($clock.Elapsed.TotalSeconds -lt $PhaseSeconds) {
        Start-Sleep -Seconds 10
        $memory += Get-Memory (Get-Tree $script:rootId)
    }
    $after = @(Get-Tree $script:rootId)
    $seconds = $clock.Elapsed.TotalSeconds
    $cpuApp = 0.0; $cpuAll = 0.0; $written = 0.0
    foreach ($p in $after) {
        $b = $before[[int]$p.ProcessId]
        if (-not $b) { continue }
        # CIM CPU times are in 100 ns units.
        $cpu = (($p.KernelModeTime + $p.UserModeTime) - ($b.KernelModeTime + $b.UserModeTime)) / 1e7
        $cpuAll += $cpu
        if ([int]$p.ProcessId -eq $script:rootId) { $cpuApp = $cpu }
        $written += $p.WriteTransferCount - $b.WriteTransferCount
    }
    $private = @($memory.PrivateMB | Sort-Object)
    [pscustomobject]@{
        Phase               = $Name
        Seconds             = [math]::Round($seconds)
        Processes           = $after.Count
        CpuPercentAll       = [math]::Round($cpuAll / $seconds / $cores * 100, 2)
        CpuPercentRustOnly  = [math]::Round($cpuApp / $seconds / $cores * 100, 2)
        PrivateMBMedian     = [math]::Round($private[[int][math]::Floor($private.Count / 2)])
        PrivateMBMax        = [math]::Round($private[-1])
        RustPrivateMB       = [math]::Round(($memory.AppMB | Measure-Object -Average).Average)
        SummedWorkingSetMB  = [math]::Round(($memory.TotalWsMB | Measure-Object -Average).Average)
        # Average private MB per process type, largest first.
        PrivateByProcess    = (($memory.ByKind | ForEach-Object { $_.GetEnumerator() } | Group-Object Key |
            ForEach-Object { [pscustomobject]@{ Kind = $_.Name; MB = ($_.Group.Value | Measure-Object -Sum).Sum / $memory.Count } } |
            Sort-Object MB -Descending | ForEach-Object { "{0}={1:N0}" -f $_.Kind, $_.MB }) -join ', ')
        # All process writes, including inter-process pipes, not only disk.
        IoWriteKBPerSec     = [math]::Round($written / 1KB / $seconds, 1)
    }
}

$app = Start-Process -FilePath (Resolve-Path $Exe) -PassThru
$script:rootId = $app.Id
try {
    Start-Sleep -Seconds 5
    $app.Refresh()
    $window = $app.MainWindowHandle
    if ($window -eq [IntPtr]::Zero) { throw 'The app window did not appear.' }
    if ($Maximize) { [void][Win]::ShowWindow($window, 3) }
    Start-Sleep -Seconds $WarmupSeconds

    Measure-Phase 'Window shown (Dashboard)'

    if ($Screenshot) {
        $r = New-Object Win+RECT
        [void][Win]::GetWindowRect($window, [ref]$r)
        $bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
        $g = [Drawing.Graphics]::FromImage($bmp)
        $hdc = $g.GetHdc()
        [void][Win]::PrintWindow($window, $hdc, 2)
        $g.ReleaseHdc($hdc)
        $bmp.Save($Screenshot, [Drawing.Imaging.ImageFormat]::Png)
        $g.Dispose(); $bmp.Dispose()
    }

    [void][Win]::ShowWindow($window, 6) # minimize
    Start-Sleep -Seconds 20
    Measure-Phase 'Minimized'
}
finally {
    $app.Refresh()
    if (-not $app.HasExited) {
        [void][Win]::ShowWindow($app.MainWindowHandle, 9)
        [void]$app.CloseMainWindow()
        if (-not $app.WaitForExit(10000)) { $app.Kill() }
    }
}
