# CPU per thread of the System Vitals Rust process, by thread name, over a window with the app minimized.
# Starts its own release instance and closes it afterwards.
param(
    [int]$WarmupSeconds = 60,
    [int]$Seconds = 180,
    [string]$Exe = (Join-Path $PSScriptRoot '..\src-tauri\target\release\system-vitals.exe')
)
$ErrorActionPreference = 'Stop'
if (Get-Process system-vitals -ErrorAction SilentlyContinue) { throw 'Close the running System Vitals first.' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Th {
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("kernel32.dll")] public static extern IntPtr OpenThread(uint access, bool inherit, uint id);
    [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll")] public static extern int GetThreadDescription(IntPtr h, out IntPtr desc);
    [DllImport("kernel32.dll")] public static extern IntPtr LocalFree(IntPtr p);
    public static string Name(uint id) {
        IntPtr h = OpenThread(0x1000, false, id); // THREAD_QUERY_LIMITED_INFORMATION
        if (h == IntPtr.Zero) return "?";
        try {
            IntPtr p;
            if (GetThreadDescription(h, out p) < 0) return "?";
            string s = Marshal.PtrToStringUni(p); LocalFree(p);
            return string.IsNullOrEmpty(s) ? "(unnamed)" : s;
        } finally { CloseHandle(h); }
    }
}
'@
function Snapshot($p) {
    $p.Refresh()
    $m = @{}
    foreach ($t in $p.Threads) { try { $m[$t.Id] = @{ Cpu = $t.TotalProcessorTime.TotalSeconds; Name = [Th]::Name([uint32]$t.Id) } } catch {} }
    $m
}
$app = Start-Process -FilePath (Resolve-Path $Exe) -PassThru
try {
    Start-Sleep -Seconds 5
    $app.Refresh()
    [void][Th]::ShowWindow($app.MainWindowHandle, 3)
    Start-Sleep -Seconds $WarmupSeconds
    [void][Th]::ShowWindow($app.MainWindowHandle, 6)
    Start-Sleep -Seconds 10
    $a = Snapshot $app
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $peaks = @()
    for ($i = 0; $i -lt $Seconds / 10; $i++) {
        $before = (Snapshot $app)
        Start-Sleep -Seconds 10
        $after = (Snapshot $app)
        $burst = 0; foreach ($id in $after.Keys) { if ($before.ContainsKey($id)) { $burst += $after[$id].Cpu - $before[$id].Cpu } }
        $peaks += [math]::Round($burst, 2)
    }
    $b = Snapshot $app
    $elapsed = $clock.Elapsed.TotalSeconds
    "minimized for {0:N0} s; CPU seconds per 10 s slice: {1}" -f $elapsed, ($peaks -join ' ')
    $rows = foreach ($id in $b.Keys) {
        $start = if ($a.ContainsKey($id)) { $a[$id].Cpu } else { 0 }
        [pscustomobject]@{ Thread = $b[$id].Name; Id = $id; CpuSeconds = [math]::Round($b[$id].Cpu - $start, 3); New = -not $a.ContainsKey($id) }
    }
    $rows | Where-Object CpuSeconds -gt 0.01 | Sort-Object CpuSeconds -Descending | Format-Table -AutoSize | Out-String
    "total: {0:N2} CPU s = {1:N3} % of machine" -f ($rows | Measure-Object CpuSeconds -Sum).Sum, (($rows | Measure-Object CpuSeconds -Sum).Sum / $elapsed / [Environment]::ProcessorCount * 100)
}
finally {
    $app.Refresh()
    if (-not $app.HasExited) {
        [void][Th]::ShowWindow($app.MainWindowHandle, 9)
        [void]$app.CloseMainWindow()
        if (-not $app.WaitForExit(10000)) { $app.Kill() }
    }
}
