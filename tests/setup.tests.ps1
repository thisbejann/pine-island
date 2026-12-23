# Smoke and regression tests for setup.ps1: the real script, end to end, on throw-away folders.
# Never the real yasbc (a stub, and a PATH without YASB), Run key, YASB config or Island folder, and
# never the Prerequisites or Windhawk (prerequisites.tests.ps1 covers those with stubs).
# Usage: powershell -NoProfile -File tests\setup.tests.ps1 [-ReleaseZip <pine-island-vX.Y.Z.zip>]
# With -ReleaseZip the "release" tests run what is in that zip; without it, a folder made from the repo.
param([string]$ReleaseZip)
$ErrorActionPreference = 'Stop'
$Repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$Id = [Guid]::NewGuid().ToString('N').Substring(0, 8)
$Root = Join-Path ([IO.Path]::GetTempPath()) "pine setup tests $Id"
New-Item -ItemType Directory -Path $Root | Out-Null
$TestHive = "HKCU:\Software\PineIslandSetupTests-$Id"
# Stands in for a running yasb.exe.
$Fake = "pinefakeyasb$Id"
$Version = '1.2.3'
if ($ReleaseZip) {
  Expand-Archive -LiteralPath ([IO.Path]::GetFullPath($ReleaseZip)) -DestinationPath "$Root\release"
  $Version = [regex]::Match($ReleaseZip, '-v(\d+\.\d+\.\d+)\.zip$').Groups[1].Value
}
$FakeKey = 'SETUPTESTKEY-fedcba9876543210'

$script:fail = 0; $script:pass = 0
function Ok([bool]$cond, [string]$msg) {
  if ($cond) { $script:pass++; Write-Host "  ok   $msg" }
  else { $script:fail++; Write-Host "  FAIL $msg" -ForegroundColor Red }
}
function Test([string]$name, [scriptblock]$body) {
  Write-Host $name
  try { & $body } catch { $script:fail++; Write-Host "  FAIL threw: $($_.Exception.Message) $($_.ScriptStackTrace)" -ForegroundColor Red }
  finally { Stop-Yasb }
}
function Read([string]$p) { [IO.File]::ReadAllText($p) }
function Write-File([string]$p, [string]$text) {
  New-Item -ItemType Directory -Path (Split-Path $p) -Force | Out-Null
  [IO.File]::WriteAllText($p, $text)
}
function Start-Yasb {
  $exe = Join-Path $Root "$Fake.exe"
  if (-not (Test-Path $exe)) { Copy-Item "$env:WINDIR\System32\PING.EXE" $exe }
  Start-Process -FilePath $exe -ArgumentList '-n', '300', '127.0.0.1' -WindowStyle Hidden
}
function Stop-Yasb { Get-Process -Name $Fake -ErrorAction SilentlyContinue | Stop-Process -Force }

