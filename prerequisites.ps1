<#
.SYNOPSIS
  The Prerequisites and Taskbar half of Setup. Used by setup.ps1, not run by hand.

.DESCRIPTION
  -Detect writes what this PC has as one object. It reads the registry and the installed fonts, not
  winget, so it needs no elevation and finds tools installed without winget.

  Otherwise this is Setup's one elevated child: it installs what -Install names with winget, waits for
  the Windhawk mods (-Apply), applies or restores the Taskbar settings with windhawk\apply.ps1, and
  writes what happened to -ResultFile as JSON. Nothing per-user is done here, because an elevated
  process may run as another account.

.PARAMETER Install
  Comma-separated: yasb, windhawk, font.

.PARAMETER Restore
  Windhawk backup folders separated by "|". For each mod the first folder that has it wins.

.PARAMETER Winget
  winget. Tests point it, and the parameters below, at stand-ins.
#>
[CmdletBinding()]
param(
  [switch]$Detect,
  [string]$Install,
  [switch]$Apply,
  [string]$Restore,
  [string]$BackupDir,
  [string]$ResultFile,
  [switch]$NonInteractive,
  [string]$Winget = 'winget',
  [string]$ModsKey = 'HKLM:\SOFTWARE\Windhawk\Engine\Mods',
  [string]$UninstallKey,
  [string]$FontFamily = 'JetBrainsMono NF',
  [string]$Windhawk,
  [string]$Yasbc = 'yasbc'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$YasbVersion = '2.0.9'
$Packages = @{
  yasb     = @{ Id = 'AmN.yasb'; Name = "YASB $YasbVersion"; Version = $YasbVersion }
  windhawk = @{ Id = 'RamenSoftware.Windhawk'; Name = 'Windhawk'; Version = $null }
  font     = @{ Id = 'DEVCOM.JetBrainsMonoNerdFont'; Name = 'JetBrainsMono Nerd Font'; Version = $null }
}
$ModNames = @{ 'windows-11-taskbar-styler' = 'Windows 11 Taskbar Styler'; 'taskbar-background-helper' = 'Taskbar Background Helper' }

function Find-Program([string]$Name) {
  $c = Get-Command $Name -CommandType Application, ExternalScript -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($c) { return $c.Source }
  return $null
}

# The Apps and Features entry whose name matches, or $null.
function Find-Installed([string]$Pattern) {
  $roots = if ($UninstallKey) { @($UninstallKey) } else {
    'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'
    'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
  }
  foreach ($root in $roots) {
    foreach ($key in @(Get-ChildItem -LiteralPath $root -ErrorAction SilentlyContinue)) {
      if ([string]$key.GetValue('DisplayName') -match $Pattern) {
        return @{ Version = [string]$key.GetValue('DisplayVersion'); Location = [string]$key.GetValue('InstallLocation') }
      }
    }
  }
  return $null
}

# State: missing, target (2.0.9), older, newer (a later 2.x), incompatible (3 or later), or unknown.
function Get-Yasb {
  $entry = Find-Installed '^YASB( Reborn)?$'
  $version = $null
  if ($entry) { $version = $entry.Version }
  else {
    $exe = Find-Program $Yasbc
    if (-not $exe) { return [pscustomobject]@{ State = 'missing'; Version = $null } }
    $version = [string](Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
  }
  $m = [regex]::Match([string]$version, '^\s*(\d+)\.(\d+)\.(\d+)')
  if (-not $m.Success) { return [pscustomobject]@{ State = 'unknown'; Version = $version } }
  $v = New-Object Version ([int]$m.Groups[1].Value), ([int]$m.Groups[2].Value), ([int]$m.Groups[3].Value)
  $state = if ($v.Major -ge 3) { 'incompatible' } elseif ($v -eq [version]$YasbVersion) { 'target' }
  elseif ($v -lt [version]$YasbVersion) { 'older' } else { 'newer' }
  [pscustomobject]@{ State = $state; Version = "$v" }
}

function Get-WindhawkExe {
  if ($Windhawk) {
    if (Test-Path -LiteralPath $Windhawk -PathType Leaf) { return $Windhawk }
    return $null
  }
  $entry = Find-Installed '^Windhawk'
  $dirs = @()
  if ($entry -and $entry.Location) { $dirs += $entry.Location.Trim('"') }
  $dirs += Join-Path $env:ProgramFiles 'Windhawk'
  foreach ($d in $dirs) {
    $exe = Join-Path $d 'windhawk.exe'
    if (Test-Path -LiteralPath $exe -PathType Leaf) { return $exe }
  }
  return $null
}

function Test-Font {
  Add-Type -AssemblyName System.Drawing
  $all = New-Object System.Drawing.Text.InstalledFontCollection
  try { return @($all.Families | Where-Object { $_.Name -eq $FontFamily }).Count -gt 0 } finally { $all.Dispose() }
}

if ($Detect) {
  return [pscustomobject]@{
    Yasb     = Get-Yasb
    Windhawk = Get-WindhawkExe
    Font     = Test-Font
    Winget   = Find-Program $Winget
  }
}

# ---------------------------------------------------------------- the elevated child
$result = @{ done = @(); skipped = @(); failed = @(); backup = $null; restored = $false; finished = $false }
function Save-Result {
  if ($ResultFile) { [IO.File]::WriteAllText($ResultFile, ($result | ConvertTo-Json), (New-Object System.Text.UTF8Encoding($false))) }
}
function Add-Outcome([string]$Kind, [string]$Text) {
  $result[$Kind] = @($result[$Kind]) + $Text
  Write-Host $Text
  Save-Result
}

$applyScript = Join-Path $PSScriptRoot 'windhawk\apply.ps1'
function Invoke-Apply([hashtable]$Arguments) {
  $global:LASTEXITCODE = 0
  & $applyScript -ModsKey $ModsKey @Arguments
}

function Install-Package([string]$Key) {
  $p = $Packages[$Key]
  $winget = Find-Program $Winget
  if (-not $winget) {
    Add-Outcome failed "$($p.Name): winget is not available to the elevated account ($env:USERNAME). Install it yourself: winget install --id $($p.Id)"
    return
  }
  $arguments = @('install', '--id', $p.Id, '--exact', '--source', 'winget', '--silent', '--no-upgrade',
    '--accept-source-agreements', '--accept-package-agreements', '--disable-interactivity')
  if ($p.Version) { $arguments += '--version', $p.Version }
  Write-Host "Installing $($p.Name)..."
  & $winget @arguments | Out-Host
  # 0, already installed (winget and installer), nothing to upgrade, and restart to finish.
  if ($LASTEXITCODE -eq 0 -or $LASTEXITCODE -in -1978335135, -1978334963, -1978335189) { Add-Outcome done "Installed $($p.Name)." }
  elseif ($LASTEXITCODE -eq -1978334967) { Add-Outcome done "Installed $($p.Name). Restart the PC to finish it." }
  else { Add-Outcome failed ("{0}: winget failed with exit code {1} (0x{1:X8})." -f $p.Name, $LASTEXITCODE) }
}

# The mods the settings need that Windhawk does not have.
function Get-MissingMod {
  $ids = @(Invoke-Apply @{ Check = $true })
  if ($LASTEXITCODE -eq 4) { return $ids }
}

function Read-Answer([string]$Question) {
  try {
    if ([Console]::IsInputRedirected) { Write-Host "${Question}:"; return [Console]::In.ReadLine() }
    return Read-Host $Question
  } catch { return $null }
}

# Waits until the mods are there. $false when the user skips, or nobody can be asked.
function Wait-Mods {
  $missing = @(Get-MissingMod)
  if ($missing.Count -eq 0) { return $true }
  $names = @($missing | ForEach-Object { if ($ModNames.ContainsKey($_)) { $ModNames[$_] } else { $_ } })
  $exe = Get-WindhawkExe
  if (-not $exe) { Add-Outcome skipped 'Taskbar: Windhawk is not installed.'; return $false }
  if (-not $NonInteractive) {
    try { Start-Process -FilePath $exe } catch { Write-Warning "Could not open Windhawk; open it from the Start menu. ($($_.Exception.Message))" }
    while ($true) {
      Write-Host ''
      Write-Host 'In Windhawk, choose Explore, then install:'
      foreach ($n in $names) { Write-Host "  - $n" }
      $answer = Read-Answer 'Press Enter when done, or type s and Enter to skip the Taskbar'
      # $null is the end of the input: nobody is there to answer.
      if ($null -eq $answer -or $answer.Trim() -eq 's') { break }
      $missing = @(Get-MissingMod)
      if ($missing.Count -eq 0) { return $true }
      $names = @($missing | ForEach-Object { if ($ModNames.ContainsKey($_)) { $ModNames[$_] } else { $_ } })
      Write-Host 'Still missing.'
    }
  }
  Add-Outcome skipped "Taskbar: install $($names -join ' and ') in Windhawk, then run setup.ps1 again."
  return $false
}

$code = 0
try {
  Save-Result
  foreach ($key in @($Install -split ',' | Where-Object { $_ })) {
    try { Install-Package $key } catch { Add-Outcome failed "$($Packages[$key].Name): $($_.Exception.Message)" }
  }
  if ($Apply -and (Wait-Mods)) {
    $arguments = @{}
    if ($BackupDir) { $arguments.BackupDir = $BackupDir }
    Invoke-Apply $arguments
    if ($BackupDir -and (Test-Path -LiteralPath $BackupDir)) { $result.backup = $BackupDir }
    if ($LASTEXITCODE -eq 0) { Add-Outcome done 'Applied the Taskbar settings.' }
    else { Add-Outcome failed "Taskbar: windhawk\apply.ps1 failed (exit code $LASTEXITCODE)." }
  }
  if ($Restore) {
    Invoke-Apply @{ Restore = @($Restore -split '\|') }
    if ($LASTEXITCODE -eq 0) { $result.restored = $true; Add-Outcome done 'Restored your Windhawk settings.' }
    else { Add-Outcome failed "Windhawk settings: restore failed (exit code $LASTEXITCODE)." }
  }
  $result.finished = $true
} catch {
  Add-Outcome failed $_.Exception.Message
  $code = 1
} finally {
  Save-Result
}
exit $code
