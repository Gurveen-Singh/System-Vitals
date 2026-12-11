# Runs the Rust test executable repeatedly and counts real crashes (Windows "Application Error"
# records for that executable), separately from ordinary test failures.
param(
    [Parameter(Mandatory)][string]$Exe,
    [int]$Runs = 80,
    [string[]]$TestArgs = @()
)
$name = Split-Path $Exe -Leaf
$since = Get-Date
$failures = 0
foreach ($i in 1..$Runs) {
    & $Exe @TestArgs *> $null
    if ($LASTEXITCODE -ne 0) { $failures++ }
}
Start-Sleep -Seconds 3 # let Windows Error Reporting write its records
$crashes = @(Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Application Error'; Id = 1000; StartTime = $since } -ErrorAction SilentlyContinue |
    Where-Object { $_.Message -match [regex]::Escape($name) } |
    ForEach-Object { $d = @{}; ([xml]$_.ToXml()).Event.EventData.Data | ForEach-Object { $d[$_.Name] = $_.'#text' }; "$($d.ModuleName)+$($d.FaultingOffset)" })
"{0} runs, args [{1}]: {2} non-zero exits, {3} crashes {4}" -f $Runs, ($TestArgs -join ' '), $failures, $crashes.Count, ($(if ($crashes) { '(' + (($crashes | Group-Object | ForEach-Object { "$($_.Name) x$($_.Count)" }) -join ', ') + ')' } else { '' }))