# A folder shaped like the Release zip, or (with -Checkout) like the repo.
function New-Source([string]$dir, [switch]$Checkout) {
  if ($ReleaseZip -and -not $Checkout) {
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    Copy-Item "$Root\release\*" $dir -Recurse
    return
  }
  New-Item -ItemType Directory -Path "$dir\bar", "$dir\windhawk" -Force | Out-Null
  Copy-Item "$Repo\setup.ps1", "$Repo\prerequisites.ps1" $dir
  Copy-Item "$Repo\bar\install.ps1", "$Repo\bar\config.yaml", "$Repo\bar\styles.css" "$dir\bar"
  Copy-Item "$Repo\windhawk\apply.ps1" "$dir\windhawk"
  if ($Checkout) {
    Write-File "$dir\Cargo.toml" "[workspace]`r`n"
    Write-File "$dir\crates\island\Cargo.toml" "[package]`r`nversion = `"9.8.7`"`r`n"
  } else {
    Write-File "$dir\VERSION" "$Version`r`n"
    Write-File "$dir\island.exe" 'fake island'
  }
}
function New-Case([string]$name, [switch]$Checkout) {
  $d = Join-Path $Root $name
  New-Source "$d\src" -Checkout:$Checkout
  Write-File "$d\stub\yasbc.cmd" ("@echo off`r`necho %1>>`"%~dp0calls.txt`"`r`n" +
    "if `"%1`"==`"stop`" taskkill /f /im $Fake.exe >nul 2>&1`r`nexit /b 0`r`n")
  @{ Src = "$d\src"; Cfg = "$d\yasb"; Dir = "$d\island dir"; Key = "$TestHive\$name\Run"; Stub = "$d\stub\yasbc.cmd"
     Calls = "$d\stub\calls.txt" }
}
# Runs setup.ps1 in its own powershell; returns @{ Code; Out; Calls }. $stdin answers the prompts.
function Run-Setup($c, [string]$extra = '-NonInteractive', [string]$stdin = '', [string]$path = '') {
  if (Test-Path $c.Calls) { Remove-Item $c.Calls }
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe"
  $yasbc = if ($extra -match '-Yasbc ') { '' } else { "-Yasbc `"$($c.Stub)`"" }
  $psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$($c.Src)\setup.ps1`" -ConfigDir `"$($c.Cfg)`" " +
    "-IslandDir `"$($c.Dir)`" -RunKey `"$($c.Key)`" $yasbc -YasbProcess $Fake -NoStart " +
    # The last three only matter if a switch is ever lost: they are stand-ins that do not exist.
    "-SkipPrerequisites -SkipTaskbar -UninstallKey `"$TestHive\Uninstall`" -Winget pine-no-such-winget " +
    "-Elevator pine-no-such-elevator -ModsKey `"$TestHive\Mods`" $extra"
  $psi.WorkingDirectory = $Root
  $psi.UseShellExecute = $false
  $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
  # No cargo and no real yasbc on PATH.
  $psi.EnvironmentVariables['PATH'] = "$path;$env:WINDIR\System32;$env:WINDIR\System32\WindowsPowerShell\v1.0".TrimStart(';')
  $psi.EnvironmentVariables['USERNAME'] = 'tester'
  $psi.EnvironmentVariables.Remove('YASB_CONFIG_HOME')
  $p = [Diagnostics.Process]::Start($psi)
  $out = $p.StandardOutput.ReadToEndAsync(); $err = $p.StandardError.ReadToEndAsync()
  $p.StandardInput.Write($stdin); $p.StandardInput.Close()
  if (-not $p.WaitForExit(90000)) { $p.Kill(); throw 'setup.ps1 did not finish in 90 s (waiting on a prompt?)' }
  $calls = if (Test-Path $c.Calls) { @(Get-Content $c.Calls | ForEach-Object { $_.Trim() }) -join ' ' } else { '' }
  @{ Code = $p.ExitCode; Out = $out.Result + $err.Result; Calls = $calls }
}
function Backups($c) {
  @(Get-ChildItem -LiteralPath (Split-Path $c.Cfg) -Directory -Filter 'yasb.backup-*' -ErrorAction SilentlyContinue | Sort-Object Name)
}
function State($c) { Read "$($c.Dir)\installed.json" | ConvertFrom-Json }
function Run-Value([string]$key) {
  $p = Get-ItemProperty -LiteralPath $key -Name PineIsland -ErrorAction SilentlyContinue
  if ($p) { $p.PineIsland } else { $null }
}
function Is-Plain([string]$p) {
  -not ((Get-Item -LiteralPath $p -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) -and
  @(& fsutil hardlink list $p | Where-Object { $_.Trim() }).Count -eq 1
}
function Same-File([string]$a, [string]$b) { (Get-FileHash -LiteralPath $a).Hash -eq (Get-FileHash -LiteralPath $b).Hash }
function Ship-Update($c, [string]$marker) {
  foreach ($f in 'config.yaml', 'styles.css') {
    $comment = if ($f -eq 'styles.css') { "/* $marker */" } else { "# $marker" }
    [IO.File]::AppendAllText("$($c.Src)\bar\$f", "$comment`r`n")
  }
}
$Own = "# the user's own config`r`nwidgets: {}`r`n"
function Seed-Own($c) { Write-File "$($c.Cfg)\config.yaml" $Own; Write-File "$($c.Cfg)\styles.css" '/* own css */' }

New-Item -Path "$TestHive\Uninstall\yasb" -Force | Out-Null
Set-ItemProperty -LiteralPath "$TestHive\Uninstall\yasb" -Name DisplayName -Value 'YASB Reborn'
Set-ItemProperty -LiteralPath "$TestHive\Uninstall\yasb" -Name DisplayVersion -Value '2.0.9'

$RealRun = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$RealBefore = Run-Value $RealRun

Test 'release: fresh install copies the files and uses the shipped exe, without cargo' {
  $c = New-Case 'fresh'
  Set-Content -LiteralPath "$($c.Src)\bar\styles.css" -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3"
  $r = Run-Setup $c
  Ok ($r.Code -eq 0) "exits 0 $(if ($r.Code) { $r.Out })"
  foreach ($f in 'config.yaml', 'styles.css') {
    Ok ((Is-Plain "$($c.Cfg)\$f") -and (Same-File "$($c.Cfg)\$f" "$($c.Src)\bar\$f")) "$f is a real copy"
  }
  Ok (Same-File "$($c.Dir)\island.exe" "$($c.Src)\island.exe") 'the shipped exe is installed'
  Ok ((Run-Value $c.Key) -eq "`"$($c.Dir)\island.exe`"") 'Run entry points at it'
  $s = State $c
  Ok ($s.version -eq $Version -and $s.files.'config.yaml' -eq (Get-FileHash "$($c.Cfg)\config.yaml").Hash) 'installed.json has the version and hashes'
  Ok ($null -eq $s.previousBackup -and (Backups $c).Count -eq 0) 'nothing to back up'
  Ok ($r.Calls -eq 'enable-autostart start') "yasbc: enable-autostart, start (got: $($r.Calls))"
  Ok ($null -eq (Get-Item -LiteralPath "$($c.Src)\bar\styles.css" -Stream Zone.Identifier -ErrorAction SilentlyContinue)) 'files are unblocked'
  Ok ($r.Out -notmatch 'name for the name chip \(|\(Enter') '-NonInteractive asks nothing'
}

Test 'release: a re-run is a no-op; an update replaces unedited files quietly' {
  $c = New-Case 'update'; Seed-Own $c
  Run-Setup $c | Out-Null
  Start-Yasb
  $stamp = (Get-Item "$($c.Cfg)\config.yaml").LastWriteTimeUtc
  $json = Read "$($c.Dir)\installed.json"
  $r = Run-Setup $c
  Ok ($r.Code -eq 0 -and $r.Out -match 'Already installed') 'reports already installed'
  Ok ((Get-Item "$($c.Cfg)\config.yaml").LastWriteTimeUtc -eq $stamp -and (Read "$($c.Dir)\installed.json") -eq $json) 'nothing rewritten'
  Ok ($r.Calls -eq 'enable-autostart') "a running YASB is left alone (got: $($r.Calls))"
  Ok ((Backups $c).Count -eq 1) 'still one backup'
  Ship-Update $c 'v2'
  $r = Run-Setup $c
  Ok ($r.Code -eq 0 -and (Read "$($c.Cfg)\config.yaml") -match '# v2') 'updated'
  Ok ((Backups $c).Count -eq 1) 'no backup of unedited files'
  Ok ($r.Calls -eq 'enable-autostart reload') "YASB reloaded (got: $($r.Calls))"
  Ok ((State $c).files.'config.yaml' -eq (Get-FileHash "$($c.Cfg)\config.yaml").Hash) 'new hash recorded'
}

Test 'release: an edited file is backed up first, and -Uninstall restores what was there before Pine Island' {
  $c = New-Case 'edited'; Seed-Own $c
  Write-File "$($c.Cfg)\.env" "MINE=kept`r`n"
  Run-Setup $c | Out-Null
  $first = (Backups $c)[0].FullName
  Ok ((State $c).previousBackup -eq $first) 'the first backup is recorded as the previous config'
  [IO.File]::AppendAllText("$($c.Cfg)\styles.css", "/* my tweak */`r`n")
  Start-Sleep -Seconds 1
  Ship-Update $c 'v2'
  $r = Run-Setup $c
  $b = Backups $c
  Ok ($r.Code -eq 0 -and $b.Count -eq 2) 'a second backup'
  Ok ((Read "$($b[1].FullName)\styles.css") -match 'my tweak') 'it holds the edit'
  Ok (Same-File "$($c.Cfg)\styles.css" "$($c.Src)\bar\styles.css") 'and the file is updated'
  Ok ((State $c).previousBackup -eq $first) 'the previous config is still the first backup'

  [IO.File]::AppendAllText("$($c.Cfg)\config.yaml", "# tweak before uninstall`r`n")
  Start-Yasb
  Start-Sleep -Seconds 1
  $r = Run-Setup $c '-Uninstall'
  Ok ($r.Code -eq 0) "uninstall exits 0 $(if ($r.Code) { $r.Out })"
  Ok (-not (Test-Path "$($c.Dir)\island.exe") -and $null -eq (Run-Value $c.Key)) 'no Island app, no Run entry'
  Ok (-not (Test-Path "$($c.Dir)\installed.json")) 'no installed.json'
  Ok ((Read "$($c.Cfg)\config.yaml") -eq $Own -and (Read "$($c.Cfg)\styles.css") -eq '/* own css */') 'the config from before is back'
  Ok ((Read "$($c.Cfg)\.env") -match 'MINE=kept') '.env kept'
  $b = Backups $c
  Ok ($b.Count -eq 3 -and (Read "$($b[2].FullName)\config.yaml") -match 'tweak before uninstall') 'the last edit was backed up, none deleted'
  Ok ($r.Calls -eq 'reload') "YASB reloaded (got: $($r.Calls))"
  Ok ($r.Out -match 'winget uninstall AmN.yasb' -and $r.Out -match 'winget uninstall RamenSoftware.Windhawk') 'prints the remaining commands'
  $r = Run-Setup $c '-Uninstall'
  Ok ($r.Code -eq 0 -and (Read "$($c.Cfg)\config.yaml") -eq $Own -and (Backups $c).Count -eq 3) 'a second -Uninstall leaves the restored config alone'
}

Test 'release: -Uninstall with no earlier config removes the files and keeps .env' {
  $c = New-Case 'clean'
  Run-Setup $c | Out-Null
  $r = Run-Setup $c '-Uninstall'
  Ok ($r.Code -eq 0) 'exits 0'
  Ok (-not (Test-Path "$($c.Cfg)\config.yaml") -and -not (Test-Path "$($c.Cfg)\styles.css")) 'Bar files removed'
  Ok ((Test-Path "$($c.Cfg)\.env") -and -not (Test-Path "$($c.Dir)\installed.json")) '.env kept, installed.json gone'
  Ok ((Backups $c).Count -eq 0) 'no backup of unedited files'
}

# The owner's PC: the config is linked into a checkout when the Release is run over it.
foreach ($how in 'HardLink', 'SymbolicLink') {
  Test "release over a $how to a checkout replaces the link and never writes through it" {
    $c = New-Case "over-$how"
    $checkout = Join-Path $Root "over-$how\checkout"
    New-Source $checkout -Checkout
    New-Item -ItemType Directory -Path $c.Cfg | Out-Null
    try {
      foreach ($f in 'config.yaml', 'styles.css') { New-Item -ItemType $how -Path "$($c.Cfg)\$f" -Target "$checkout\bar\$f" | Out-Null }
    } catch {
      if ($env:CI) { throw }
      Write-Host '  skip (no symlinks here)'; return
    }
    $before = (Get-FileHash "$checkout\bar\config.yaml").Hash
    $r = Run-Setup $c
    Ok ($r.Code -eq 0 -and (Is-Plain "$($c.Cfg)\config.yaml") -and (Is-Plain "$($c.Cfg)\styles.css")) 'identical content: still replaced by real files'
    Ok ((Backups $c).Count -eq 0) 'no backup of identical content'
    foreach ($f in 'config.yaml', 'styles.css') { Remove-Item "$($c.Cfg)\$f"; New-Item -ItemType $how -Path "$($c.Cfg)\$f" -Target "$checkout\bar\$f" | Out-Null }
    Ship-Update $c 'v2'
    $r = Run-Setup $c
    Ok ($r.Code -eq 0 -and (Read "$($c.Cfg)\config.yaml") -match '# v2' -and (Is-Plain "$($c.Cfg)\config.yaml")) 'updated as a real file'
    Ok ((Get-FileHash "$checkout\bar\config.yaml").Hash -eq $before) 'the checkout is untouched'
  }
}

Test 'release: a damaged installed.json never breaks a re-run; differing files are backed up' {
  $n = 0
  foreach ($bad in 'not json {', '', '[1,2]', '{"files":"nope"}', '{"version":"1"}') {
    $n++
    $c = New-Case "damaged$n"
    Run-Setup $c | Out-Null
    Write-File "$($c.Dir)\installed.json" $bad
    Ship-Update $c 'v2'
    $r = Run-Setup $c
    Ok ($r.Code -eq 0 -and (Backups $c).Count -eq 1 -and (State $c).version -eq $Version) "'$bad': exits 0, backs up, rewrites it $(if ($r.Code) { $r.Out })"
  }
}

$Python = Get-Command python -ErrorAction SilentlyContinue
$HasDotenv = $false
if ($Python) {
  $ErrorActionPreference = 'Continue'; & python -c 'import dotenv' 2>$null; $HasDotenv = ($LASTEXITCODE -eq 0); $ErrorActionPreference = 'Stop'
}
if (-not $HasDotenv -and $env:CI) { Write-Host 'FAIL: CI must have python-dotenv'; exit 1 }

Test 'prompts: only missing values are asked, stored for dotenv, never printed; a changed .env restarts YASB' {
  $c = New-Case 'prompts'
  Run-Setup $c | Out-Null
  Start-Yasb
  $name = 'O''Test # $5 "x"'
  $r = Run-Setup $c '' "$FakeKey`r`nTestville, Nowhereland`r`n$name`r`n"
  Ok ($r.Code -eq 0) "exits 0 $(if ($r.Code) { $r.Out })"
  Ok ($r.Out -notmatch "$FakeKey|Testville|O'Test") 'no value is printed'
  Ok ($r.Calls -eq 'enable-autostart stop start') "stopped and started, not reloaded (got: $($r.Calls))"
  if ($HasDotenv) {
    $d = & python -c 'import json,sys; from dotenv import dotenv_values; print(json.dumps(dotenv_values(sys.argv[1])))' "$($c.Cfg)\.env" | ConvertFrom-Json
    Ok ($d.YASB_WEATHER_API_KEY -ceq $FakeKey -and $d.YASB_WEATHER_LOCATION -ceq 'Testville, Nowhereland' -and $d.PINE_ISLAND_NAME -ceq $name) 'dotenv reads all three back exactly'
  }
  $env1 = Read "$($c.Cfg)\.env"
  $r = Run-Setup $c '' ''
  Ok ($r.Code -eq 0 -and $r.Out -notmatch '\(Enter' -and (Read "$($c.Cfg)\.env") -ceq $env1) 'a re-run asks nothing'
}

Test 'prompts: each can be skipped; Enter takes the Windows user name' {
  $c = New-Case 'skip'
  $r = Run-Setup $c '' "`r`n`r`n-`r`n"
  Ok ($r.Code -eq 0 -and (Read "$($c.Cfg)\.env") -notmatch 'PINE_ISLAND_NAME|YASB_WEATHER_LOCATION') 'skipped: nothing written'
  $r = Run-Setup $c '' "`r`n`r`n`r`n"
  Ok ($r.Code -eq 0 -and (Read "$($c.Cfg)\.env") -match "PINE_ISLAND_NAME='tester'") 'Enter: the user name'
}

Test 'no yasbc: installs, and says the Bar was not started' {
  $c = New-Case 'noyasbc'
  $r = Run-Setup $c '-NonInteractive -Yasbc pine-no-such-yasbc'
  Ok ($r.Code -eq 0 -and $r.Out -match 'yasbc is not on PATH' -and (Test-Path "$($c.Cfg)\config.yaml")) 'warns'
}

Test 'release without island.exe fails before touching anything' {
  $c = New-Case 'noexe'; Seed-Own $c
  Remove-Item "$($c.Src)\island.exe"
  $r = Run-Setup $c
  Ok ($r.Code -ne 0 -and $r.Out -match 'No island.exe') 'fails and says why'
  Ok ((Read "$($c.Cfg)\config.yaml") -eq $Own -and -not (Test-Path $c.Dir)) 'nothing changed'
}

Test 'a wrong -IslandExe fails before touching anything' {
  $c = New-Case 'badexe'; Seed-Own $c
  $r = Run-Setup $c '-NonInteractive -IslandExe nope.exe'
  Ok ($r.Code -ne 0 -and $r.Out -match 'No Island app at nope.exe') 'fails and says why'
  Ok ((Read "$($c.Cfg)\config.yaml") -eq $Own -and (Backups $c).Count -eq 0 -and -not (Test-Path $c.Dir)) 'nothing changed'
}

Test 'checkout: links the Bar, builds with cargo, and -Uninstall restores the earlier config' {
  $c = New-Case 'checkout' -Checkout; Seed-Own $c
  $bin = Join-Path $Root 'checkout\bin'
  Write-File "$bin\cargo.cmd" ("@echo off`r`necho %*>`"%~dp0cargo.txt`"`r`nif not exist target\release mkdir target\release`r`n" +
    "echo built>target\release\island.exe`r`n")
  $r = Run-Setup $c '-NonInteractive -LinkType HardLink' '' $bin
  Ok ($r.Code -eq 0) "exits 0 $(if ($r.Code) { $r.Out })"
  Ok ((Read "$bin\cargo.txt") -match 'build --release -p island') 'cargo build ran'
  Ok ((Read "$($c.Dir)\island.exe") -match 'built') 'the built exe is installed'
  Ok (@(& fsutil hardlink list "$($c.Cfg)\config.yaml" | Where-Object { $_.Trim() }).Count -eq 2) 'config.yaml is linked'
  Ok (-not (Test-Path "$($c.Dir)\installed.json")) 'no installed.json for a checkout'
  $source = (Get-FileHash "$($c.Src)\bar\config.yaml").Hash
  # A newer backup of an older Pine Island config is not "what was there before".
  Write-File "$($c.Cfg).backup-29990101-000000\config.yaml" "# Pine Island: the Bar. Installed by bar\install.ps1.`r`n"
  $r = Run-Setup $c '-Uninstall'
  Ok ($r.Code -eq 0 -and (Read "$($c.Cfg)\config.yaml") -eq $Own) 'the earlier config is back'
  Ok ((Get-FileHash "$($c.Src)\bar\config.yaml").Hash -eq $source) 'the checkout file was not written through'
  Ok ((Backups $c).Count -eq 2) 'links were not backed up as edits'
}

Test 'the real Run key was never touched' {
  Ok ((Run-Value $RealRun) -eq $RealBefore) 'HKCU Run\PineIsland is what it was'
}

Stop-Yasb
Start-Sleep -Milliseconds 200
Remove-Item -LiteralPath $Root -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $TestHive -Recurse -Force -ErrorAction SilentlyContinue
Write-Host ''
Write-Host "$script:pass passed, $script:fail failed"
if ($script:fail -gt 0) { exit 1 }
