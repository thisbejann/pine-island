<#
.SYNOPSIS
  Assembles a Release: pine-island-vX.Y.Z.zip and the setup.ps1 of the one-liner. Publishes nothing.

.DESCRIPTION
  The version comes from crates/island/Cargo.toml. Writes the version. Used by the Release workflow and by
  every PR's Setup workflow.

.PARAMETER Tag
  Fail, before writing anything, unless this is "v" + the version.

.PARAMETER IslandExe
  The release build of the Island app. Without it, only the version and -Tag are checked.

.PARAMETER OutDir
  Where the two files go.
#>
[CmdletBinding()]
param(
  [string]$Tag,
  [string]$IslandExe,
  [string]$OutDir = 'dist'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2
$Repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))

$manifest = [IO.File]::ReadAllText("$Repo\crates\island\Cargo.toml")
$m = [regex]::Match($manifest, '(?m)^version\s*=\s*"(?<v>\d+\.\d+\.\d+)"')
if (-not $m.Success) { throw 'No X.Y.Z version in crates/island/Cargo.toml.' }
$version = $m.Groups['v'].Value
if ($Tag -and $Tag -cne "v$version") { throw "Tag $Tag does not match version $version in crates/island/Cargo.toml. Expected v$version." }
if (-not $IslandExe) { return $version }

# The one-liner's setup.ps1: knows its Release, and runs in a scope of its own, because iex would
# otherwise leave its parameters behind as variables in the user's session.
$setup = [IO.File]::ReadAllText("$Repo\setup.ps1")
$blank = "`$ReleaseVersion = ''"
if (($setup -split [regex]::Escape($blank)).Count -ne 2) { throw "setup.ps1 must hold this line once: $blank" }
# irm guesses the encoding, and a BOM or an accented letter can break iex.
if ($setup -match '[^\x00-\x7F]') { throw 'setup.ps1 must be plain ASCII.' }
$setup = "& {`r`n" + $setup.Replace($blank, "`$ReleaseVersion = '$version'") + "`r`n} @args`r`n"

$IslandExe = $PSCmdlet.GetUnresolvedProviderPathFromPSPath($IslandExe)
$OutDir = $PSCmdlet.GetUnresolvedProviderPathFromPSPath($OutDir)
# Tracked files only, so a stray .env never ships.
$files = @(& git -C $Repo ls-files -- setup.ps1 prerequisites.ps1 README.md bar windhawk | Where-Object { $_ -notmatch '/tests/' })
if ($LASTEXITCODE -ne 0) { throw 'git ls-files failed.' }

New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$zipPath = Join-Path $OutDir "pine-island-v$version.zip"
Remove-Item -LiteralPath $zipPath -ErrorAction SilentlyContinue
$zip = [IO.Compression.ZipFile]::Open($zipPath, 'Create')
try {
  foreach ($f in $files) { [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, "$Repo\$f", $f) }
  [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $IslandExe, 'island.exe')
  $writer = New-Object IO.StreamWriter ($zip.CreateEntry('VERSION').Open())
  try { $writer.WriteLine($version) } finally { $writer.Dispose() }
} finally { $zip.Dispose() }
[IO.File]::WriteAllText((Join-Path $OutDir 'setup.ps1'), $setup)
$version
