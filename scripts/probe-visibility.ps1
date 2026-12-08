# Shows what the page asks the backend for, with the window shown, minimized and restored.
# Starts its own instance of the release build and closes it afterwards.
param([string]$Exe = (Join-Path $PSScriptRoot '..\src-tauri\target\release\system-vitals.exe'))
$ErrorActionPreference = 'Stop'
if (Get-Process system-vitals -ErrorAction SilentlyContinue) { throw 'Close the running System Vitals first.' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Probe { [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd); }
'@
$node = Join-Path $PSScriptRoot 'ipc-probe.mjs'
# Debugging port for this launched instance only.
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9223'
$app = Start-Process -FilePath (Resolve-Path $Exe) -PassThru
Remove-Item Env:\WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
try {
    Start-Sleep -Seconds 15
    $app.Refresh()
    $window = $app.MainWindowHandle
    "shown:     " + (node $node 32)
    [void][Probe]::ShowWindow($window, 6)
    Start-Sleep -Seconds 5
    "minimized: " + (node $node 32)
    [void][Probe]::ShowWindow($window, 9)
    Start-Sleep -Seconds 3
    "restored:  " + (node $node 16)
    foreach ($label in 'Diagnostic Center', 'Process Explorer', 'Settings') {
        "page:      " + (node $node 7 $label)
    }
}
finally {
    $app.Refresh()
    if (-not $app.HasExited) {
        [void]$app.CloseMainWindow()
        if (-not $app.WaitForExit(10000)) { $app.Kill() }
    }
}
