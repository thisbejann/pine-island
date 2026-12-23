<#
.SYNOPSIS
  Installs, updates or uninstalls Pine Island: the Prerequisites, the Bar, the Island app and the Taskbar.

.DESCRIPTION
  Run it again to update. With Cargo.toml next to it, this is a checkout: the Bar files are linked
  into it and the Island app is built with cargo. Without one, this is an extracted Release folder:
  the Bar files are copied and the island.exe next to this script is used.

  First it works out, without elevation, what is missing: YASB 2.0.9, Windhawk, the font, and whether
  the Windhawk settings already match. Only when something needs admin rights does it start one elevated
  child (prerequisites.ps1, one UAC prompt). Everything per-user runs here.

  The setup.ps1 published on its own with a Release has no files next to it. It downloads that Release's
  zip to a temp folder, runs the setup.ps1 in it with the same arguments, and deletes the folder:
    irm https://github.com/thisbejann/pine-island/releases/latest/download/setup.ps1 | iex
  Arguments need the other form:
    & ([scriptblock]::Create((irm https://github.com/thisbejann/pine-island/releases/latest/download/setup.ps1))) -Uninstall

.PARAMETER Uninstall
  Remove the Island app, put back the YASB config and Windhawk settings you had before, and print how to
  remove the Prerequisites.

.PARAMETER SkipPrerequisites
  Install nothing with winget and pin nothing.

.PARAMETER SkipTaskbar
  Leave the Windhawk settings alone.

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

.PARAMETER Winget
  winget. Tests point it, and the parameters below, at stand-ins.

.PARAMETER Elevator
  A script that starts the child instead of Start-Process -Verb RunAs. It gets -Arguments (the
  powershell.exe command line) and returns the process.
#>
# Not positional: a stray value (a "True" from -Uninstall:$true, a calling script's own arguments) must
# fail, not become -ConfigDir.
[CmdletBinding(PositionalBinding = $false)]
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
  [string]$YasbProcess = 'yasb',
  [switch]$SkipPrerequisites,
  [switch]$SkipTaskbar,
  [string]$Winget = 'winget',
  [string]$Elevator,
  [string]$ModsKey = 'HKLM:\SOFTWARE\Windhawk\Engine\Mods',
  [string]$UninstallKey,
  [string]$FontFamily = 'JetBrainsMono NF',
  [string]$Windhawk
)

# One argument of a command line. Windows paths hold no double quote, but a trailing backslash would
# escape the closing one.
function ConvertTo-Argument([string]$Value) { '"' + ($Value -replace '(\\+)$', '$1$1') + '"' }

# tools\package.ps1 fills this in, only in the setup.ps1 published on its own.
$ReleaseVersion = ''

# Downloads the Release and runs its setup.ps1. This can run inside the user's own session (iex), so it
# reports failure by throwing: an exit would close their window.
function Invoke-Release([Collections.IDictionary]$Arguments) {
  $ErrorActionPreference = 'Stop'
  # Windows PowerShell's progress bar slows a download down many times.
  $ProgressPreference = 'SilentlyContinue'
  $page = 'https://github.com/thisbejann/pine-island/releases'
  if (-not $ReleaseVersion) {
    throw "The files that belong next to setup.ps1 are missing. Extract the whole Release zip, or run: irm $page/latest/download/setup.ps1 | iex"
  }
  if ($Arguments['LinkType'] -in 'Symlink', 'HardLink') {
    throw '-LinkType can only be Copy here: links would point into a temp folder that is deleted.'
  }
  # Tests serve a Release from this PC.
  $base = if ($env:PINE_ISLAND_RELEASES) { $env:PINE_ISLAND_RELEASES } else { "$page/download" }
  $url = "$base/v$ReleaseVersion/pine-island-v$ReleaseVersion.zip"
  $temp = Join-Path ([IO.Path]::GetTempPath()) ('pine-island-setup-' + [Guid]::NewGuid().ToString('N'))
  try {
    New-Item -ItemType Directory -Path $temp | Out-Null
    Write-Host "Downloading Pine Island $ReleaseVersion..."
    try { Invoke-WebRequest -Uri $url -OutFile "$temp\release.zip" -UseBasicParsing }
    catch { throw "Could not download $url - $($_.Exception.Message) Nothing was changed. Check your connection and that $page has v$ReleaseVersion, then try again." }
    try {
      Add-Type -AssemblyName System.IO.Compression.FileSystem
      [IO.Compression.ZipFile]::ExtractToDirectory("$temp\release.zip", "$temp\files")
    } catch { throw "Could not extract the download from $url - $($_.Exception.Message) Nothing was changed. Try again." }
    Get-ChildItem -LiteralPath "$temp\files" -Recurse -File | Unblock-File

    $line = '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (ConvertTo-Argument "$temp\files\setup.ps1")
    foreach ($k in $Arguments.Keys) {
      if ($Arguments[$k] -isnot [switch]) { $line += "-$k", (ConvertTo-Argument $Arguments[$k]) }
      elseif ($Arguments[$k]) { $line += "-$k" }
    }
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe"
    $start.Arguments = $line -join ' '
    $start.UseShellExecute = $false
    # The user's folder, for relative arguments. What Setup starts inherits it, so never the temp folder.
    $start.WorkingDirectory = (Get-Location -PSProvider FileSystem).ProviderPath
    # PowerShell 7's module path breaks Windows PowerShell, which sets its own when there is none.
    $start.EnvironmentVariables.Remove('PSModulePath')
    $process = [Diagnostics.Process]::Start($start)
    # Not a plain "& powershell.exe": with redirected output that also waits for YASB and the Island app.
    $process.WaitForExit()
    $global:LASTEXITCODE = $process.ExitCode
  } finally {
    # A virus scanner can hold a new file for a moment.
    for ($i = 0; $i -lt 20 -and (Test-Path -LiteralPath $temp); $i++) {
      if ($i) { Start-Sleep -Milliseconds 250 }
      Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $temp) { Write-Warning "Could not delete $temp. You can delete it yourself." }
  }
  if ($process.ExitCode -ne 0) { throw "Setup failed (exit code $($process.ExitCode)). The reason is printed above." }
}

if (-not $PSScriptRoot -or -not (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'bar\install.ps1') -PathType Leaf)) {
  Invoke-Release $PSBoundParameters
  return
}

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$Root = $PSScriptRoot
$Install = Join-Path $Root 'bar\install.ps1'
$Prerequisites = Join-Path $Root 'prerequisites.ps1'
$ApplyScript = Join-Path $Root 'windhawk\apply.ps1'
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
'setup.ps1', 'prerequisites.ps1', 'island.exe', 'VERSION', 'bar', 'windhawk' | ForEach-Object { Join-Path $Root $_ } |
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

$problems = New-Object System.Collections.Generic.List[string]
$skipped = New-Object System.Collections.Generic.List[string]

$machine = @{ Winget = $Winget; ModsKey = $ModsKey; FontFamily = $FontFamily; Yasbc = $Yasbc }
if ($UninstallKey) { $machine.UninstallKey = $UninstallKey }
if ($Windhawk) { $machine.Windhawk = $Windhawk }

# Runs prerequisites.ps1 in the one elevated child and returns what it reported, or $null when it did
# not start (UAC declined). The result file is data: it is only parsed as JSON and printed.
function Invoke-Elevated([hashtable]$Parameters, [switch]$Apply) {
  $resultFile = [IO.Path]::GetTempFileName()
  try {
    $line = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (ConvertTo-Argument $Prerequisites))
    $all = $machine.Clone()
    foreach ($k in $Parameters.Keys) { $all[$k] = $Parameters[$k] }
    $all.ResultFile = $resultFile
    foreach ($k in $all.Keys) { $line += "-$k", (ConvertTo-Argument $all[$k]) }
    if ($Apply) { $line += '-Apply' }
    if ($NonInteractive) { $line += '-NonInteractive' }
    $line = $line -join ' '
    Write-Host 'Asking for administrator rights...'
    try {
      if ($Elevator) { $process = & $Elevator -Arguments $line }
      else { $process = Start-Process -FilePath "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" -ArgumentList $line -Verb RunAs -PassThru }
      # Not -Wait: that also waits for Windhawk, which the child opens and leaves running.
      $process.WaitForExit()
    } catch {
      Write-Warning "The elevated step did not start: $($_.Exception.Message)"
      return $null
    }
    $report = @{ done = @(); skipped = @(); failed = @(); backup = $null; restored = $false; finished = $false }
    try {
      $json = [IO.File]::ReadAllText($resultFile) | ConvertFrom-Json
      foreach ($k in 'done', 'skipped', 'failed') { $report[$k] = @($json.$k | ForEach-Object { ([string]$_) -replace '[\x00-\x1f]', ' ' }) }
      if ($json.backup) { $report.backup = [string]$json.backup }
      $report.restored = $json.restored -eq $true
      $report.finished = $json.finished -eq $true
    } catch { }
    foreach ($t in $report.done) { Write-Host $t }
    foreach ($t in $report.skipped) { $skipped.Add($t) }
    foreach ($t in $report.failed) { $problems.Add($t) }
    if (-not $report.finished) { $problems.Add('The elevated step did not finish.') }
    if ($report.backup) {
      Write-Host "Your old Windhawk settings are backed up to $($report.backup)"
    }
    return $report
  } finally {
    Remove-Item -LiteralPath $resultFile -Force -ErrorAction SilentlyContinue
  }
}

