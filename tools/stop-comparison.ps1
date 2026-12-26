# Ends what a killed comparison leaves running, and only that. Other programs of the user stay alone.
# Usage: pwsh tools/stop-comparison.ps1
$root = (Split-Path $PSScriptRoot) -replace '\\', '/' -replace '^\w:', ''
$scripts = [regex]::Escape("$root/tools/") + '(parity|regress)'
$programs = [regex]::Escape("$root/") + '(target/(regress|parity)|oracle/spotbugs-)'
$mine = Get-CimInstance Win32_Process | Where-Object {
    $command = ([string]$_.CommandLine) -replace '\\', '/'
    $command -notmatch 'shell-snapshots' -and (
        ($_.Name -in 'bash.exe', 'py.exe', 'python.exe' -and $command -match $scripts) -or
        ($_.Name -in 'spotbugs.exe', 'java.exe' -and $command -match $programs))
}
# Parents first, so that they start nothing new.
$order = 'bash.exe', 'py.exe', 'python.exe', 'java.exe', 'spotbugs.exe'
$mine | Sort-Object { $order.IndexOf($_.Name) } | ForEach-Object {
    "stopped $($_.ProcessId) $($_.Name)"
    Stop-Process -Id $_.ProcessId -Force -Confirm:$false -ErrorAction SilentlyContinue
}
$cache = Join-Path (Split-Path $PSScriptRoot) 'oracle/cache'
Remove-Item -Recurse -Force "$cache/jvm.lock", "$cache/*.partial.*" -ErrorAction SilentlyContinue
"free memory: $([int]((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1024)) MB"
exit 0
