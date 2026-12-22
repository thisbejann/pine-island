<#
.SYNOPSIS
  Applies the Pine Island Taskbar settings to Windhawk, or restores a backup of the old ones.

.DESCRIPTION
  Reads windhawk\settings\<mod-id>.json and writes each mod's settings (and its enabled/disabled
  state) into Windhawk's registry store. Mods without a file here are never touched.

  Apply (default):
    1. Checks that every mod in windhawk\settings is installed in Windhawk. Nothing is written when
       one is missing (install Taskbar Background Helper from Windhawk's mod browser first). A file
       that only disables its mod (no settings) is skipped with a note when that mod is missing.
    2. Does nothing, and says so, when the registry already matches the files (safe to re-run).
    3. Otherwise exports every mod it is about to change to <BackupDir>\<mod-id>.reg, then replaces
       the mod's Settings key and Disabled value, and bumps SettingsChangeTime so Windhawk reloads
       the mod live. No restart is needed.

  Restore (-Restore <backup dir>): deletes each backed-up mod's Settings key and re-imports the .reg
  files, which brings back the old settings and enabled state.

  Windhawk keeps its store under HKLM (see RegistryKey in "C:\Program Files\Windhawk\windhawk.ini"),
  so apply and restore must run from an elevated PowerShell.

.PARAMETER SettingsDir
  Folder with the <mod-id>.json files. Default: windhawk\settings next to this script.

.PARAMETER ModsKey
  Registry key that holds the mods. Default: HKLM:\SOFTWARE\Windhawk\Engine\Mods. Tests point it at a
  throw-away key.

.PARAMETER BackupDir
  Where the pre-change export goes. Default: %LOCALAPPDATA%\pine-island\windhawk-backup-<timestamp>.

.PARAMETER Restore
  A backup folder written by an earlier apply. Restores it instead of applying.
#>
[CmdletBinding()]
param(
  [string]$SettingsDir,
  [string]$ModsKey = 'HKLM:\SOFTWARE\Windhawk\Engine\Mods',
  [string]$BackupDir,
  [string]$Restore
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

if (-not $SettingsDir) { $SettingsDir = Join-Path $PSScriptRoot 'settings' }

function Get-RegPath([string]$psPath) { $psPath -replace '^(HK[A-Z_]+):\\?', '$1\' }

function Get-Desired([string]$file) {
  $j = Get-Content -LiteralPath $file -Raw -Encoding UTF8 | ConvertFrom-Json
  $settings = $null
  if ($j.PSObject.Properties['settings']) {
    $settings = [ordered]@{}
    foreach ($p in $j.settings.PSObject.Properties) { $settings[$p.Name] = $p.Value }
  }
  [pscustomobject]@{ Mod = [string]$j.mod; Disabled = [bool]$j.disabled; Settings = $settings }
}

function Get-Current([string]$modKey) {
  $item = Get-Item -LiteralPath $modKey
  $disabled = [int]$item.GetValue('Disabled', 0)
  $sk = Join-Path $modKey 'Settings'
  $vals = [ordered]@{}
  if (Test-Path -LiteralPath $sk) {
    $k = Get-Item -LiteralPath $sk
    foreach ($n in $k.GetValueNames()) { $vals[$n] = $k.GetValue($n) }
  }
  [pscustomobject]@{ Disabled = [bool]$disabled; Settings = $vals }
}

function Test-Matches($want, $have) {
  if ($want.Disabled -ne $have.Disabled) { return $false }
  if ($null -eq $want.Settings) { return $true }
  if ($want.Settings.Count -ne $have.Settings.Count) { return $false }
  foreach ($n in $want.Settings.Keys) {
    if (-not $have.Settings.Contains($n)) { return $false }
    if ($want.Settings[$n] -is [string]) {
      if ($have.Settings[$n] -isnot [string] -or $have.Settings[$n] -cne $want.Settings[$n]) { return $false }
    } elseif ($have.Settings[$n] -isnot [int] -or [int]$have.Settings[$n] -ne [int]$want.Settings[$n]) { return $false }
  }
  $true
}

function Invoke-Reg([string[]]$a) {
  $ErrorActionPreference = 'Continue'
  $out = & reg.exe @a 2>&1 | Out-String
  if ($LASTEXITCODE -ne 0) { throw "reg $($a -join ' ') failed: $out" }
}

function Set-ChangeTime([string]$modKey) {
  Set-ItemProperty -LiteralPath $modKey -Name SettingsChangeTime -Type DWord `
    -Value ([int][Math]::Min([int]::MaxValue, [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()))
}

try {
  if ($Restore) {
    $reg = @(Get-ChildItem -LiteralPath $Restore -Filter '*.reg' -ErrorAction Stop)
    if ($reg.Count -eq 0) { throw "No .reg files in $Restore." }
    foreach ($f in $reg) {
      $name = [IO.Path]::GetFileNameWithoutExtension($f.Name)
      $sk = Join-Path (Join-Path $ModsKey $name) 'Settings'
      if (Test-Path -LiteralPath $sk) { Remove-Item -LiteralPath $sk -Recurse -Force }
      Invoke-Reg @('import', $f.FullName)
      Set-ChangeTime (Join-Path $ModsKey $name)
      Write-Host "Restored $name from $($f.FullName)."
    }
    return
  }

  $files = @(Get-ChildItem -LiteralPath $SettingsDir -Filter '*.json' | Sort-Object Name)
  if ($files.Count -eq 0) { throw "No settings files in $SettingsDir." }
  $plan = @(foreach ($f in $files) {
    $want = Get-Desired $f.FullName
    $modKey = Join-Path $ModsKey $want.Mod
    if (-not (Test-Path -LiteralPath $modKey)) {
      if ($want.Disabled -and $null -eq $want.Settings) {
        Write-Host "$($want.Mod): not installed, nothing to disable; skipped."
        continue
      }
      throw "Mod '$($want.Mod)' is not installed in Windhawk. Install it from Windhawk's mod browser, then run this again."
    }
    [pscustomobject]@{ Want = $want; Key = $modKey; Same = (Test-Matches $want (Get-Current $modKey)) }
  })
  $todo = @($plan | Where-Object { -not $_.Same })
  foreach ($p in $plan | Where-Object { $_.Same }) { Write-Host "$($p.Want.Mod): already applied." }
  if ($todo.Count -eq 0) { return }

  if (-not $BackupDir) { $BackupDir = Join-Path $env:LOCALAPPDATA ('pine-island\windhawk-backup-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
  New-Item -ItemType Directory -Path $BackupDir -Force | Out-Null
  foreach ($p in $todo) {
    Invoke-Reg @('export', (Get-RegPath $p.Key), (Join-Path $BackupDir "$($p.Want.Mod).reg"), '/y')
  }
  Write-Host "Backed up $($todo.Count) mod(s) to $BackupDir"
  Write-Host "Restore with: powershell -File `"$PSCommandPath`" -Restore `"$BackupDir`""

  foreach ($p in $todo) {
    if ($null -ne $p.Want.Settings) {
      $sk = Join-Path $p.Key 'Settings'
      if (Test-Path -LiteralPath $sk) { Remove-Item -LiteralPath $sk -Recurse -Force }
      New-Item -Path $sk -Force | Out-Null
      foreach ($n in $p.Want.Settings.Keys) {
        $v = $p.Want.Settings[$n]
        if ($v -is [string]) { New-ItemProperty -LiteralPath $sk -Name $n -PropertyType String -Value $v | Out-Null }
        else { New-ItemProperty -LiteralPath $sk -Name $n -PropertyType DWord -Value ([int]$v) | Out-Null }
      }
    }
    Set-ItemProperty -LiteralPath $p.Key -Name Disabled -Type DWord -Value ([int]$p.Want.Disabled)
    Set-ChangeTime $p.Key
    Write-Host "$($p.Want.Mod): applied."
  }
} catch [System.UnauthorizedAccessException], [System.Security.SecurityException] {
  [Console]::Error.WriteLine("Windhawk's settings are under HKLM; run this from an elevated PowerShell. ($($_.Exception.Message))")
  exit 2
} catch {
  [Console]::Error.WriteLine($_.Exception.Message)
  exit 1
}
