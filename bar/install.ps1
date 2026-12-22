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

  4. Builds (or locates) the release Island app, copies it to %LOCALAPPDATA%\pine-island\island.exe
     (so a rebuild or a removed checkout never leaves the app without its file), registers that
     path in the per-user Run key so it starts at sign-in, and starts it now if it is not running.
     No binary is ever committed.

  Safe to re-run: links that already point at this repo are left alone and no new backup is made;
  the Run entry is rewritten only when it differs (a stale path is replaced).

.PARAMETER ConfigDir
  YASB config folder. Default: %YASB_CONFIG_HOME%, else %USERPROFILE%\.config\yasb.

.PARAMETER LinkType
  Auto (symlink, then hard link), Symlink, or HardLink.

.PARAMETER IslandExe
  The Island app to install. Default: build target\release\island.exe with cargo (when cargo is on
  PATH), else use the one already built.

.PARAMETER IslandDir
  Where the Island app is installed. Default: %LOCALAPPDATA%\pine-island.

.PARAMETER RunKey
  Registry key holding the start-at-sign-in entry. Default: the per-user Run key. Tests point it at a
  throw-away key.

.PARAMETER SkipIsland
  Install only the Bar (config, stylesheet, .env); leave the Island app and the Run key alone.

.PARAMETER NoStart
  Register the Island app but do not start it now.

.PARAMETER Uninstall
  Remove the Run entry, stop the installed Island app and delete it. The Bar's files are not touched.
