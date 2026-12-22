<#
.SYNOPSIS
  Installs, updates or uninstalls Pine Island: the Bar and the Island app.

.DESCRIPTION
  Run it again to update. With Cargo.toml next to it, this is a checkout: the Bar files are linked
  into it and the Island app is built with cargo. Without one, this is an extracted Release folder:
  the Bar files are copied and the island.exe next to this script is used.

  It does not install the Prerequisites (YASB, Windhawk, the font) or apply the Taskbar settings.

.PARAMETER Uninstall
  Remove the Island app, put back the YASB config you had before, and print how to remove the rest.

.PARAMETER NonInteractive
  Ask nothing.

.PARAMETER ConfigDir
  YASB config folder. Default: %YASB_CONFIG_HOME%, else %USERPROFILE%\.config\yasb.

.PARAMETER LinkType
  Auto (link in a checkout, copy in a Release), Symlink, HardLink, or Copy.

.PARAMETER IslandExe
  The Island app to install, instead of the default for the mode.

.PARAMETER IslandDir
  Where the Island app and installed.json go. Default: %LOCALAPPDATA%\pine-island.

.PARAMETER RunKey
  Registry key of the Island app's start-at-sign-in entry. Tests point it at a throw-away key.

.PARAMETER NoStart
  Do not start the Island app now.

.PARAMETER Yasbc
  YASB's command-line tool. Tests point it at a stub.

.PARAMETER YasbProcess
  Process name that means YASB is running. Tests point it at a stand-in.
