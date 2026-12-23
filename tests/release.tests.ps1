# Integration tests for a Release: tools\package.ps1, and the one-liner's setup.ps1 run the way a user
# runs it (irm | iex, and the form with arguments), against a Release served from this PC.
# The real setup.ps1 gets throw-away folders and keys, as in setup.tests.ps1. A plain "irm | iex" takes
# no arguments, so there the zip holds a stand-in setup.ps1 that only writes down how it was called.
# The real Setup without its test arguments would change this PC, so it is kept out of reach: the
# stand-ins and the real Releases are served from separate addresses, and the real ones are only run
# after every stand-in test (arguments arriving included) has passed.
# Usage: powershell -NoProfile -File tests\release.tests.ps1 -IslandExe <release island.exe> [-Shell pwsh]
param(
  [Parameter(Mandatory = $true)][string]$IslandExe,
  # The shell the user pastes the one-liner in.
  [ValidateSet('powershell', 'pwsh')][string]$Shell = 'powershell'
)
$ErrorActionPreference = 'Stop'
$Repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$IslandExe = [IO.Path]::GetFullPath($IslandExe)
$ShellExe = (Get-Command $Shell -CommandType Application | Select-Object -First 1).Source
$Id = [Guid]::NewGuid().ToString('N').Substring(0, 8)
$Root = Join-Path ([IO.Path]::GetTempPath()) "pine o'release tests $Id"
$Fake = "$Root\site\fake"; $Real = "$Root\site\real"; $Temp = "$Root\temp"; $Work = "$Root\work dir"
New-Item -ItemType Directory -Path $Fake, $Real, $Temp, $Work | Out-Null
$Hive = "HKCU:\Software\PineIslandReleaseTests-$Id"
$Stay = "pinestay$Id"
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

$script:fail = 0; $script:pass = 0
function Ok([bool]$cond, [string]$msg) {
  if ($cond) { $script:pass++; Write-Host "  ok   $msg" }
  else { $script:fail++; Write-Host "  FAIL $msg" -ForegroundColor Red }
}
function Test([string]$name, [scriptblock]$body) {
  Write-Host $name
  try { & $body } catch { $script:fail++; Write-Host "  FAIL threw: $($_.Exception.Message) $($_.ScriptStackTrace)" -ForegroundColor Red }
}
function Read([string]$p) { if (Test-Path -LiteralPath $p) { [IO.File]::ReadAllText($p) } else { '' } }
function Write-File([string]$p, [string]$text) {
  New-Item -ItemType Directory -Path (Split-Path $p) -Force | Out-Null
  [IO.File]::WriteAllText($p, $text)
}
function Same-File([string]$a, [string]$b) { (Get-FileHash -LiteralPath $a).Hash -eq (Get-FileHash -LiteralPath $b).Hash }