#>
[CmdletBinding()]
param(
  [string]$ConfigDir,
  [ValidateSet('Auto', 'Symlink', 'HardLink')][string]$LinkType = 'Auto',
  [string]$IslandExe,
  [string]$IslandDir,
  [string]$RunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run',
  [switch]$SkipIsland,
  [switch]$NoStart,
  [switch]$Uninstall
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

# Island app processes running from $InstalledExe (a copy running from elsewhere is not ours to stop).
function Get-IslandProcess {
  @(Get-Process -Name island -ErrorAction SilentlyContinue | Where-Object {
      try { Same-Path $_.Path $InstalledExe } catch { $false }
    })
}

function Same-Path([string]$a, [string]$b) {
  [string]::Equals([IO.Path]::GetFullPath($a).TrimEnd('\'), [IO.Path]::GetFullPath($b).TrimEnd('\'), 'OrdinalIgnoreCase')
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
  return
}

foreach ($f in $Files) {
  if (-not (Test-Path -LiteralPath (Join-Path $SourceDir $f) -PathType Leaf)) {
    throw "Missing $f next to the install script ($SourceDir)."
  }
}
if ($ConfigDir -eq $SourceDir) { throw 'ConfigDir must not be the repo folder itself.' }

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

# Strips spaces and one pair of surrounding quotes.
function Get-Unquoted([string]$v) {
  $v = $v.Trim()
  if ($v.Length -ge 2 -and ($v[0] -eq '"' -or $v[0] -eq "'") -and $v[-1] -eq $v[0]) { $v = $v.Substring(1, $v.Length - 2).Trim() }
  return $v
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
# Like dotenv, the last assignment wins.
function Get-EnvValue([string]$EnvFile, [string]$Name) {
  if (-not (Test-Path -LiteralPath $EnvFile -PathType Leaf)) { return $null }
  $value = $null
  foreach ($line in [IO.File]::ReadAllLines($EnvFile)) {
    $m = [regex]::Match($line, "^\s*(?:export\s+)?$Name\s*=\s*(?<v>.*)$")
    if ($m.Success) {
      $v = $m.Groups['v'].Value
      $value = if ($v.StartsWith('#')) { $null } else { Get-Unquoted $v }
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

# ---------------------------------------------------------------- plan
$created = -not (Test-Path -LiteralPath $ConfigDir)
if ($created) { New-Item -ItemType Directory -Path $ConfigDir -Force | Out-Null }
if (-not (Get-Item -LiteralPath $ConfigDir -Force).PSIsContainer) { throw "$ConfigDir is not a folder." }

$todo = @()
foreach ($f in $Files) {
  $dst = Join-Path $ConfigDir $f
  if (-not (Test-LinkedTo $dst (Join-Path $SourceDir $f))) { $todo += $f }
}
$envFile = Join-Path $ConfigDir '.env'

# ---------------------------------------------------------------- personal values (read before anything is touched)
$parent = Split-Path $ConfigDir
$leaf = Split-Path $ConfigDir -Leaf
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
# A file that is byte-for-byte the repo's own (a hard link that git or an editor broke) holds nothing to lose.
foreach ($f in $todo) {
  $cur = Join-Path $ConfigDir $f
  if (Test-HasContent $cur) {
    $same = $false
    try { $same = [Convert]::ToBase64String([IO.File]::ReadAllBytes($cur)) -eq [Convert]::ToBase64String([IO.File]::ReadAllBytes((Join-Path $SourceDir $f))) } catch { }
    if (-not $same) { $hasUserContent = $true }
  }
}
if ($hasUserContent) {
  $backup = New-BackupPath $ConfigDir
  New-Item -ItemType Directory -Path $backup | Out-Null
  # Item by item: Copy-Item follows a dangling symlink and fails; it has nothing to back up, so skip it.
  foreach ($i in @(Get-ChildItem -LiteralPath $ConfigDir -Force)) {
    if (-not $i.PSIsContainer -and -not (Test-HasContent $i.FullName)) { continue }
    Copy-Item -LiteralPath $i.FullName -Destination (Join-Path $backup $i.Name) -Recurse -Force
  }
  foreach ($f in $todo) {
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
  foreach ($f in $todo) {
    $orig = Join-Path $ConfigDir $f
    if (Test-HasContent $orig) {
      $a = [IO.File]::ReadAllBytes($orig); $b2 = [IO.File]::ReadAllBytes((Join-Path $backup $f))
      if ($a.Length -ne $b2.Length -or [Convert]::ToBase64String($a) -ne [Convert]::ToBase64String($b2)) {
        throw "Backup of $f does not match the original; nothing was changed."
      }
    }
  }
  Write-Host "Backed up the old config to $backup"
}

# ---------------------------------------------------------------- .env
foreach ($item in $Personal) {
  $name = $item.Env
  if ($found.ContainsKey($name)) {
    $text = $found[$name].Value
    # Single quotes: dotenv then keeps spaces, commas and # as written, and only \\ and \' are escapes.
    if ($item.Quote) { $text = "'" + $text.Replace('\', '\\').Replace("'", "\'") + "'" }
    Set-EnvLine $envFile $name $text
    Write-Host "Wrote $name to $envFile (from $($found[$name].From))"
  } elseif (-not (Get-EnvValue $envFile $name)) {
    if ($name -eq 'YASB_WEATHER_API_KEY' -and -not (Test-Path -LiteralPath $envFile)) { Set-EnvLine $envFile $name '' }
    Write-Warning "No $($item.What) found. Put it in $envFile as $name=..., then quit and start YASB."
  }
}
if ($found.Count -gt 0) { Write-Host 'YASB reads .env only when it starts: quit and start YASB if it is running.' }

# ---------------------------------------------------------------- links
$used = @()
foreach ($f in $Files) {
  $dst = Join-Path $ConfigDir $f
  $src = Join-Path $SourceDir $f
  if ($todo -contains $f) {
    # Move the old file aside, link, and put the old file back if linking fails: never leave the folder without a config.
    $aside = $null
    if (Test-Entry $dst) {
      # [IO.File] calls act on a symlink itself, so a dangling one (repo moved) is moved aside too.
      $attr = [IO.File]::GetAttributes($dst)
      if ($attr -band [IO.FileAttributes]::ReadOnly) { [IO.File]::SetAttributes($dst, $attr -bxor [IO.FileAttributes]::ReadOnly) }
      $aside = "$dst.pine-old"
      if (Test-Entry $aside) { [IO.File]::SetAttributes($aside, [IO.FileAttributes]::Normal); [IO.File]::Delete($aside) }
      [IO.File]::Move($dst, $aside)
    }
    # finally, not catch: it also runs on Ctrl+C.
    $linked = $false
    try { $used += New-FileLink $dst $src $LinkType; $linked = $true }
    finally {
      if ($aside -and $linked) { [IO.File]::Delete($aside) }
      elseif ($aside) {
        if (Test-Entry $dst) { [IO.File]::Delete($dst) }
        [IO.File]::Move($aside, $dst)
      }
    }
  }
}
if ($todo.Count -eq 0) { Write-Host 'Already installed; nothing to do.' }
else { Write-Host ("Linked {0} ({1})." -f ($todo -join ', '), (($used | Select-Object -Unique) -join ', ')) }
if ($used -contains 'hardlink') {
  Write-Warning 'Hard links break when git replaces a file (checkout, pull). Re-run this script to heal them, or enable Developer Mode for symlinks.'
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
