param(
    [Parameter(Mandatory=$true)][int]$AppPid,
    [int]$Seconds = 300,
    [string]$Scenario = 'idle',
    [string]$OutputPath = ''
)
$ErrorActionPreference = 'Stop'
$samples = @()
$previousCpu = @{}
$clock = [System.Diagnostics.Stopwatch]::StartNew()
$previousTime = $clock.Elapsed.TotalSeconds
while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
    $all = @(Get-CimInstance Win32_Process)
    $owned = [System.Collections.Generic.HashSet[int]]::new()
    [void]$owned.Add($AppPid)
    do {
        $changed = $false
        foreach ($process in $all) {
            if ($owned.Contains([int]$process.ParentProcessId) -and $owned.Add([int]$process.ProcessId)) { $changed = $true }
        }
    } while ($changed)
    $stats = @(Get-CimInstance Win32_PerfRawData_PerfProc_Process | Where-Object { $owned.Contains([int]$_.IDProcess) })
    $currentTime = $clock.Elapsed.TotalSeconds
    $elapsed = $currentTime - $previousTime
    $cpu = 0.0
    $nextCpu = @{}
    foreach ($processId in $owned) {
        $process = Get-Process -Id $processId -ErrorAction SilentlyContinue
        if ($process) {
            $nextCpu[$processId] = $process.TotalProcessorTime.TotalSeconds
            if ($previousCpu.ContainsKey($processId)) { $cpu += [Math]::Max(0, $nextCpu[$processId] - $previousCpu[$processId]) }
        }
    }
    if ($samples.Count -gt 0 -or $previousCpu.Count -gt 0) {
        $samples += [pscustomobject]@{
            seconds = [Math]::Round($currentTime, 2)
            processes = $stats.Count
            privateWorkingSetMiB = [Math]::Round(($stats | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB, 2)
            workingSetMiB = [Math]::Round(($stats | Measure-Object WorkingSet -Sum).Sum / 1MB, 2)
            privateBytesMiB = [Math]::Round(($stats | Measure-Object PrivateBytes -Sum).Sum / 1MB, 2)
            cpuPercentOneCore = [Math]::Round(100 * $cpu / $elapsed, 3)
        }
    }
    $previousCpu = $nextCpu; $previousTime = $currentTime
    Start-Sleep -Seconds 2
}
if (!$samples.Count) { throw 'No process samples were captured.' }
$sorted = @($samples.cpuPercentOneCore | Sort-Object)
$result = [ordered]@{
    scenario = $Scenario
    appPid = $AppPid
    durationSeconds = [Math]::Round($clock.Elapsed.TotalSeconds, 2)
    sampleCount = $samples.Count
    averagePrivateWorkingSetMiB = [Math]::Round(($samples | Measure-Object privateWorkingSetMiB -Average).Average, 2)
    peakPrivateWorkingSetMiB = ($samples | Measure-Object privateWorkingSetMiB -Maximum).Maximum
    averageWorkingSetMiB = [Math]::Round(($samples | Measure-Object workingSetMiB -Average).Average, 2)
    averagePrivateBytesMiB = [Math]::Round(($samples | Measure-Object privateBytesMiB -Average).Average, 2)
    averageCpuPercentOneCore = [Math]::Round(($samples | Measure-Object cpuPercentOneCore -Average).Average, 3)
    p95CpuPercentOneCore = $sorted[[Math]::Min($sorted.Count-1, [Math]::Ceiling($sorted.Count * .95)-1)]
    samples = $samples
}
$json = $result | ConvertTo-Json -Depth 5
if ($OutputPath) { Set-Content -LiteralPath $OutputPath -Value $json -Encoding utf8 }
$result.Remove('samples')
$result | ConvertTo-Json