# ---------------------------------------------------------------- the served Releases
# Serves $Root\site like GitHub does: octet-stream, 404 for what is not there.
$listener = $null
for ($try = 0; -not $listener; $try++) {
  $port = Get-Random -Minimum 20000 -Maximum 60000
  $l = New-Object Net.HttpListener
  $l.Prefixes.Add("http://localhost:$port/")
  try { $l.Start(); $listener = $l } catch { if ($try -ge 20) { throw } }
}
$Url = "http://localhost:$port/fake"
$server = [PowerShell]::Create().AddScript({
    param($listener, $site)
    while ($listener.IsListening) {
      try { $context = $listener.GetContext() } catch { break }
      try {
        $file = Join-Path $site ($context.Request.Url.LocalPath.TrimStart('/') -replace '/', '\')
        $context.Response.ContentType = 'application/octet-stream'
        if ([IO.File]::Exists($file)) {
          $bytes = [IO.File]::ReadAllBytes($file)
          $context.Response.ContentLength64 = $bytes.Length
          $context.Response.OutputStream.Write($bytes, 0, $bytes.Length)
        } else { $context.Response.StatusCode = 404 }
      } catch { } finally { $context.Response.Close() }
    }
  }).AddArgument($listener).AddArgument("$Root\site")
[void]$server.BeginInvoke()

# A Release made from the packaged one, served from $Site; $Change edits its extracted files.
function Publish([string]$Site, [string]$To, [scriptblock]$Change) {
  $files = "$Root\make-$To"
  [IO.Compression.ZipFile]::ExtractToDirectory($Zip, $files)
  Write-File "$files\VERSION" "$To`r`n"
  & $Change $files
  $oneLiner = (Read "$Dist\setup.ps1").Replace("`$ReleaseVersion = '$Current'", "`$ReleaseVersion = '$To'")
  if (-not $oneLiner.Contains("`$ReleaseVersion = '$To'")) { throw "could not make a one-liner for $To" }
  New-Item -ItemType Directory -Path "$Site\v$To" | Out-Null
  [IO.Compression.ZipFile]::CreateFromDirectory($files, "$Site\v$To\pine-island-v$To.zip")
  Write-File "$Site\v$To\setup.ps1" $oneLiner
}

# Runs $Code in the user's shell. Output goes to files, so nothing Setup leaves running keeps this waiting.
function Invoke-Shell([string]$Code, [string[]]$Start = @('-EncodedCommand'), [string]$Releases = $Url) {
  $argument = if ($Start[0] -eq '-EncodedCommand') { [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($Code)) } else { '"' + $Code + '"' }
  $old = $env:TEMP, $env:TMP, $env:PINE_ISLAND_RELEASES, $env:YASB_CONFIG_HOME, $env:LOCALAPPDATA, $env:PATH
  $env:TEMP = $Temp; $env:TMP = $Temp; $env:PINE_ISLAND_RELEASES = $Releases
  # More distance from this PC's own install: its folders, yasbc and winget are not reachable by default.
  $env:YASB_CONFIG_HOME = "$Root\default yasb"; $env:LOCALAPPDATA = "$Root\default local"
  $env:PATH = "$env:WINDIR\System32;$env:WINDIR\System32\WindowsPowerShell\v1.0"
  try {
    $p = Start-Process -FilePath $ShellExe -ArgumentList (@('-NoProfile', '-NonInteractive', '-OutputFormat', 'Text', '-ExecutionPolicy', 'Bypass') + $Start + $argument) `
      -WorkingDirectory $Work -WindowStyle Hidden -PassThru -RedirectStandardOutput "$Root\out.txt" -RedirectStandardError "$Root\err.txt"
    $null = $p.Handle
    if (-not $p.WaitForExit(90000)) { $p.Kill(); throw 'the one-liner did not finish in 90 s' }
  } finally { $env:TEMP, $env:TMP, $env:PINE_ISLAND_RELEASES, $env:YASB_CONFIG_HOME, $env:LOCALAPPDATA, $env:PATH = $old }
  # Error text is wrapped at the window's width, and pwsh colours it.
  $out = ((Read "$Root\out.txt") + (Read "$Root\err.txt")) -replace '\x1b\[[\d;]*m', ''
  @{ Code = $p.ExitCode; Out = $out; Flat = ($out -replace '[\s|]+', '') }
}
function Has($r, [string]$text) { $r.Flat.Contains(($text -replace '[\s|]+', '')) }
function Temp-Gone { @(Get-ChildItem -LiteralPath $Temp -Directory -Filter 'pine-island-setup-*').Count -eq 0 }
# At a prompt an error returns to the prompt; an exit would close the window. "still here" tells them apart.
function Go-On([string]$Code) { "try { $Code } catch { `"`$_`" }`r`n`"still here `$LASTEXITCODE`"" }
function With-Arguments([string]$Release, [string]$Arguments) {
  "& ([scriptblock]::Create((irm $Release/setup.ps1))) $Arguments"
}

$Recorder = @'
[IO.File]::WriteAllText('CALLED', (@{ args = @($args); root = $PSScriptRoot; cwd = (Get-Location).Path; modules = @(Get-Command Get-FileHash -ErrorAction SilentlyContinue).Count } | ConvertTo-Json))
'setup says hello'
exit CODE
'@
$Called = "$Root\called.json"

try {
  $Dist = "$Root\dist"
  Test 'package: a tag that is not v + the Cargo version fails and writes nothing' {
    $Current = & "$Repo\tools\package.ps1"
    Ok ($Current -match '^\d+\.\d+\.\d+$' -and (Read "$Repo\crates\island\Cargo.toml") -match "(?m)^version = `"$([regex]::Escape($Current))`"") "the version is Cargo's ($Current)"
    foreach ($bad in 'v99.0.0', $Current, "V$Current", "v$Current-rc1") {
      $message = ''
      try { & "$Repo\tools\package.ps1" -Tag $bad -IslandExe $IslandExe -OutDir $Dist | Out-Null } catch { $message = $_.Exception.Message }
      Ok ($message -match 'does not match version' -and -not (Test-Path $Dist)) "$bad is refused"
    }
  }
  $Current = & "$Repo\tools\package.ps1" -Tag "v$(& "$Repo\tools\package.ps1")" -IslandExe $IslandExe -OutDir $Dist
  $Zip = "$Dist\pine-island-v$Current.zip"

  Test 'package: the zip holds exactly what a Release ships' {
    $expected = 'README.md', 'VERSION', 'bar/config.yaml', 'bar/install.ps1', 'bar/styles.css', 'island.exe', 'prerequisites.ps1', 'setup.ps1',
      'windhawk/README.md', 'windhawk/apply.ps1', 'windhawk/settings/taskbar-background-helper.json',
      'windhawk/settings/taskbar-clock-customization.json', 'windhawk/settings/windows-11-taskbar-styler.json'
    $z = [IO.Compression.ZipFile]::OpenRead($Zip)
    try { $names = @($z.Entries | ForEach-Object { $_.FullName }) } finally { $z.Dispose() }
    $difference = @(Compare-Object $expected $names | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" }) -join ', '
    Ok (-not $difference) "the file list $difference"
    [IO.Compression.ZipFile]::ExtractToDirectory($Zip, "$Root\look")
    Ok ((Read "$Root\look\VERSION").Trim() -eq $Current) 'VERSION'
    Ok ((Same-File "$Root\look\setup.ps1" "$Repo\setup.ps1") -and (Same-File "$Root\look\island.exe" $IslandExe)) 'setup.ps1 and island.exe are the originals'
    $bytes = [IO.File]::ReadAllBytes("$Dist\setup.ps1")
    Ok (@($bytes | Where-Object { $_ -gt 127 }).Count -eq 0) "the one-liner's setup.ps1 is ASCII without a BOM"
  }
  Publish $Fake '90.0.0' { param($d) Write-File "$d\setup.ps1" $Recorder.Replace('CALLED', $Called.Replace("'", "''")).Replace('CODE', '0') }
  Publish $Fake '90.0.1' { param($d) Write-File "$d\setup.ps1" $Recorder.Replace('CALLED', $Called.Replace("'", "''")).Replace('CODE', '3') }

  Test "$Shell, irm | iex: runs the Release's setup.ps1 and leaves the session as it was" {
    $r = Invoke-Shell @"
`$ConfigDir = 'mine'
`$ErrorActionPreference = 'Continue'
`$names = @(Get-Variable | ForEach-Object Name) + 'names', 'new'
irm $Url/v90.0.0/setup.ps1 | iex
"code=`$LASTEXITCODE config=`$ConfigDir eap=`$ErrorActionPreference progress=`$ProgressPreference"
`$new = @(Get-Variable | Where-Object { `$names -notcontains `$_.Name -and `$_.Name -notin 'LASTEXITCODE', 'PSItem', '_', 'Matches', 'StackTrace', 'foreach', 'switch', 'input' } | ForEach-Object Name) -join ','
"new=[`$new] function=[`$(@(Get-Command Invoke-Release -ErrorAction SilentlyContinue).Count)] strict=[`$noSuchVariable]"
"@
    Ok (Has $r 'setup says hello') "it ran, and its output is shown"
    Ok (Has $r 'code=0 config=mine eap=Continue progress=Continue') "exit code 0, the user's variables are untouched"
    Ok (Has $r 'new=[] function=[0] strict=[]') "no variables, functions or strict mode left behind $(if (-not (Has $r 'new=[] function=[0] strict=[]')) { $r.Out })"
    $c = Read $Called | ConvertFrom-Json
    Ok ($c.root.StartsWith($Temp) -and $c.cwd -eq $Work) "from the temp folder, in the user's folder"
    Ok ($c.modules -eq 1) "Windows PowerShell's own modules load"
    Ok (Temp-Gone) 'the temp folder is gone'
  }

  Test "$Shell, irm | iex: a failing Setup is reported and the window stays open" {
    $r = Invoke-Shell (Go-On "irm $Url/v90.0.1/setup.ps1 | iex")
    Ok ((Has $r 'Setup failed (exit code 3)') -and (Has $r 'still here 3')) "says so, sets the exit code, does not exit $(if (-not (Has $r 'still here 3')) { $r.Out })"
    Ok (Temp-Gone) 'the temp folder is gone'
    $r = Invoke-Shell "irm $Url/v90.0.1/setup.ps1 | iex"
    Ok ($r.Code -ne 0) 'and a script that runs only this fails'
  }

  Test "$Shell, arguments reach Setup unchanged" {
    Invoke-Shell (With-Arguments "$Url/v90.0.0" "-Uninstall -ConfigDir 'C:\it''s a dir\' -IslandDir `"rel dir`"") | Out-Null
    $a = @((Read $Called | ConvertFrom-Json).args) -join '|'
    Ok ($a -eq "-Uninstall|-ConfigDir|C:\it's a dir\|-IslandDir|rel dir") "got: $a"
    Remove-Item $Called
    foreach ($stray in '-Uninstall:$true', 'stray') {
      $r = Invoke-Shell (With-Arguments "$Url/v90.0.0" $stray)
      Ok ((Has $r 'positional parameter cannot be found') -and -not (Test-Path $Called)) "$stray is an error, not a folder name"
    }
    $r = Invoke-Shell (With-Arguments "$Url/v90.0.0" '-LinkType Symlink')
    Ok ((Has $r '-LinkType can only be Copy') -and -not (Test-Path $Called)) 'links into the temp folder are refused'
  }

  Test "${Shell}: a download that fails says what and why, and cleans up" {
    Write-File "$Fake\v90.0.2\setup.ps1" (Read "$Fake\v90.0.0\setup.ps1").Replace('90.0.0', '90.0.2')
    $r = Invoke-Shell (Go-On "irm $Url/v90.0.2/setup.ps1 | iex")
    Ok ((Has $r "Could not download $Url/v90.0.2/pine-island-v90.0.2.zip") -and (Has $r '404') -and (Has $r 'still here')) "404 $(if (-not (Has $r 'still here')) { $r.Out })"
    Ok (Temp-Gone) 'the temp folder is gone'
    $r = Invoke-Shell (Go-On "`$env:PINE_ISLAND_RELEASES = 'http://localhost:1'; irm $Url/v90.0.2/setup.ps1 | iex")
    Ok ((Has $r 'Could not download http://localhost:1/') -and (Has $r 'still here') -and (Temp-Gone)) 'no connection'
    $whole = [IO.File]::ReadAllBytes("$Fake\v90.0.0\pine-island-v90.0.0.zip")
    [IO.File]::WriteAllBytes("$Fake\v90.0.2\pine-island-v90.0.2.zip", $whole[0..([int]($whole.Length / 2))])
    $r = Invoke-Shell (Go-On "irm $Url/v90.0.2/setup.ps1 | iex")
    Ok ((Has $r 'Could not extract the download') -and (Has $r 'still here') -and (Temp-Gone)) 'half a zip'
  }

  Test "${Shell}: setup.ps1 saved to a file on its own" {
    New-Item -ItemType Directory -Path "$Root\saved" | Out-Null
    Remove-Item $Called -ErrorAction SilentlyContinue
    Copy-Item "$Fake\v90.0.0\setup.ps1" "$Root\saved\ok.ps1"; Copy-Item "$Fake\v90.0.1\setup.ps1" "$Root\saved\fails.ps1"
    Copy-Item "$Repo\setup.ps1" "$Root\saved\source.ps1"
    $r = Invoke-Shell "$Root\saved\ok.ps1`" -Uninstall -ConfigDir `"a b" @('-File')
    $a = @((Read $Called | ConvertFrom-Json).args) -join '|'
    Ok ($r.Code -eq 0 -and $a -eq '-Uninstall|-ConfigDir|a b') "downloads its Release, with the arguments (got: $a)"
    $r = Invoke-Shell "$Root\saved\fails.ps1" @('-File')
    Ok ($r.Code -eq 1) 'exits 1 when Setup fails'
    $r = Invoke-Shell "$Root\saved\source.ps1" @('-File')
    Ok ($r.Code -eq 1 -and (Has $r 'The files that belong next to setup.ps1 are missing')) "the repo's own copy knows no Release and says so"
  }

  # ---------------------------------------------------------------- the real Setup
  if ($script:fail -gt 0) { throw "$script:fail failed above. Not running the real Setup: its test arguments may not arrive." }
  $RealUrl = $Url -replace '/fake$', '/real'
  New-Item -ItemType Directory -Path "$Real\v$Current" | Out-Null
  Copy-Item "$Dist\*" "$Real\v$Current"
  Publish $Real '91.0.0' { param($d) [IO.File]::AppendAllText("$d\bar\styles.css", "/* the newer Release */`r`n") }
  $cfg = "$Root\yasb"; $dir = "$Root\island dir"
  # Its "start" leaves a program running that inherits Setup's current folder, as YASB would.
  Copy-Item "$env:WINDIR\System32\PING.EXE" "$Root\$Stay.exe"
  Write-File "$Root\stub\yasbc.cmd" ("@echo off`r`nif not `"%1`"==`"start`" exit /b 0`r`n" +
    "powershell -NoProfile -Command `"Start-Process -FilePath `$env:PINE_STAY -ArgumentList '-n 120 127.0.0.1' -WindowStyle Hidden`"`r`n")
  $env:PINE_STAY = "$Root\$Stay.exe"
  $q = { param($s) "'" + $s.Replace("'", "''") + "'" }
  # As in setup.tests.ps1: nothing here may reach the real YASB, Run key, winget, UAC or Windhawk.
  $safe = "-NonInteractive -NoStart -SkipPrerequisites -SkipTaskbar -ConfigDir $(& $q $cfg) -IslandDir $(& $q $dir) -RunKey $(& $q "$Hive\Run") " +
    "-Yasbc $(& $q "$Root\stub\yasbc.cmd") -YasbProcess $Stay -UninstallKey $(& $q "$Hive\Uninstall") -ModsKey $(& $q "$Hive\Mods") " +
    '-Winget pine-no-such-winget -Elevator pine-no-such-elevator'
  function Run-Real([string]$To, [string]$Extra) { Invoke-Shell (With-Arguments "$RealUrl/v$To" "$safe $Extra") -Releases $RealUrl }
  New-Item -Path "$Hive\Uninstall\yasb" -Force | Out-Null
  Set-ItemProperty -LiteralPath "$Hive\Uninstall\yasb" -Name DisplayName -Value 'YASB Reborn'
  Set-ItemProperty -LiteralPath "$Hive\Uninstall\yasb" -Name DisplayVersion -Value '2.0.9'

  Test "${Shell}: the real Setup installs, updates with an edited Bar file backed up, and uninstalls" {
    $r = Run-Real $Current
    Ok ($r.Code -eq 0 -and (Same-File "$dir\island.exe" $IslandExe) -and (Same-File "$cfg\styles.css" "$Repo\bar\styles.css")) "installs $(if ($r.Code) { $r.Out })"
    Ok ((Read "$dir\installed.json" | ConvertFrom-Json).version -eq $Current) "records version $Current"
    Ok (@(Get-Process -Name $Stay -ErrorAction SilentlyContinue).Count -eq 1 -and (Temp-Gone)) 'what Setup started still runs, and the temp folder is gone'

    [IO.File]::AppendAllText("$cfg\styles.css", "/* my tweak */`r`n")
    $r = Run-Real '91.0.0'
    $backups = @(Get-ChildItem -LiteralPath $Root -Directory -Filter 'yasb.backup-*')
    Ok ($r.Code -eq 0 -and (Read "$cfg\styles.css") -match 'the newer Release' -and (Read "$cfg\styles.css") -notmatch 'my tweak') "updates $(if ($r.Code) { $r.Out })"
    Ok ($backups.Count -eq 1 -and (Read "$($backups[0].FullName)\styles.css") -match 'my tweak') 'the edited file is backed up'
    Ok ((Read "$dir\installed.json" | ConvertFrom-Json).version -eq '91.0.0' -and (Temp-Gone)) 'records the new version; the temp folder is gone'

    $r = Run-Real '91.0.0' '-Uninstall'
    Ok ($r.Code -eq 0 -and -not (Test-Path "$dir\island.exe") -and -not (Test-Path "$cfg\styles.css") -and (Temp-Gone)) "uninstalls $(if ($r.Code) { $r.Out })"
  }
} finally {
  $listener.Stop(); $listener.Close(); $server.Dispose()
  Get-Process -Name $Stay -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Milliseconds 200
  Remove-Item -LiteralPath $Root -Recurse -Force -ErrorAction SilentlyContinue
  Remove-Item -LiteralPath $Hive -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host ''
Write-Host "$script:pass passed, $script:fail failed"
if ($script:fail -gt 0) { exit 1 }
