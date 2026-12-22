# Passive sampler for already-running ArctaRust processes. No installation,
# launch, termination, elevation or changes to shell settings.
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][ValidateNotNullOrEmpty()][string]$Label,
    [ValidateRange(5,600)][int]$Seconds=60,
    [ValidateRange(1,10)][int]$Interval=1,
    [string[]]$ProcessName=@('topbar','rs-shell','rs','rs-launcher','rust-explorer','Task manager','rust-settings'),
    [string]$OutputDirectory
)
$ErrorActionPreference='Stop'
$logical=[Environment]::ProcessorCount
$rows=[System.Collections.Generic.List[object]]::new()
$previous=@{}
$watch=[Diagnostics.Stopwatch]::StartNew()
do {
    $now=$watch.Elapsed.TotalSeconds
    $seen=@{}
    foreach($p in @(Get-Process -Name $ProcessName -ErrorAction SilentlyContinue | Sort-Object Id -Unique)) {
        try {
            $p.Refresh()
            if($p.HasExited){continue}
            $key='{0}:{1}' -f $p.Id,$p.StartTime.ToUniversalTime().Ticks
            $cpu=$p.TotalProcessorTime.TotalSeconds
            $percent=$null
            if($previous.ContainsKey($key)){
                $dt=$now-$previous[$key].Time
                $delta=$cpu-$previous[$key].Cpu
                if($dt -gt 0 -and $delta -ge 0){
                    $percent=[math]::Round(100*$delta/($dt*$logical),3)
                }
            }
            $seen[$key]=@{Time=$now;Cpu=$cpu}
            $rows.Add([pscustomobject]@{
                Label=$Label;ElapsedSeconds=[math]::Round($now,3)
                Process=$p.ProcessName;PID=$p.Id;Instance=$key
                WorkingSetMiB=[math]::Round($p.WorkingSet64/1MB,2)
                PrivateMiB=[math]::Round($p.PrivateMemorySize64/1MB,2)
                CpuPercent=$percent;Handles=$p.HandleCount;Threads=$p.Threads.Count
            })
        } catch {Write-Verbose 'Skipped exited or inaccessible process.'}
        finally {$p.Dispose()}
    }
    $previous=$seen
    if($watch.Elapsed.TotalSeconds -ge $Seconds){break}
    Start-Sleep -Seconds $Interval
} while($true)
if($rows.Count -eq 0){Write-Warning 'No matching accessible processes found.';return}
$summary=@($rows | Group-Object Instance | ForEach-Object {
    $g=$_.Group
    $cpu=@($g | Where-Object {$null -ne $_.CpuPercent})
    [pscustomobject]@{
        Label=$Label;Process=$g[0].Process;PID=$g[0].PID;Samples=$g.Count
        MeanWorkingSetMiB=[math]::Round(($g | Measure-Object WorkingSetMiB -Average).Average,2)
        PeakWorkingSetMiB=($g | Measure-Object WorkingSetMiB -Maximum).Maximum
        MeanPrivateMiB=[math]::Round(($g | Measure-Object PrivateMiB -Average).Average,2)
        MeanCpuPercent=if($cpu.Count){[math]::Round(($cpu | Measure-Object CpuPercent -Average).Average,3)}else{$null}
        FirstHandles=$g[0].Handles;LastHandles=$g[-1].Handles
        PeakThreads=($g | Measure-Object Threads -Maximum).Maximum
    }
})
if($OutputDirectory){
    $dir=New-Item -ItemType Directory -Path $OutputDirectory -Force
    $stamp=[DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss-fff')
    $rows | Export-Csv -LiteralPath (Join-Path $dir.FullName "samples-$stamp.csv") -NoTypeInformation
    $summary | Export-Csv -LiteralPath (Join-Path $dir.FullName "summary-$stamp.csv") -NoTypeInformation
}
$summary | Format-Table -AutoSize
# Compare three equal-duration runs on reviewed builds in a test environment.
# Working sets can overlap; GPU utilization and frame timing are not sampled.
