<#
.SYNOPSIS
Launches island.exe with a scripted session, opens and closes the Player with real clicks and Esc,
and reports what one open + close costs in CPU, plus the working set with the Player open.

.EXAMPLE
./tools/measure-morph.ps1 -IslandArgs '--fake-media','Song|Artist','--fake-duration','3600','--fake-lyrics','song.lrc'
#>
param(
    [string[]]$IslandArgs = @(),
    [string]$Exe = "$PSScriptRoot/../target/release/island.exe",
    [int]$Morphs = 30,
    [int]$WarmupSeconds = 8
)
$ErrorActionPreference = 'Stop'
Add-Type -Namespace MeasureMorph -Name Native -MemberDefinition @'
[DllImport("kernel32.dll")] public static extern bool QueryProcessCycleTime(IntPtr h, out ulong cycles);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
[DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT r);
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
'@
[void][MeasureMorph.Native]::SetProcessDPIAware()
function Get-Cycles($p) { $c = [uint64]0; [void][MeasureMorph.Native]::QueryProcessCycleTime($p.Handle, [ref]$c); $c }
$hz = (Get-CimInstance Win32_Processor | Select-Object -First 1).MaxClockSpeed * 1e6

$start = @{ FilePath = (Resolve-Path $Exe); PassThru = $true }
if ($IslandArgs) { $start.ArgumentList = $IslandArgs }
$proc = Start-Process @start
try {
    Start-Sleep -Seconds $WarmupSeconds
    $proc.Refresh()
    if ($proc.HasExited) { throw "island.exe exited early with code $($proc.ExitCode)" }
    $proc.Refresh()
    $hwnd = $proc.MainWindowHandle
    if ($hwnd -eq [IntPtr]::Zero) { throw 'no Island window' }
    $r = New-Object MeasureMorph.Native+RECT
    [void][MeasureMorph.Native]::GetWindowRect($hwnd, [ref]$r)
    $cx = [int](($r.Left + $r.Right) / 2); $cy = [int](($r.Top + $r.Bottom) / 2)

    $openWs = @(); $closedWs = @(); $openCommit = @(); $closedCommit = @()
    $cyclesStart = Get-Cycles $proc
    $clock = [Diagnostics.Stopwatch]::StartNew()
    for ($i = 0; $i -lt $Morphs; $i++) {
        [void][MeasureMorph.Native]::SetCursorPos($cx, $cy)
        [MeasureMorph.Native]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)   # left down
        [MeasureMorph.Native]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)   # left up
        Start-Sleep -Milliseconds 700
        $proc.Refresh(); $openWs += $proc.WorkingSet64; $openCommit += $proc.PrivateMemorySize64
        [MeasureMorph.Native]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero)
        [MeasureMorph.Native]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 700
        $proc.Refresh(); $closedWs += $proc.WorkingSet64; $closedCommit += $proc.PrivateMemorySize64
    }
    $cycles = (Get-Cycles $proc) - $cyclesStart
    $cpuMs = $cycles / $hz * 1000
    $mb = { param($xs) [math]::Round((($xs | Measure-Object -Average).Average) / 1MB, 2) }
    $peak = { param($xs) [math]::Round((($xs | Measure-Object -Maximum).Maximum) / 1MB, 2) }
    [pscustomobject]@{
        Args                  = ($IslandArgs -join ' ')
        Morphs                = $Morphs
        CpuMsPerOpenAndClose  = [math]::Round($cpuMs / $Morphs, 2)
        CpuMsPerMorph         = [math]::Round($cpuMs / $Morphs / 2, 2)
        WsOpenMB              = & $mb $openWs
        WsOpenPeakMB          = & $peak $openWs
        WsClosedMB            = & $mb $closedWs
        WsClosedPeakMB        = & $peak $closedWs
        CommitOpenMB          = & $mb $openCommit
        CommitClosedMB        = & $mb $closedCommit
        Seconds               = [math]::Round($clock.Elapsed.TotalSeconds, 1)
    }
}
finally {
    if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
}
