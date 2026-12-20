<#
.SYNOPSIS
Launches island.exe with the given arguments and reports its memory and CPU over a stable interval.

.EXAMPLE
./tools/measure-island.ps1 -IslandArgs '--render','soft','--redraw-ms','250'
#>
param(
    [string[]]$IslandArgs = @(),
    [string]$Exe = "$PSScriptRoot/../target/release/island.exe",
    [int]$WarmupSeconds = 10,
    [int]$Seconds = 60
)
$ErrorActionPreference = 'Stop'

$proc = Start-Process -FilePath (Resolve-Path $Exe) -ArgumentList $IslandArgs -PassThru
try {
    Start-Sleep -Seconds $WarmupSeconds
    $proc.Refresh()
    if ($proc.HasExited) { throw "island.exe exited early with code $($proc.ExitCode)" }

    $instance = (Get-Counter '\Process(island*)\ID Process').CounterSamples |
        Where-Object { $_.CookedValue -eq $proc.Id } | Select-Object -First 1
    $name = $instance.InstanceName

    $cpuStart = $proc.TotalProcessorTime
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $ws = @(); $privateWs = @(); $commit = @()
    for ($i = 0; $i -lt $Seconds; $i++) {
        Start-Sleep -Seconds 1
        $proc.Refresh()
        $ws += $proc.WorkingSet64
        $commit += $proc.PrivateMemorySize64
        $privateWs += (Get-Counter "\Process($name)\Working Set - Private").CounterSamples[0].CookedValue
    }
    $proc.Refresh()
    $cpu = ($proc.TotalProcessorTime - $cpuStart).TotalMilliseconds / $clock.Elapsed.TotalMilliseconds / [Environment]::ProcessorCount * 100

    $mb = { param($xs) [math]::Round((($xs | Measure-Object -Average).Average) / 1MB, 2) }
    $peak = { param($xs) [math]::Round((($xs | Measure-Object -Maximum).Maximum) / 1MB, 2) }
    [pscustomobject]@{
        Args             = ($IslandArgs -join ' ')
        WorkingSetMB     = & $mb $ws
        WorkingSetPeakMB = & $peak $ws
        PrivateWsMB      = & $mb $privateWs
        PrivateCommitMB  = & $mb $commit
        CpuPercent       = [math]::Round($cpu, 3)
        Seconds          = $Seconds
        LogicalCpus      = [Environment]::ProcessorCount
    }
}
finally {
    if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
}