# Programs installed a moment ago are on the registry's PATH, not on this process's.
function Update-Path {
  $have = @($env:PATH -split ';' | ForEach-Object { $_.TrimEnd('\') })
  foreach ($scope in 'Machine', 'User') {
    foreach ($dir in ([Environment]::GetEnvironmentVariable('Path', $scope) -split ';')) {
      if ($dir -and $have -notcontains $dir.TrimEnd('\')) { $env:PATH = "$env:PATH;$dir"; $have += $dir.TrimEnd('\') }
    }
  }
}

function Write-Summary {
  if ($skipped.Count -gt 0) {
    Write-Host ''
    Write-Host 'Skipped:'
    foreach ($t in $skipped) { Write-Host "  - $t" }
  }
  if ($problems.Count -gt 0) {
    Write-Host ''
    Write-Host 'Failed:'
    foreach ($t in $problems) { Write-Host "  - $t" }
    exit 1
  }
}

# YASB is per machine but winget's pins are per user, so this runs here, not in the child.
function Set-YasbPin([string]$WingetExe) {
  $common = '--id', 'AmN.yasb', '--exact', '--accept-source-agreements', '--disable-interactivity'
  $pins = & $WingetExe pin list @common | Out-String
  if ($pins -match 'AmN\.yasb') { return }
  & $WingetExe pin add @common --version 2.0.9 --source winget | Out-Host
  if ($LASTEXITCODE -eq 0) { Write-Host 'Pinned YASB at 2.0.9, so winget upgrade --all leaves it there.' }
  else { $problems.Add("Could not pin YASB (winget exit code $LASTEXITCODE): winget pin add AmN.yasb --version 2.0.9") }
}

$forward = @{ ConfigDir = $ConfigDir; IslandDir = $IslandDir }
if ($RunKey) { $forward.RunKey = $RunKey }
function Find-Yasbc {
  Get-Command $Yasbc -CommandType Application, ExternalScript -ErrorAction SilentlyContinue | Select-Object -First 1
}
$barBefore = Get-Fingerprint 'config.yaml', 'styles.css'

if ($Uninstall) {
  & $Install @forward -Uninstall -RestoreConfig
  $yasbcCommand = Find-Yasbc
  if ($yasbcCommand -and (Test-YasbRunning) -and (Get-Fingerprint 'config.yaml', 'styles.css') -ne $barBefore) {
    Invoke-Yasbc $yasbcCommand 'reload'
  }
  if (-not $SkipTaskbar) {
    # apply.ps1 backs up only the mods it changes, so each mod's oldest export holds its settings from
    # before Pine Island. Backups an earlier -Uninstall already restored are passed over.
    $marker = Join-Path $IslandDir 'windhawk-restored.txt'
    $after = if (Test-Path -LiteralPath $marker) { [IO.File]::ReadAllText($marker).Trim() } else { '' }
    $backups = @(Get-ChildItem -LiteralPath $IslandDir -Directory -Filter 'windhawk-backup-*' -ErrorAction SilentlyContinue |
        Where-Object { [string]::CompareOrdinal($_.Name, $after) -gt 0 -and (Test-Path -Path (Join-Path ([WildcardPattern]::Escape($_.FullName)) '*.reg')) } |
        Sort-Object Name)
    if ($backups.Count -eq 0) { Write-Host 'No Windhawk settings to restore.' }
    elseif (-not (Test-Path -LiteralPath $ModsKey)) { Write-Host 'Windhawk has no mods; no settings to restore.' }
    else {
      $report = Invoke-Elevated @{ Restore = ($backups.FullName -join '|') }
      if ($report -and $report.restored) { [IO.File]::WriteAllText($marker, $backups[-1].Name) }
      else { $skipped.Add('Windhawk settings were not restored. Run setup.ps1 -Uninstall again and accept the administrator prompt.') }
      if (-not $report) { $problems.Add('Administrator rights were not given.') }
    }
  }
  Write-Host ''
  Write-Host 'YASB still starts at sign-in. To stop that: yasbc disable-autostart'
  Write-Host 'The Prerequisites stay installed. To remove them:'
  Write-Host '  winget pin remove AmN.yasb'
  Write-Host '  winget uninstall AmN.yasb'
  Write-Host '  winget uninstall RamenSoftware.Windhawk'
  Write-Host '  winget uninstall DEVCOM.JetBrainsMonoNerdFont'
  Write-Summary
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

# ---------------------------------------------------------------- Prerequisites and Taskbar
$have = & $Prerequisites -Detect @machine
$skipBar = $have.Yasb.State -eq 'incompatible'
if ($skipBar) {
  $skipped.Add("The Bar and the Island app: YASB $($have.Yasb.Version) is installed, and Pine Island's Bar needs 2.0.9. " +
    'YASB 3 cannot read its config. Nothing of YASB was changed.')
} elseif ($have.Yasb.State -in 'older', 'newer', 'unknown') {
  Write-Warning ("YASB $($have.Yasb.Version) is installed; Pine Island is made for 2.0.9 and leaves yours as it is. " +
    'If the Bar looks wrong, install 2.0.9.')
}

$wanted = @()
if (-not $SkipPrerequisites) {
  if ($have.Yasb.State -eq 'missing') { $wanted += 'yasb' }
  if (-not $have.Windhawk) { $wanted += 'windhawk' }
  if (-not $have.Font) { $wanted += 'font' }
  if ($wanted.Count -gt 0 -and -not $have.Winget) {
    $problems.Add("winget is missing, so these were not installed: $($wanted -join ', '). Install App Installer (https://aka.ms/getwinget) and run setup.ps1 again.")
    $wanted = @()
  }
}

$applyTaskbar = $false
if (-not $SkipTaskbar) {
  if (-not $have.Windhawk -and $wanted -notcontains 'windhawk') { $skipped.Add('Taskbar: Windhawk is not installed.') }
  else {
    $global:LASTEXITCODE = 0
    $missingMods = @(& $ApplyScript -Check -ModsKey $ModsKey)
    switch ($LASTEXITCODE) {
      0 { Write-Host 'Taskbar settings already applied.' }
      3 { $applyTaskbar = $true }
      4 {
        # Only a person can install a mod, so with nobody to ask there is nothing to elevate for.
        if ($NonInteractive) { $skipped.Add("Taskbar: these Windhawk mods are not installed: $($missingMods -join ', ').") }
        else { $applyTaskbar = $true }
      }
      default { $problems.Add('Taskbar: could not read the Windhawk settings.') }
    }
  }
}

if ($wanted.Count -gt 0 -or $applyTaskbar) {
  $child = @{}
  if ($wanted.Count -gt 0) { $child.Install = $wanted -join ',' }
  if ($applyTaskbar) {
    # Passed in: the child may run as another account, whose LOCALAPPDATA is not where Uninstall looks.
    $child.BackupDir = Join-Path $IslandDir ('windhawk-backup-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
  }
  $report = Invoke-Elevated $child -Apply:$applyTaskbar
  if (-not $report) {
    $what = @($wanted); if ($applyTaskbar) { $what += 'the Taskbar settings' }
    $problems.Add("Administrator rights were not given, so these were skipped: $($what -join ', ').")
  }
}
Update-Path

if (-not $SkipPrerequisites) {
  $now = (& $Prerequisites -Detect @machine).Yasb.State
  if ($now -eq 'target') {
    if ($have.Winget) { Set-YasbPin $have.Winget }
    else { Write-Warning 'winget is missing, so YASB is not pinned: a later upgrade could break the Bar.' }
  }
}

if ($skipBar) { Write-Summary; return }

$forward.LinkType = $LinkType
$forward.Version = $version
if ($IslandExe) { $forward.IslandExe = $IslandExe }
if ($NoStart) { $forward.NoStart = $true }
if (-not $NonInteractive) { $forward.Prompt = $true }

$envBefore = Get-Fingerprint '.env'
& $Install @forward

# The config and .env are in place, so a first start of YASB shows no setup wizard.
$yasbcCommand = Find-Yasbc
if (-not $yasbcCommand) {
  Write-Warning 'yasbc is not on PATH, so the Bar was not started. Install YASB 2.0.9 and run setup.ps1 again.'
  Write-Summary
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
Write-Summary
