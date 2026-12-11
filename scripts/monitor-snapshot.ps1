# Read-only local performance snapshot. No process command lines, writes or elevation.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$warnings = New-Object 'System.Collections.Generic.List[string]'
function Read-Metric([string]$Class, [string[]]$Property, [string]$Filter = '') {
    try {
        $params = @{ ClassName = $Class; Property = $Property; OperationTimeoutSec = 5; ErrorAction = 'Stop' }
        if ($Filter) { $params.Filter = $Filter }
        Get-CimInstance @params
    } catch {
        $warnings.Add("$Class unavailable")
    }
}
function Sum-Value($Rows, [string]$Property) {
    if (@($Rows).Count -eq 0) { return $null }
    [double]($Rows | Measure-Object -Property $Property -Sum).Sum
}
$cpu = @(Read-Metric 'Win32_PerfFormattedData_PerfOS_Processor' @('Name','PercentProcessorTime') "Name = '_Total'")
$os = @(Read-Metric 'Win32_OperatingSystem' @('TotalVisibleMemorySize','FreePhysicalMemory','LastBootUpTime'))
$disk = @(Read-Metric 'Win32_PerfFormattedData_PerfDisk_PhysicalDisk' @('Name','DiskReadBytesPersec','DiskWriteBytesPersec') "Name = '_Total'")
$network = @(Read-Metric 'Win32_PerfFormattedData_Tcpip_NetworkInterface' @('Name','BytesReceivedPersec','BytesSentPersec'))
$gpu = @(Read-Metric 'Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine' @('Name','UtilizationPercentage'))
$proc = @(Read-Metric 'Win32_PerfFormattedData_PerfProc_Process' @('Name','IDProcess','PercentProcessorTime','WorkingSet') "IDProcess > 0")
$cpuPercent = if ($cpu.Count) { [Math]::Min(100.0, [double]$cpu[0].PercentProcessorTime) } else { $null }
$memoryTotal = $null
$memoryUsed = $null
$uptime = $null
if ($os.Count) {
    $memoryTotal = [double]$os[0].TotalVisibleMemorySize * 1024
    $memoryUsed = [Math]::Max(0.0, $memoryTotal - [double]$os[0].FreePhysicalMemory * 1024)
    if ($os[0].LastBootUpTime) { $uptime = [Math]::Max(0.0, ((Get-Date) - $os[0].LastBootUpTime).TotalSeconds) }
}
# Aggregate per physical GPU engine (strip per-process prefix); busiest engine is NOT total GPU utilization.
$engines = @($gpu | Group-Object -Property { $_.Name -replace '^pid_\d+_', '' })
$gpuBusy = if ($engines.Count) {
    [Math]::Min(100.0, [double](($engines | ForEach-Object {
        ($_.Group | Measure-Object -Property UtilizationPercentage -Sum).Sum
    }) | Measure-Object -Maximum).Maximum)
} else { $null }
$logical = [Math]::Max(1, [Environment]::ProcessorCount)
$processes = @($proc | Where-Object { $_.Name -notin @('_Total','Idle') } | Sort-Object -Property WorkingSet -Descending | Select-Object -First 100 | ForEach-Object {
    [pscustomobject]@{
        Name = [string]$_.Name
        PID = [uint32]$_.IDProcess
        CpuPercent = [Math]::Round([Math]::Min(100.0, [double]$_.PercentProcessorTime / $logical), 1)
        WorkingSetMiB = [Math]::Round([double]$_.WorkingSet / 1MB, 1)
    }
})
[pscustomobject]@{
    CapturedAt = [DateTime]::UtcNow
    CpuPercent = $cpuPercent
    MemoryTotalBytes = $memoryTotal
    MemoryUsedBytes = $memoryUsed
    UptimeSeconds = $uptime
    DiskReadBytesSec = Sum-Value $disk 'DiskReadBytesPersec'
    DiskWriteBytesSec = Sum-Value $disk 'DiskWriteBytesPersec'
    NetworkRxBytesSec = Sum-Value $network 'BytesReceivedPersec'
    NetworkTxBytesSec = Sum-Value $network 'BytesSentPersec'
    GpuBusiestEnginePercent = $gpuBusy
    Processes = $processes
    Warnings = @($warnings.ToArray())
}
