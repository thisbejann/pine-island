<#
.SYNOPSIS
  Installs the Pine Island Bar (YASB config + stylesheet) into the YASB config folder.

.DESCRIPTION
  1. Backs up the existing config folder to a sibling "<name>.backup-<timestamp>" folder
     (only when something in it is not already ours; never overwritten, never emptied).
  2. Writes <ConfigDir>\.env with YASB_WEATHER_API_KEY, YASB_WEATHER_LOCATION (the city) and
     PINE_ISLAND_NAME (the name chip), taken from the old config (or from an earlier backup; the
     city only from a backup of a Pine Island config, the one that was in use). A non-empty value
     already in .env is kept. A value that cannot be found is not guessed: the
     script warns and names the variable to set. No value is ever printed.
  3. Links <ConfigDir>\config.yaml and styles.css to the files in this repo
     (symlink; falls back to a hard link when symlinks need elevation).
     With -LinkType Copy (what setup.ps1 uses outside a checkout) it copies them instead and records
     the version and a hash of each copy in <IslandDir>\installed.json. On a later run a copy that
     still matches its hash is replaced quietly; an edited one is backed up first. A link is always
     replaced by a real file, never written through.

  4. Builds (or locates) the release Island app, copies it to %LOCALAPPDATA%\pine-island\island.exe
     (so a rebuild or a removed checkout never leaves the app without its file), registers that
     path in the per-user Run key so it starts at sign-in, and starts it now if it is not running.
     No binary is ever committed.

  Safe to re-run: links that already point at this repo (or copies that are already current) are left
  alone and no new backup is made; the Run entry is rewritten only when it differs (a stale path is
  replaced).

.PARAMETER ConfigDir
  YASB config folder. Default: %YASB_CONFIG_HOME%, else %USERPROFILE%\.config\yasb.

.PARAMETER LinkType
  Auto (symlink, then hard link), Symlink, HardLink, or Copy.

.PARAMETER IslandExe
  The Island app to install. Default: build target\release\island.exe with cargo (when cargo is on
  PATH), else use the one already built.

.PARAMETER IslandDir
  Where the Island app is installed, and where installed.json lives. Default:
  %LOCALAPPDATA%\pine-island.

.PARAMETER RunKey
  Registry key holding the start-at-sign-in entry. Default: the per-user Run key. Tests point it at a
  throw-away key.

.PARAMETER SkipIsland
  Install only the Bar (config, stylesheet, .env); leave the Island app and the Run key alone.

.PARAMETER NoStart
  Register the Island app but do not start it now.

.PARAMETER Uninstall
  Remove the Run entry, stop the installed Island app and delete it. The Bar's files are not touched
  unless -RestoreConfig is also given.

.PARAMETER RestoreConfig
  With -Uninstall: put back the Bar config that was there before Pine Island (from its backup), or
  remove config.yaml and styles.css when there was none, then delete installed.json. An edited Bar
  file is backed up first. .env is kept.

.PARAMETER Prompt
  Ask for the name, city and weather key that could not be found (each can be skipped). The key is
  not echoed.

.PARAMETER Version
  The version recorded in installed.json (copy mode).
#>
[CmdletBinding()]
param(
  [string]$ConfigDir,
  [ValidateSet('Auto', 'Symlink', 'HardLink', 'Copy')][string]$LinkType = 'Auto',
  [string]$IslandExe,
  [string]$IslandDir,
  [string]$RunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run',
  [switch]$SkipIsland,
  [switch]$NoStart,
  [switch]$Uninstall,
  [switch]$RestoreConfig,
  [switch]$Prompt,
  [string]$Version = 'unknown'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$Weather = 'yasb.weather.WeatherWidget'
# The personal values config.yaml reads from .env: where each one sat in an older config.
# Pattern cuts the value out of a longer option; Quote writes it so that dotenv reads it literally.
# OursOnly: a backup counts only when it is a Pine Island config (it has the name chip's dot), because
# another config's value may differ from what the Bar has been showing.
$Dot = '<span class=[''"]dot[''"]>'
$Personal = @(
  @{ Env = 'YASB_WEATHER_API_KEY'; What = 'weather API key'; Widget = $Weather; Option = 'api_key'; Pattern = $null; Quote = $false; OursOnly = $false }
  @{ Env = 'YASB_WEATHER_LOCATION'; What = 'weather city'; Widget = $Weather; Option = 'location'; Pattern = $null; Quote = $true; OursOnly = $true }
  # Only a label shaped like Pine Island's name chip (the dot, then the name) is known to hold a name.
  @{ Env = 'PINE_ISLAND_NAME'; What = 'name for the name chip'; Widget = 'yasb.power_menu.PowerMenuWidget'; Option = 'label'
     Pattern = "^\s*$Dot[^<]*</span>(?<v>[^<]*)$"; Quote = $true; OursOnly = $false }
)
$Files = @('config.yaml', 'styles.css')
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)