#>
[CmdletBinding()]
param(
  [switch]$Uninstall,
  [switch]$NonInteractive,
  [string]$ConfigDir,
  [ValidateSet('Auto', 'Symlink', 'HardLink', 'Copy')][string]$LinkType = 'Auto',
  [string]$IslandExe,
  [string]$IslandDir,
  [string]$RunKey,
  [switch]$NoStart,
  [string]$Yasbc = 'yasbc',
  [string]$YasbProcess = 'yasb'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$Root = $PSScriptRoot
$Install = Join-Path $Root 'bar\install.ps1'
$Checkout = Test-Path -LiteralPath (Join-Path $Root 'Cargo.toml') -PathType Leaf

if (-not $ConfigDir) {
  if ($env:YASB_CONFIG_HOME) { $ConfigDir = $env:YASB_CONFIG_HOME }
  else { $ConfigDir = Join-Path $env:USERPROFILE '.config\yasb' }
}
$ConfigDir = [IO.Path]::GetFullPath($PSCmdlet.GetUnresolvedProviderPathFromPSPath($ConfigDir)).TrimEnd('\')
if (-not $IslandDir) { $IslandDir = Join-Path $env:LOCALAPPDATA 'pine-island' }
$IslandDir = [IO.Path]::GetFullPath($PSCmdlet.GetUnresolvedProviderPathFromPSPath($IslandDir)).TrimEnd('\')

# A file downloaded in a browser is marked as from the internet. Only what a Release ships: someone
# may have extracted the zip straight into their Downloads folder.
'setup.ps1', 'island.exe', 'VERSION', 'bar', 'windhawk' | ForEach-Object { Join-Path $Root $_ } |
  Where-Object { Test-Path -LiteralPath $_ } |
  ForEach-Object { Get-ChildItem -LiteralPath $_ -Recurse -File -Force } |
  Unblock-File -ErrorAction SilentlyContinue

# What a change means for a running YASB: these three files are all it reads from Setup.
function Get-Fingerprint([string[]]$Names) {
  ($Names | ForEach-Object {
      $p = Join-Path $ConfigDir $_
      try { [Convert]::ToBase64String([IO.File]::ReadAllBytes($p)) } catch { '-' }
    }) -join '|'
}

function Test-YasbRunning { @(Get-Process -Name $YasbProcess -ErrorAction SilentlyContinue).Count -gt 0 }

function Invoke-Yasbc($Command, [string]$Verb) {
  & $Command.Source $Verb
  if ($LASTEXITCODE -ne 0) { Write-Warning "yasbc $Verb failed (exit code $LASTEXITCODE)." }
}

$forward = @{ ConfigDir = $ConfigDir; IslandDir = $IslandDir }
if ($RunKey) { $forward.RunKey = $RunKey }
$yasbcCommand = Get-Command $Yasbc -CommandType Application, ExternalScript -ErrorAction SilentlyContinue |
  Select-Object -First 1
$barBefore = Get-Fingerprint 'config.yaml', 'styles.css'

if ($Uninstall) {
  & $Install @forward -Uninstall -RestoreConfig
  if ($yasbcCommand -and (Test-YasbRunning) -and (Get-Fingerprint 'config.yaml', 'styles.css') -ne $barBefore) {
    Invoke-Yasbc $yasbcCommand 'reload'
  }
  $apply = Join-Path $Root 'windhawk\apply.ps1'
  # The oldest backup holds the settings from before Pine Island.
  $backup = Get-ChildItem -LiteralPath $IslandDir -Directory -Filter 'windhawk-backup-*' -ErrorAction SilentlyContinue |
    Sort-Object Name | Select-Object -First 1
  $from = if ($backup) { $backup.FullName } else { "$IslandDir\windhawk-backup-<timestamp>" }
  Write-Host ''
  Write-Host 'To restore your Windhawk settings, from an elevated PowerShell:'
  Write-Host "  powershell -ExecutionPolicy Bypass -File `"$apply`" -Restore `"$from`""
  Write-Host 'YASB still starts at sign-in. To stop that: yasbc disable-autostart'
  Write-Host 'The Prerequisites stay installed. To remove them:'
  Write-Host '  winget pin remove AmN.yasb'
  Write-Host '  winget uninstall AmN.yasb'
  Write-Host '  winget uninstall RamenSoftware.Windhawk'
  Write-Host '  winget uninstall DEVCOM.JetBrainsMonoNerdFont'
  return
}

# Before anything changes: install.ps1 only looks at the exe after it has replaced the Bar files.
if ($IslandExe -and -not (Test-Path -LiteralPath $IslandExe -PathType Leaf)) { throw "No Island app at $IslandExe (-IslandExe)." }
$version = 'unknown'
if ($Checkout) {
  $manifest = Join-Path $Root 'crates\island\Cargo.toml'
  if (Test-Path -LiteralPath $manifest) {
    $m = [regex]::Match([IO.File]::ReadAllText($manifest), '(?m)^version\s*=\s*"(?<v>[^"]+)"')
    if ($m.Success) { $version = $m.Groups['v'].Value }
  }
} else {
  $versionFile = Join-Path $Root 'VERSION'
  if (Test-Path -LiteralPath $versionFile) { $version = [IO.File]::ReadAllText($versionFile).Trim() }
  if (-not $IslandExe) {
    $IslandExe = Join-Path $Root 'island.exe'
    if (-not (Test-Path -LiteralPath $IslandExe -PathType Leaf)) {
      throw "No island.exe next to setup.ps1 ($Root). Download the Release zip again."
    }
  }
  if ($LinkType -eq 'Auto') { $LinkType = 'Copy' }
}

$forward.LinkType = $LinkType
$forward.Version = $version
if ($IslandExe) { $forward.IslandExe = $IslandExe }
if ($NoStart) { $forward.NoStart = $true }
if (-not $NonInteractive) { $forward.Prompt = $true }

$envBefore = Get-Fingerprint '.env'
& $Install @forward

if (-not $yasbcCommand) {
  Write-Warning 'yasbc is not on PATH, so the Bar was not started. Install YASB 2.0.9 and run setup.ps1 again.'
  return
}
Invoke-Yasbc $yasbcCommand 'enable-autostart'
# A YASB started from here inherits this process's variables, and they would win over .env.
'PINE_ISLAND_NAME', 'YASB_WEATHER_LOCATION', 'YASB_WEATHER_API_KEY' |
  ForEach-Object { Remove-Item -LiteralPath "Env:$_" -ErrorAction SilentlyContinue }
if (-not (Test-YasbRunning)) {
  Invoke-Yasbc $yasbcCommand 'start'
} elseif ((Get-Fingerprint '.env') -ne $envBefore) {
  # YASB 2.0.9's reload starts a new process that keeps the old one's variables, and .env does not
  # override them. Only a stop and a start show a changed value.
  Invoke-Yasbc $yasbcCommand 'stop'
  for ($i = 0; $i -lt 100 -and (Test-YasbRunning); $i++) { Start-Sleep -Milliseconds 100 }
  if (Test-YasbRunning) { Write-Warning 'YASB did not stop. Quit it and start it again to see the new .env values.' }
  else { Invoke-Yasbc $yasbcCommand 'start' }
} elseif ((Get-Fingerprint 'config.yaml', 'styles.css') -ne $barBefore) {
  Invoke-Yasbc $yasbcCommand 'reload'
}
