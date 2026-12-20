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
Add-Type -Namespace MeasureIsland -Name Native -MemberDefinition '[DllImport("kernel32.dll")] public static extern bool QueryProcessCycleTime(IntPtr h, out ulong cycles);'
# TotalProcessorTime is charged per clock tick and can miss sub-millisecond draws; cycles do not.
function Get-Cycles($p) { $c = [uint64]0; [void][MeasureIsland.Native]::QueryProcessCycleTime($p.Handle, [ref]$c); $c }
$hz = (Get-CimInstance Win32_Processor | Select-Object -First 1).MaxClockSpeed * 1e6

$start = @{ FilePath = (Resolve-Path $Exe); PassThru = $true }
if ($IslandArgs) { $start.ArgumentList = $IslandArgs }
$proc = Start-Process @start
try {
    Start-Sleep -Seconds $WarmupSeconds
    $proc.Refresh()
    if ($proc.HasExited) { throw "island.exe exited early with code $($proc.ExitCode)" }

    $instance = (Get-Counter '\Process(island*)\ID Process').CounterSamples |
        Where-Object { $_.CookedValue -eq $proc.Id } | Select-Object -First 1
    $name = $instance.InstanceName

    $cpuStart = $proc.TotalProcessorTime
    $cyclesStart = Get-Cycles $proc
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
    $cycleCpu = ((Get-Cycles $proc) - $cyclesStart) / $hz / $clock.Elapsed.TotalSeconds / [Environment]::ProcessorCount * 100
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
        CycleCpuPercent  = [math]::Round($cycleCpu, 4)
        Seconds          = $Seconds
        LogicalCpus      = [Environment]::ProcessorCount
    }
}
finally {
    if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
}