if (-not $ConfigDir) {
  if ($env:YASB_CONFIG_HOME) { $ConfigDir = $env:YASB_CONFIG_HOME }
  else { $ConfigDir = Join-Path $env:USERPROFILE '.config\yasb' }
}
# Resolve against PowerShell's location (not the process folder), and expand ~.
$ConfigDir = [IO.Path]::GetFullPath($PSCmdlet.GetUnresolvedProviderPathFromPSPath($ConfigDir)).TrimEnd('\')
$SourceDir = [IO.Path]::GetFullPath($PSScriptRoot)

$RunValue = 'PineIsland'
if (-not $IslandDir) { $IslandDir = Join-Path $env:LOCALAPPDATA 'pine-island' }
$IslandDir = [IO.Path]::GetFullPath($PSCmdlet.GetUnresolvedProviderPathFromPSPath($IslandDir)).TrimEnd('\')
$InstalledExe = Join-Path $IslandDir 'island.exe'
$StateFile = Join-Path $IslandDir 'installed.json'
$envFile = Join-Path $ConfigDir '.env'
$parent = Split-Path $ConfigDir
$leaf = Split-Path $ConfigDir -Leaf

# Island app processes running from $InstalledExe (a copy running from elsewhere is not ours to stop).
function Get-IslandProcess {
  @(Get-Process -Name island -ErrorAction SilentlyContinue | Where-Object {
      try { Same-Path $_.Path $InstalledExe } catch { $false }
    })
}

function Same-Path([string]$a, [string]$b) {
  [string]::Equals([IO.Path]::GetFullPath($a).TrimEnd('\'), [IO.Path]::GetFullPath($b).TrimEnd('\'), 'OrdinalIgnoreCase')
}

# True when anything sits at $Path, a dangling symlink included (Test-Path says no to those).
function Test-Entry([string]$Path) {
  try { [void][IO.File]::GetAttributes($Path); return $true } catch { return $false }
}

# False for a missing file and for a dangling symlink: its target is gone, so there is nothing to read or back up.
# (PS 5.1 Test-Path calls a dangling symlink present, and reading it then throws.)
function Test-HasContent([string]$Path) {
  if (-not (Test-Entry $Path)) { return $false }
  try { ([IO.File]::Open($Path, 'Open', 'Read', 'ReadWrite')).Dispose(); return $true }
  catch {
    $e = $_.Exception; while ($e.InnerException) { $e = $e.InnerException }
    # Any other failure (locked, denied) means real content: count it, so it is backed up or the run stops.
    return -not ($e -is [IO.FileNotFoundException] -or $e -is [IO.DirectoryNotFoundException])
  }
}

# True when $Path already is a link (symlink or hard link) to $Source.
function Test-LinkedTo([string]$Path, [string]$Source) {
  if (-not (Test-Path -LiteralPath $Path)) { return $false }
  $item = Get-Item -LiteralPath $Path -Force
  if ($item.PSIsContainer) { return $false }
  if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
    foreach ($t in @($item.Target)) {
      if ($t) {
        $abs = if ([IO.Path]::IsPathRooted($t)) { $t } else { Join-Path (Split-Path $Path) $t }
        if (Same-Path $abs $Source) { return $true }
      }
    }
    return $false
  }
  # Hard link: ask the file system for every name of the same file.
  $drive = [IO.Path]::GetPathRoot($Path)
  $names = & fsutil hardlink list $Path 2>$null
  if ($LASTEXITCODE -ne 0) { return $false }
  foreach ($n in @($names)) {
    if ($n -and (Same-Path ($drive.TrimEnd('\') + $n.Trim()) $Source)) { return $true }
  }
  return $false
}

# A YAML value written on one line, decoded. $null for anything this cannot read for certain.
function Get-Scalar([string]$text) {
  $t = $text.Trim()
  $m = [regex]::Match($t, '^"(?<v>(?:\\.|[^"\\])*)"\s*(?:#.*)?$')
  if ($m.Success) {
    $v = $m.Groups['v'].Value
    $escape = '\\(?:u(?<h>[0-9A-Fa-f]{4})|(?<c>[\\"/]))'
    if ([regex]::Replace($v, $escape, '').Contains('\')) { return $null }
    return [regex]::Replace($v, $escape, {
        param($e)
        if ($e.Groups['h'].Success) { [string][char][Convert]::ToInt32($e.Groups['h'].Value, 16) } else { $e.Groups['c'].Value }
      })
  }
  $m = [regex]::Match($t, "^'(?<v>(?:''|[^'])*)'\s*(?:#.*)?$")
  if ($m.Success) { return $m.Groups['v'].Value.Replace("''", "'") }
  $t = ($t -replace '(^|\s+)#.*$', '')
  # An unclosed quote, a block or flow value, an anchor, alias, tag or null.
  if ($t -match '^["''|>&*!{\[%@`]' -or $t -match '^(~|null)$') { return $null }
  return $t
}

# The literal value of one option of one widget type in a YASB config, or $null. Never logs the value.
# Other widgets (AI chat, ...) have the same option names: only one whose nearest preceding type: is $Widget counts.
function Get-ConfigValue([string]$ConfigFile, $Item) {
  if (-not (Test-HasContent $ConfigFile)) { return $null }
  $type = ''
  foreach ($line in [IO.File]::ReadAllLines($ConfigFile)) {
    $t = [regex]::Match($line, '^\s*type:\s*(?<v>.*)$')
    if ($t.Success) { $type = Get-Scalar $t.Groups['v'].Value; continue }
    $m = [regex]::Match($line, "^\s*$($Item.Option):\s*(?<v>.*)$")
    if (-not $m.Success -or $type -ne $Item.Widget) { continue }
    $v = Get-Scalar $m.Groups['v'].Value
    if ($v -and $Item.Pattern) {
      $p = [regex]::Match($v, $Item.Pattern)
      # Another widget of the same type (a plain power button) may come first: keep looking.
      if (-not $p.Success) { continue }
      $v = $p.Groups['v'].Value
    }
    if (-not $v) { return $null }
    $v = $v.Trim()
    # Placeholders and YASB's "unset" defaults are not values; ${...} would be expanded by dotenv, and
    # a trailing backslash would escape the closing quote.
    if (-not $v -or $v -eq '0' -or $v -eq 'env' -or $v -match '\$env:|\$\{|[\x00-\x1f]|\\$') { return $null }
    return $v
  }
  return $null
}

# The value of a variable in .env (quotes stripped, not unescaped), or $null when unset or empty.
# Read as dotenv does: comments after whitespace or a closing quote are not the value; the last assignment wins.
function Get-EnvValue([string]$EnvFile, [string]$Name) {
  if (-not (Test-Path -LiteralPath $EnvFile -PathType Leaf)) { return $null }
  $value = $null
  foreach ($line in [IO.File]::ReadAllLines($EnvFile)) {
    $m = [regex]::Match($line, "^\s*(?:export\s+)?$Name\s*=(?<v>.*)$")
    if ($m.Success) {
      $v = $m.Groups['v'].Value
      $q = [regex]::Match($v, '^\s*(?:"(?<v>(?:\\.|[^"\\])*)"|''(?<v>(?:\\.|[^''\\])*)'')')
      $value = if ($q.Success) { $q.Groups['v'].Value.Trim() } else { ($v -replace '\s+#.*$', '').Trim() }
    }
  }
  if ($value) { return $value }
  return $null
}

function New-BackupPath([string]$Dir) {
  $base = "$Dir.backup-" + (Get-Date -Format 'yyyyMMdd-HHmmss')
  $p = $base; $i = 2
  while (Test-Path -LiteralPath $p) { $p = "$base-$i"; $i++ }
  return $p
}

# $Text is what goes after "NAME=", already quoted if it needs to be.
function Set-EnvLine([string]$EnvFile, [string]$Name, [string]$Text) {
  $lines = New-Object System.Collections.Generic.List[string]
  $done = $false
  if (Test-Path -LiteralPath $EnvFile -PathType Leaf) {
    foreach ($line in [IO.File]::ReadAllLines($EnvFile)) {
      if ($line -match "^\s*(?:export\s+)?$Name\s*=") {
        if (-not $done) { $lines.Add("$Name=$Text"); $done = $true }
      } else { $lines.Add($line) }
    }
  }
  if (-not $done) { $lines.Add("$Name=$Text") }
  if (Test-Path -LiteralPath $EnvFile) { (Get-Item -LiteralPath $EnvFile -Force).IsReadOnly = $false }
  # No BOM: a BOM would hide the first variable name from dotenv.
  [IO.File]::WriteAllText($EnvFile, (($lines -join "`r`n") + "`r`n"), $Utf8NoBom)
}

function New-FileLink([string]$Path, [string]$Source, [string]$Mode) {
  if ($Mode -ne 'HardLink') {
    try {
      New-Item -ItemType SymbolicLink -Path $Path -Target $Source | Out-Null
      return 'symlink'
    } catch {
      if ($Mode -eq 'Symlink') { throw "Cannot create a symlink (enable Developer Mode or run elevated): $($_.Exception.Message)" }
    }
  }
  if ([IO.Path]::GetPathRoot($Path) -ne [IO.Path]::GetPathRoot($Source)) {
    throw "Cannot create a symlink (enable Developer Mode or run elevated), and a hard link needs the repo and the config on the same drive."
  }
  New-Item -ItemType HardLink -Path $Path -Target $Source | Out-Null
  return 'hardlink'
}

# True when $Path is a symlink or one of several hard links: writing to it would change another file.
function Test-IsLink([string]$Path) {
  if (-not (Test-Entry $Path)) { return $false }
  if ([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::ReparsePoint) { return $true }
  $names = @(& fsutil hardlink list $Path 2>$null | Where-Object { $_.Trim() })
  return ($LASTEXITCODE -eq 0 -and $names.Count -gt 1)
}

function Test-SameBytes([string]$a, [string]$b) {
  try { return [Convert]::ToBase64String([IO.File]::ReadAllBytes($a)) -eq [Convert]::ToBase64String([IO.File]::ReadAllBytes($b)) }
  catch { return $false }
}

function Get-Sha256([string]$Path) { (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash }

# installed.json as a hashtable @{ files; hasPrevious; previousBackup }. A missing or damaged file
# records nothing, so every differing file counts as edited.
function Get-State {
  $state = @{ files = @{}; hasPrevious = $false; previousBackup = $null }
  try {
    $j = [IO.File]::ReadAllText($StateFile) | ConvertFrom-Json
    if ($j.PSObject.Properties['files'] -and $j.files) {
      foreach ($p in $j.files.PSObject.Properties) { $state.files[$p.Name] = [string]$p.Value }
    }
    if ($j.PSObject.Properties['previousBackup']) {
      $state.hasPrevious = $true
      if ($j.previousBackup) { $state.previousBackup = [string]$j.previousBackup }
    }
  } catch { }
  return $state
}

# True when $Path still holds the bytes Setup copied there.
function Test-AsRecorded($State, [string]$Name, [string]$Path) {
  return ($State.files.ContainsKey($Name) -and (Test-HasContent $Path) -and (Get-Sha256 $Path) -eq $State.files[$Name])
}

function Test-PineConfig([string]$ConfigFile) {
  # The name chip's dot, or the header line, which also covers versions from before the dot.
  return ((Test-HasContent $ConfigFile) -and [IO.File]::ReadAllText($ConfigFile) -match "$Dot|(?m)^# Pine Island: the Bar")
}

# The newest backup that holds a config of the user's own, not one of Pine Island's.
function Find-OwnBackup {
  $pattern = '^' + [regex]::Escape($leaf) + '\.backup-\d{8}-\d{6}(-\d+)?$'
  $all = @(Get-ChildItem -LiteralPath $parent -Directory -Force -ErrorAction SilentlyContinue |
      Where-Object { $_.Name -match $pattern } | Sort-Object Name -Descending)
  foreach ($d in $all) {
    if (-not (Test-PineConfig (Join-Path $d.FullName 'config.yaml'))) { return $d.FullName }
  }
  return $null
}

# Copies the whole config folder to a new backup folder, checks the copies of $Names, returns its path.
function New-ConfigBackup([string[]]$Names) {
  $backup = New-BackupPath $ConfigDir
  New-Item -ItemType Directory -Path $backup | Out-Null
  # Item by item: Copy-Item follows a dangling symlink and fails; it has nothing to back up, so skip it.
  foreach ($i in @(Get-ChildItem -LiteralPath $ConfigDir -Force)) {
    if (-not $i.PSIsContainer -and -not (Test-HasContent $i.FullName)) { continue }
    Copy-Item -LiteralPath $i.FullName -Destination (Join-Path $backup $i.Name) -Recurse -Force
  }
  foreach ($f in $Names) {
    $orig = Join-Path $ConfigDir $f
    if (Test-HasContent $orig) {
      $copy = Join-Path $backup $f
      # Copy-Item keeps a symlink as a link; the backup must hold the real bytes.
      $ci = Get-Item -LiteralPath $copy -Force
      if ($ci.Attributes -band [IO.FileAttributes]::ReparsePoint) { Remove-Item -LiteralPath $copy -Force }
      elseif ($ci.IsReadOnly) { $ci.IsReadOnly = $false }
      [IO.File]::WriteAllBytes($copy, [IO.File]::ReadAllBytes($orig))
    }
  }
  # Verify before touching the original.
  foreach ($f in $Names) {
    $orig = Join-Path $ConfigDir $f
    if ((Test-HasContent $orig) -and -not (Test-SameBytes $orig (Join-Path $backup $f))) {
      throw "Backup of $f does not match the original; nothing was changed."
    }
  }
  return $backup
}

# Replaces $Path with whatever $Make creates there. The old entry is moved aside first and put back if
# $Make fails, so the folder is never left without a config; a link is moved, never written through.
function Set-ConfigFile([string]$Path, [scriptblock]$Make) {
  $aside = $null
  if (Test-Entry $Path) {
    # [IO.File] calls act on a symlink itself, so a dangling one (repo moved) is moved aside too.
    $attr = [IO.File]::GetAttributes($Path)
    if ($attr -band [IO.FileAttributes]::ReadOnly) { [IO.File]::SetAttributes($Path, $attr -bxor [IO.FileAttributes]::ReadOnly) }
    $aside = "$Path.pine-old"
    if (Test-Entry $aside) { [IO.File]::SetAttributes($aside, [IO.FileAttributes]::Normal); [IO.File]::Delete($aside) }
    [IO.File]::Move($Path, $aside)
  }
  # finally, not catch: it also runs on Ctrl+C.
  $done = $false
  try { & $Make; $done = $true }
  finally {
    if ($aside -and $done) { [IO.File]::Delete($aside) }
    elseif ($aside) {
      if (Test-Entry $Path) { [IO.File]::Delete($Path) }
      [IO.File]::Move($aside, $Path)
    }
  }
}

# A value the user types for one of $Personal, or $null to leave it unset. Never echoed back.
function Read-Personal($Item) {
  $secret = $Item.Env -eq 'YASB_WEATHER_API_KEY'
  $question = "$($Item.What) (Enter to skip)"
  $default = $null
  if ($Item.Env -eq 'PINE_ISLAND_NAME') {
    $default = $env:USERNAME
    $question = "$($Item.What) (Enter for '$default', - to skip)"
  }
  $question = $question.Substring(0, 1).ToUpper() + $question.Substring(1)
  try {
    if ([Console]::IsInputRedirected) {
      # Read-Host echoes piped input, and -AsSecureString hangs on it.
      Write-Host "${question}:"
      $v = [Console]::In.ReadLine()
    } elseif ($secret) {
      $secure = Read-Host $question -AsSecureString
      $ptr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secure)
      try { $v = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($ptr) }
      finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($ptr) }
    } else {
      $v = Read-Host $question
    }
  } catch { return $null }
  if ($null -eq $v) { return $null }
  $v = ($v -replace '[\x00-\x1f]', '').Trim()
  if ($default) {
    if ($v -eq '-') { return $null }
    if (-not $v) { $v = $default }
  }
  # dotenv expands ${...} even inside quotes, and there is no way to escape it.
  if ($v.Contains('${')) { Write-Warning "The $($Item.What) cannot contain '`${'; skipped."; return $null }
  if (-not $v) { return $null }
  return $v
}

# Single quotes: dotenv then keeps spaces, commas and # as written, and only \\ and \' are escapes.
function ConvertTo-EnvQuoted([string]$v) { "'" + $v.Replace('\', '\\').Replace("'", "\'") + "'" }

function Restore-Config {
  $state = Get-State
  $config = Join-Path $ConfigDir 'config.yaml'
  $ours = (Test-Path -LiteralPath $StateFile) -or (Test-PineConfig $config) -or
    (Test-LinkedTo $config (Join-Path $SourceDir 'config.yaml'))
  if (-not $ours) { Write-Host "The Bar config in $ConfigDir is not Pine Island's; left as it is."; return }
  New-Item -ItemType Directory -Path $ConfigDir -Force | Out-Null

  $from = $state.previousBackup
  # A recorded null means there was nothing before; no record, or a backup since deleted, means search.
  if (-not $state.hasPrevious -or ($from -and -not (Test-Path -LiteralPath $from))) { $from = Find-OwnBackup }

  $edited = @()
  foreach ($f in $Files) {
    $cur = Join-Path $ConfigDir $f
    $src = Join-Path $SourceDir $f
    if ((Test-HasContent $cur) -and -not (Test-LinkedTo $cur $src) -and -not (Test-SameBytes $cur $src) -and
      -not (Test-AsRecorded $state $f $cur)) { $edited += $f }
  }
  if ($edited.Count -gt 0) {
    $backup = New-ConfigBackup $Files
    Write-Host "You had edited $($edited -join ', '); backed up to $backup"
  }

  foreach ($f in $Files) {
    $dst = Join-Path $ConfigDir $f
    $old = if ($from) { Join-Path $from $f } else { $null }
    if ($old -and (Test-HasContent $old)) {
      Set-ConfigFile $dst { [IO.File]::WriteAllBytes($dst, [IO.File]::ReadAllBytes($old)) }
    } else {
      # Deleting a link removes only this name, never the file it points at.
      Set-ConfigFile $dst { }
    }
  }
  if ($from -and -not (Test-Path -LiteralPath $envFile) -and (Test-Path -LiteralPath (Join-Path $from '.env'))) {
    Copy-Item -LiteralPath (Join-Path $from '.env') -Destination $envFile
  }
  if ($from) { Write-Host "Restored the Bar config from $from" }
  else { Write-Host "No earlier config to restore; removed $($Files -join ' and ') from $ConfigDir." }
  if (Test-Path -LiteralPath $StateFile) { Remove-Item -LiteralPath $StateFile -Force }
}

if ($Uninstall) {
  if (Test-Path -LiteralPath $RunKey) {
    if ($null -ne (Get-ItemProperty -LiteralPath $RunKey -Name $RunValue -ErrorAction SilentlyContinue)) {
      Remove-ItemProperty -LiteralPath $RunKey -Name $RunValue
      Write-Host "Removed $RunValue from $RunKey."
    }
  }
  Get-IslandProcess | Stop-Process -Force
  if (Test-Path -LiteralPath $InstalledExe) {
    # The process may need a moment to let go of its file.
    for ($i = 0; $i -lt 20; $i++) {
      try { Remove-Item -LiteralPath $InstalledExe -Force -ErrorAction Stop; break } catch { Start-Sleep -Milliseconds 100 }
    }
  }
  Write-Host 'Island app uninstalled.'
  if ($RestoreConfig) { Restore-Config }
  return
}

foreach ($f in $Files) {
  if (-not (Test-Path -LiteralPath (Join-Path $SourceDir $f) -PathType Leaf)) {
    throw "Missing $f next to the install script ($SourceDir)."
  }
}
if ($ConfigDir -eq $SourceDir) { throw 'ConfigDir must not be the repo folder itself.' }

# ---------------------------------------------------------------- plan
$created = -not (Test-Path -LiteralPath $ConfigDir)
if ($created) { New-Item -ItemType Directory -Path $ConfigDir -Force | Out-Null }
if (-not (Get-Item -LiteralPath $ConfigDir -Force).PSIsContainer) { throw "$ConfigDir is not a folder." }

$copy = $LinkType -eq 'Copy'
$state = Get-State
$config = Join-Path $ConfigDir 'config.yaml'
# A dangling link is what a moved or deleted checkout leaves behind.
$wasPine = (Test-PineConfig $config) -or ((Test-Entry $config) -and -not (Test-HasContent $config))
$todo = @()
foreach ($f in $Files) {
  $dst = Join-Path $ConfigDir $f
  $src = Join-Path $SourceDir $f
  if ($copy) { $current = -not (Test-IsLink $dst) -and (Test-SameBytes $dst $src) }
  else { $current = Test-LinkedTo $dst $src }
  if (-not $current) { $todo += $f }
}

# ---------------------------------------------------------------- personal values (read before anything is touched)
# The current config first, then the backups, newest first.
$oldConfigs = @(Join-Path $ConfigDir 'config.yaml') + @(
  Get-ChildItem -LiteralPath $parent -Directory -Filter "$leaf.backup-*" -Force -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | ForEach-Object { Join-Path $_.FullName 'config.yaml' })
$found = @{}
foreach ($item in $Personal) {
  if (Get-EnvValue $envFile $item.Env) { continue }
  foreach ($old in $oldConfigs) {
    if ($item.OursOnly -and $old -ne $oldConfigs[0] -and
      -not ((Test-HasContent $old) -and [IO.File]::ReadAllText($old) -match $Dot)) { continue }
    $v = Get-ConfigValue $old $item
    if ($v) { $found[$item.Env] = @{ Value = $v; From = $old }; break }
  }
}

# ---------------------------------------------------------------- backup
$backup = $null
$hasUserContent = $false
# A file that is byte-for-byte the repo's own (a hard link that git or an editor broke), or a copy
# nobody changed since Setup made it, holds nothing to lose.
foreach ($f in $todo) {
  $cur = Join-Path $ConfigDir $f
  if ((Test-HasContent $cur) -and -not (Test-SameBytes $cur (Join-Path $SourceDir $f)) -and
    -not ($copy -and (Test-AsRecorded $state $f $cur))) { $hasUserContent = $true }
}
if ($hasUserContent) {
  $backup = New-ConfigBackup $todo
  Write-Host "Backed up the old config to $backup"
}

# ---------------------------------------------------------------- .env
foreach ($item in $Personal) {
  $name = $item.Env
  if ($found.ContainsKey($name)) {
    $text = $found[$name].Value
    if ($item.Quote) { $text = ConvertTo-EnvQuoted $text }
    Set-EnvLine $envFile $name $text
    Write-Host "Wrote $name to $envFile (from $($found[$name].From))"
  } elseif (-not (Get-EnvValue $envFile $name)) {
    $typed = if ($Prompt) { Read-Personal $item } else { $null }
    if ($typed) {
      Set-EnvLine $envFile $name (ConvertTo-EnvQuoted $typed)
      Write-Host "Wrote $name to $envFile"
      continue
    }
    if ($name -eq 'YASB_WEATHER_API_KEY' -and -not (Test-Path -LiteralPath $envFile)) { Set-EnvLine $envFile $name '' }
    Write-Warning "No $($item.What) found. Put it in $envFile as $name=..., then quit and start YASB."
  }
}
if ($found.Count -gt 0) { Write-Host 'YASB reads .env only when it starts: quit and start YASB if it is running.' }

# ---------------------------------------------------------------- links
$used = @()
foreach ($f in $todo) {
  $dst = Join-Path $ConfigDir $f
  $src = Join-Path $SourceDir $f
  if ($copy) { Set-ConfigFile $dst { [IO.File]::WriteAllBytes($dst, [IO.File]::ReadAllBytes($src)) } }
  else { Set-ConfigFile $dst { $script:used += New-FileLink $dst $src $LinkType } }
}
if ($todo.Count -eq 0) { Write-Host 'Already installed; nothing to do.' }
elseif ($copy) { Write-Host ("Copied {0}." -f ($todo -join ', ')) }
else { Write-Host ("Linked {0} ({1})." -f ($todo -join ', '), (($used | Select-Object -Unique) -join ', ')) }
if ($used -contains 'hardlink') {
  Write-Warning 'Hard links break when git replaces a file (checkout, pull). Re-run this script to heal them, or enable Developer Mode for symlinks.'
}

if ($copy) {
  # What Uninstall puts back: the latest backup of a config that was the user's own.
  $previous = if ($state.hasPrevious) { $state.previousBackup } elseif ($wasPine) { Find-OwnBackup } else { $null }
  if ($backup -and -not (Test-PineConfig (Join-Path $backup 'config.yaml'))) { $previous = $backup }
  $hashes = [ordered]@{}
  foreach ($f in $Files) { $hashes[$f] = Get-Sha256 (Join-Path $SourceDir $f) }
  $json = [ordered]@{ version = $Version; files = $hashes; previousBackup = $previous } | ConvertTo-Json
  New-Item -ItemType Directory -Path $IslandDir -Force | Out-Null
  [IO.File]::WriteAllText("$StateFile.new", $json, $Utf8NoBom)
  Move-Item -LiteralPath "$StateFile.new" -Destination $StateFile -Force
}

# ---------------------------------------------------------------- Island app + Run key
if ($SkipIsland) { return }

$RepoRoot = Split-Path $SourceDir
if ($IslandExe) {
  $built = [IO.Path]::GetFullPath($PSCmdlet.GetUnresolvedProviderPathFromPSPath($IslandExe))
} else {
  $built = Join-Path $RepoRoot 'target\release\island.exe'
  if (Get-Command cargo -ErrorAction SilentlyContinue) {
    Write-Host 'Building the Island app (cargo build --release -p island)...'
    Push-Location $RepoRoot
    try { & cargo build --release -p island; $built_ok = ($LASTEXITCODE -eq 0) } finally { Pop-Location }
    if (-not $built_ok) {
      if (Test-Path -LiteralPath $built) { Write-Warning 'The build failed; installing the Island app that was built before.' }
      else { throw 'Building the Island app failed.' }
    }
  }
}
if (-not (Test-Path -LiteralPath $built -PathType Leaf)) {
  throw "No Island app at $built. Install the Rust toolchain and re-run, or pass -IslandExe."
}

New-Item -ItemType Directory -Path $IslandDir -Force | Out-Null
$same = (Test-Path -LiteralPath $InstalledExe) -and ((Get-FileHash -LiteralPath $built).Hash -eq (Get-FileHash -LiteralPath $InstalledExe).Hash)
$wasRunning = @(Get-IslandProcess).Count -gt 0
if (-not $same) {
  Get-IslandProcess | Stop-Process -Force
  # Copy to a side name first: a failed copy never leaves a half-written app under the real name.
  $tmp = "$InstalledExe.new"
  for ($i = 0; ; $i++) {
    try { Copy-Item -LiteralPath $built -Destination $tmp -Force -ErrorAction Stop; Move-Item -LiteralPath $tmp -Destination $InstalledExe -Force -ErrorAction Stop; break }
    catch { if ($i -ge 20) { throw }; Start-Sleep -Milliseconds 100 }
  }
  Write-Host "Installed the Island app to $InstalledExe"
}

$want = '"' + $InstalledExe + '"'
if (-not (Test-Path -LiteralPath $RunKey)) { New-Item -Path $RunKey -Force | Out-Null }
$have = $null
$prop = Get-ItemProperty -LiteralPath $RunKey -Name $RunValue -ErrorAction SilentlyContinue
if ($prop) { $have = $prop.$RunValue }
if ($have -ne $want) {
  Set-ItemProperty -LiteralPath $RunKey -Name $RunValue -Value $want -Type String
  Write-Host "Registered the Island app to start at sign-in ($RunKey\$RunValue)."
} else { Write-Host 'Island app already registered to start at sign-in.' }

if (-not $NoStart -and @(Get-IslandProcess).Count -eq 0) {
  Start-Process -FilePath $InstalledExe -WorkingDirectory $IslandDir
  Write-Host 'Started the Island app.'
}
