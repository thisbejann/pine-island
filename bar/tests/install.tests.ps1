# Integration + adversarial tests for bar\install.ps1.
# Runs the real script, end to end, as a child process against throw-away fake config folders.
# Usage: powershell -NoProfile -File bar\tests\install.tests.ps1
$ErrorActionPreference = 'Stop'
$Repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..'))
$Install = Join-Path $Repo 'bar\install.ps1'
$Root = Join-Path ([IO.Path]::GetTempPath()) ("pine island tests " + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $Root | Out-Null

$script:fail = 0; $script:pass = 0
$FakeKey = 'FAKEKEY-0123456789abcdef'

function Ok([bool]$cond, [string]$msg) {
  if ($cond) { $script:pass++; Write-Host "  ok   $msg" }
  else { $script:fail++; Write-Host "  FAIL $msg" -ForegroundColor Red }
}
function Test([string]$name, [scriptblock]$body) {
  Write-Host $name
  try { & $body } catch { $script:fail++; Write-Host "  FAIL threw: $($_.Exception.Message)" -ForegroundColor Red }
}
function New-Case([string]$name) {
  $d = Join-Path $Root $name
  New-Item -ItemType Directory -Path $d | Out-Null
  $d
}
function Seed-Config([string]$dir, [string]$key = $FakeKey, [string]$marker = 'old-config') {
  New-Item -ItemType Directory -Path $dir -Force | Out-Null
  # Never write through an existing (hard) link: that would rewrite the repo's own files.
  foreach ($n in 'config.yaml', 'styles.css') { if (Test-Path -LiteralPath (Join-Path $dir $n)) { Remove-Item -LiteralPath (Join-Path $dir $n) -Force } }
  $keyLine = if ($key) { "      api_key: $key" } else { '      # no key here' }
  [IO.File]::WriteAllText((Join-Path $dir 'config.yaml'), "# $marker`r`nwidgets:`r`n  weather:`r`n    type: `"yasb.weather.WeatherWidget`"`r`n    options:`r`n$keyLine`r`n")
  [IO.File]::WriteAllText((Join-Path $dir 'styles.css'), "/* $marker */`r`n")
}
# Runs install.ps1 in a separate powershell; returns @{ Code; Out }
function Run-Install([string]$cfg, [string]$mode = 'Auto', [string]$cwd = $Root, [string]$script = $Install, [string]$extra = '-SkipIsland') {
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = 'powershell.exe'
  $psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$script`" -ConfigDir `"$cfg`" -LinkType $mode $extra"
  $psi.WorkingDirectory = $cwd
  $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true; $psi.UseShellExecute = $false
  $p = [Diagnostics.Process]::Start($psi)
  $out = $p.StandardOutput.ReadToEnd() + $p.StandardError.ReadToEnd()
  $p.WaitForExit()
  @{ Code = $p.ExitCode; Out = $out }
}
function Backups([string]$cfg) {
  @(Get-ChildItem -LiteralPath (Split-Path $cfg) -Directory -Filter ((Split-Path $cfg -Leaf) + '.backup-*') -ErrorAction SilentlyContinue)
}
# A throw-away copy of the bar folder under $Root, so hard links stay on one drive (CI keeps the repo on D:, temp on C:).
function New-RepoCopy([string]$name) {
  $d = Join-Path (New-Case $name) 'repo\bar'; New-Item -ItemType Directory -Path $d -Force | Out-Null
  Copy-Item "$Repo\bar\install.ps1", "$Repo\bar\config.yaml", "$Repo\bar\styles.css" $d
  $d
}
function Read([string]$p) { [IO.File]::ReadAllText($p) }
function Is-Linked([string]$p, [string]$src) {
  $i = Get-Item -LiteralPath $p -Force
  if ($i.Attributes -band [IO.FileAttributes]::ReparsePoint) { return (@($i.Target) -contains $src) }
  $n = & fsutil hardlink list $p
  return (@($n | ForEach-Object { $_.Trim() }) -contains ($src.Substring(2)))
}
# The text after "NAME=" in .env, as written (quotes included).
function Env-Text([string]$cfg, [string]$name = 'YASB_WEATHER_API_KEY') {
  $m = [regex]::Match((Read (Join-Path $cfg '.env')), "(?m)^$name=(.*?)\r?$")
  if ($m.Success) { $m.Groups[1].Value } else { $null }
}

# The old config as Pine Island (or a user) had it: name chip label and weather city, each as raw YAML.
function Seed-Personal([string]$dir, [string]$label = '"<span class=''dot''>\uf111</span> Testname"',
  [string]$location = '"Testville, Nowhereland"') {
  Seed-Config $dir
  $f = Join-Path $dir 'config.yaml'
  [IO.File]::WriteAllText($f, (Read $f) + "      location: $location`r`n  name:`r`n    type: `"yasb.power_menu.PowerMenuWidget`"`r`n    options:`r`n      label: $label`r`n")
}
# What YASB sees: the .env file read by python-dotenv, the library YASB loads it with.
$Python = Get-Command python -ErrorAction SilentlyContinue
$HasDotenv = $false
if ($Python) {
  $ErrorActionPreference = 'Continue'; & python -c 'import dotenv' 2>$null; $HasDotenv = ($LASTEXITCODE -eq 0); $ErrorActionPreference = 'Stop'
}
if (-not $HasDotenv -and $env:CI) { Write-Host 'FAIL: CI must have python-dotenv'; exit 1 }
if (-not $HasDotenv) { Write-Host 'note: python-dotenv unavailable; the dotenv read-back checks are skipped' }
function Read-Dotenv([string]$cfg) {
  # ensure_ascii keeps the pipe to PowerShell free of code-page damage.
  $json = & python -c 'import json,sys; from dotenv import dotenv_values; print(json.dumps(dotenv_values(sys.argv[1])))' (Join-Path $cfg '.env')
  $json | ConvertFrom-Json
}

# Symlinks need Developer Mode or elevation. CI has them; a plain local shell may not.
$probe = Join-Path $Root 'probe'; New-Item -ItemType Directory -Path $probe | Out-Null
[IO.File]::WriteAllText("$probe\a", 'x')
$CanSymlink = $true
try { New-Item -ItemType SymbolicLink -Path "$probe\l" -Target "$probe\a" | Out-Null } catch { $CanSymlink = $false }
if (-not $CanSymlink -and $env:CI) { Write-Host 'FAIL: CI must be able to create symlinks'; exit 1 }
if (-not $CanSymlink) { Write-Host 'note: symlinks unavailable here; using the hard-link path for the install tests' }
$Mode = if ($CanSymlink) { 'Symlink' } else { 'HardLink' }
$SrcCfg = Join-Path $Repo 'bar\config.yaml'; $SrcCss = Join-Path $Repo 'bar\styles.css'
$HashCfg = (Get-FileHash $SrcCfg).Hash; $HashCss = (Get-FileHash $SrcCss).Hash

Test 'fresh install over an existing config' {
  $c = Join-Path (New-Case 'fresh') 'yasb'; Seed-Config $c
  $r = Run-Install $c $Mode
  Ok ($r.Code -eq 0) 'exits 0'
  Ok (Is-Linked "$c\config.yaml" $SrcCfg) 'config.yaml linked to the repo'
  Ok (Is-Linked "$c\styles.css" $SrcCss) 'styles.css linked to the repo'
  $b = Backups $c
  Ok ($b.Count -eq 1) 'exactly one backup'
  Ok ((Read "$($b[0].FullName)\config.yaml") -match 'old-config') 'backup holds the old config'
  Ok ((Read "$($b[0].FullName)\styles.css") -match 'old-config') 'backup holds the old stylesheet'
  Ok ((Env-Text $c) -eq $FakeKey) '.env holds the key from the old config'
  Ok (-not ($r.Out -match [regex]::Escape($FakeKey))) 'the key is never printed'
  Ok ((Read "$c\config.yaml") -notmatch [regex]::Escape($FakeKey)) 'installed config holds no key'
}

Test 're-running three times never touches the backup' {
  $c = Join-Path (New-Case 'rerun') 'yasb'; Seed-Config $c
  Run-Install $c $Mode | Out-Null
  $b1 = (Backups $c)[0].FullName
  $before = Read "$b1\config.yaml"
  1..3 | ForEach-Object { $r = Run-Install $c $Mode; Ok ($r.Code -eq 0) "re-run $_ exits 0" }
  Ok ((Backups $c).Count -eq 1) 'still exactly one backup'
  Ok ((Read "$b1\config.yaml") -eq $before -and $before -match 'old-config') 'backup content unchanged and still the original'
  Ok ((Env-Text $c) -eq $FakeKey) '.env key unchanged'
  Ok ((Run-Install $c $Mode).Out -match 'Already installed') 'reports already installed'
}

Test 'user swaps in a new real config later: new backup, old backup kept' {
  $c = Join-Path (New-Case 'swap') 'yasb'; Seed-Config $c
  Run-Install $c $Mode | Out-Null
  Remove-Item "$c\config.yaml" -Force; Seed-Config $c $null 'second-config'
  Run-Install $c $Mode | Out-Null
  $b = Backups $c
  Ok ($b.Count -eq 2) 'a second backup is made'
  Ok (@($b | Where-Object { (Read "$($_.FullName)\config.yaml") -match 'old-config' }).Count -eq 1) 'first backup still holds the original'
  Ok (@($b | Where-Object { (Read "$($_.FullName)\config.yaml") -match 'second-config' }).Count -eq 1) 'second backup holds the swapped config'
  Ok ((Env-Text $c) -eq $FakeKey) 'the key is kept when the new config has none'
}

Test 'backup name already taken (stale backup)' {
  $c = Join-Path (New-Case 'stale') 'yasb'; Seed-Config $c
  Run-Install $c $Mode | Out-Null
  $first = (Backups $c)[0]
  Remove-Item "$c\config.yaml" -Force; Seed-Config $c $null 'again'
  # Make the next timestamp collide with the first backup by renaming to a name for "now".
  Run-Install $c $Mode | Out-Null
  Ok ((Backups $c).Count -eq 2) 'two distinct backups'
  Ok ((Read "$($first.FullName)\config.yaml") -match 'old-config') 'the first backup was not overwritten'
  # Pre-create backups for every second in the next few seconds, then install.
  $c2 = Join-Path (New-Case 'stale2') 'yasb'; Seed-Config $c2
  0..20 | ForEach-Object {
    $n = "$c2.backup-" + (Get-Date).AddSeconds($_).ToString('yyyyMMdd-HHmmss')
    New-Item -ItemType Directory -Path $n | Out-Null; [IO.File]::WriteAllText("$n\config.yaml", 'STALE')
  }
  $r = Run-Install $c2 $Mode
  Ok ($r.Code -eq 0) 'install succeeds with colliding backup names'
  Ok ((Backups $c2).Count -eq 22) 'a new unique backup was added'
  Ok (@(Backups $c2 | Where-Object { (Read "$($_.FullName)\config.yaml") -match 'old-config' }).Count -eq 1) 'real backup holds the old config'
  Ok (@(Backups $c2 | Where-Object { (Read "$($_.FullName)\config.yaml") -eq 'STALE' }).Count -eq 21) 'stale backups untouched'
}

Test 'config folder missing entirely' {
  $c = Join-Path (Join-Path (New-Case 'missing') 'deep') 'yasb'
  $r = Run-Install $c $Mode
  Ok ($r.Code -eq 0) 'exits 0'
  Ok (Is-Linked "$c\config.yaml" $SrcCfg) 'config linked'
  Ok ((Backups $c).Count -eq 0) 'no backup of nothing'
  Ok (Test-Path "$c\.env") '.env created'
  Ok ($r.Out -match 'No weather API key') 'warns that the key is missing'
}

Test 'old config without an api_key' {
  $c = Join-Path (New-Case 'nokey') 'yasb'; Seed-Config $c $null
  $r = Run-Install $c $Mode
  Ok ($r.Code -eq 0) 'exits 0'
  Ok ((Backups $c).Count -eq 1) 'still backed up'
  Ok ([string]::IsNullOrEmpty((Env-Text $c))) '.env key is empty'
  Ok ($r.Out -match 'No weather API key') 'warns'
}

Test 'old config already reads the key from the environment' {
  $c = Join-Path (New-Case 'envref') 'yasb'; Seed-Config $c '"$env:YASB_WEATHER_API_KEY"'
  $r = Run-Install $c $Mode
  Ok ([string]::IsNullOrEmpty((Env-Text $c))) 'the placeholder is not copied in as a key'
}

Test 'only the weather widget api_key is taken, quoted # kept' {
  $c = Join-Path (New-Case 'otherkey') 'yasb'; New-Item -ItemType Directory -Path $c | Out-Null
  $cfg = "widgets:`r`n  ai_chat:`r`n    type: `"yasb.ai_chat.AiChatWidget`"`r`n    options:`r`n      api_key: `"OTHER-WIDGET-KEY`"`r`n" +
    "  weather:`r`n    type: 'yasb.weather.WeatherWidget'  # weather`r`n    options:`r`n      api_key: `"ab#cd-$FakeKey`"  # quoted`r`n"
  [IO.File]::WriteAllText("$c\config.yaml", $cfg); [IO.File]::WriteAllText("$c\styles.css", '/* x */')
  $r = Run-Install $c $Mode
  Ok ($r.Code -eq 0) 'exits 0'
  Ok ((Env-Text $c) -eq "ab#cd-$FakeKey") '.env holds the weather key, whole, not the other widget key'
  Ok (-not ($r.Out -match 'OTHER-WIDGET-KEY|ab#cd')) 'no key printed'
}

Test 'a key already in .env wins and survives' {
  $c = Join-Path (New-Case 'envwins') 'yasb'; Seed-Config $c
  [IO.File]::WriteAllText("$c\.env", "OTHER=1`r`nYASB_WEATHER_API_KEY=ENVKEY-777`r`n")
  Run-Install $c $Mode | Out-Null
  Ok ((Env-Text $c) -eq 'ENVKEY-777') 'existing key kept'
  Ok ((Read "$c\.env") -match 'OTHER=1') 'other variables kept'
}

Test 'a deleted .env is restored from the backup' {
  $c = Join-Path (New-Case 'restore') 'yasb'; Seed-Config $c
  Run-Install $c $Mode | Out-Null
  Remove-Item "$c\.env" -Force
  Run-Install $c $Mode | Out-Null
  Ok ((Env-Text $c) -eq $FakeKey) 'key recovered from the backup'
}

Test '.env has no byte-order mark' {
  $c = Join-Path (New-Case 'bom') 'yasb'; Seed-Config $c
  Run-Install $c $Mode | Out-Null
  $bytes = [IO.File]::ReadAllBytes("$c\.env")
  Ok (-not ($bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB)) 'no BOM'
}

Test 'existing symlink pointing somewhere else' {
  if (-not $CanSymlink) { Write-Host '  skip (no symlinks here)'; return }
  $c = Join-Path (New-Case 'foreignlink') 'yasb'; New-Item -ItemType Directory -Path $c | Out-Null
  $elsewhere = Join-Path $Root 'elsewhere.yaml'; [IO.File]::WriteAllText($elsewhere, "# foreign`r`n    type: yasb.weather.WeatherWidget`r`n    options:`r`n      api_key: $FakeKey`r`n")
  New-Item -ItemType SymbolicLink -Path "$c\config.yaml" -Target $elsewhere | Out-Null
  [IO.File]::WriteAllText("$c\styles.css", '/* foreign css */')
  $r = Run-Install $c 'Symlink'
  Ok ($r.Code -eq 0) 'exits 0'
  Ok (Is-Linked "$c\config.yaml" $SrcCfg) 'link retargeted to the repo'
  $b = (Backups $c)[0].FullName
  Ok (-not ((Get-Item "$b\config.yaml" -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) 'backup holds a real file, not a link'
  Ok ((Read "$b\config.yaml") -match 'foreign') 'backup holds the foreign link target content'
  Ok ((Read $elsewhere) -match 'foreign') 'the foreign target itself is untouched'
}

Test 'a dangling symlink (repo moved or deleted) is replaced' {
  if (-not $CanSymlink) { Write-Host '  skip (no symlinks here)'; return }
  $c = Join-Path (New-Case 'dangling') 'yasb'; New-Item -ItemType Directory -Path $c | Out-Null
  $gone = Join-Path $Root 'old repo\config.yaml'; New-Item -ItemType Directory -Path (Split-Path $gone) | Out-Null
  [IO.File]::WriteAllText($gone, 'x'); New-Item -ItemType SymbolicLink -Path "$c\config.yaml" -Target $gone | Out-Null
  Remove-Item -LiteralPath (Split-Path $gone) -Recurse -Force
  [IO.File]::WriteAllText("$c\styles.css", '/* user css */')
  $r = Run-Install $c 'Symlink'
  Ok ($r.Code -eq 0) "exits 0 $(if ($r.Code) { $r.Out })"
  Ok (Is-Linked "$c\config.yaml" $SrcCfg) 'config.yaml relinked to the repo'
  Ok (-not (Test-Path "$c\config.yaml.pine-old")) 'no leftovers'
  $r2 = Run-Install $c 'Symlink'
  Ok ($r2.Out -match 'Already installed') 'then idempotent'
}

Test 'read-only config and stylesheet' {
  $c = Join-Path (New-Case 'readonly') 'yasb'; Seed-Config $c
  (Get-Item "$c\config.yaml").IsReadOnly = $true; (Get-Item "$c\styles.css").IsReadOnly = $true
  $r = Run-Install $c $Mode
  Ok ($r.Code -eq 0) 'exits 0'
  Ok (Is-Linked "$c\config.yaml" $SrcCfg) 'replaced despite read-only'
  Ok ((Read "$((Backups $c)[0].FullName)\config.yaml") -match 'old-config') 'backup is intact'
  Ok (-not (Get-Item "$((Backups $c)[0].FullName)\config.yaml").IsReadOnly) 'backup is not read-only'
}

Test 'read-only .env' {
  $c = Join-Path (New-Case 'readonlyenv') 'yasb'; Seed-Config $c
  [IO.File]::WriteAllText("$c\.env", 'YASB_WEATHER_API_KEY='); (Get-Item "$c\.env").IsReadOnly = $true
  $r = Run-Install $c $Mode
  Ok ($r.Code -eq 0 -and (Env-Text $c) -eq $FakeKey) 'key written into a read-only .env'
}

Test 'paths with spaces, run from another working directory' {
  $base = New-Case 'sp ace s'
  $copy = Join-Path $base 'my repo\bar'; New-Item -ItemType Directory -Path $copy -Force | Out-Null
  Copy-Item "$Repo\bar\install.ps1", "$Repo\bar\config.yaml", "$Repo\bar\styles.css" $copy
  $c = Join-Path $base 'my config\yasb dir'; Seed-Config $c
  $elsewhere = Join-Path $base 'some where else'; New-Item -ItemType Directory -Path $elsewhere | Out-Null
  $r = Run-Install $c $Mode $elsewhere (Join-Path $copy 'install.ps1')
  Ok ($r.Code -eq 0) 'exits 0'
  Ok (Is-Linked "$c\config.yaml" (Join-Path $copy 'config.yaml')) 'linked to the copied repo, not the cwd'
  Ok ((Env-Text $c) -eq $FakeKey) '.env written'
  $r2 = Run-Install $c $Mode $elsewhere (Join-Path $copy 'install.ps1')
  Ok ($r2.Out -match 'Already installed') 'idempotent with spaces too'
}

Test 'a relative ConfigDir resolves against the PowerShell location' {
  $base = New-Case 'relative'; $c = Join-Path $base 'yasb'; Seed-Config $c
  # Set-Location moves PowerShell's location but not the process folder, as in an open session after cd.
  $cmd = "Set-Location -LiteralPath '$base'; & '$Install' -ConfigDir '.\yasb' -LinkType $Mode -SkipIsland; exit `$LASTEXITCODE"
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = 'powershell.exe'; $psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -Command `"$cmd`""
  $psi.WorkingDirectory = $Root; $psi.UseShellExecute = $false; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
  $p = [Diagnostics.Process]::Start($psi); $out = $p.StandardOutput.ReadToEnd() + $p.StandardError.ReadToEnd(); $p.WaitForExit()
  Ok ($p.ExitCode -eq 0) "exits 0 $(if ($p.ExitCode) { $out })"
  Ok (Is-Linked "$c\config.yaml" $SrcCfg) 'installed into <location>\yasb'
  Ok (-not (Test-Path (Join-Path $Root 'yasb'))) 'nothing made under the process folder'
}

Test 'the install is interrupted-safe: a mismatching repo file stops before changes' {
  $base = New-Case 'norepo'; $copy = Join-Path $base 'bar'; New-Item -ItemType Directory -Path $copy | Out-Null
  Copy-Item "$Repo\bar\install.ps1", "$Repo\bar\config.yaml" $copy   # styles.css deliberately missing
  $c = Join-Path $base 'yasb'; Seed-Config $c
  $r = Run-Install $c $Mode $Root (Join-Path $copy 'install.ps1')
  Ok ($r.Code -ne 0) 'fails'
  Ok ((Read "$c\config.yaml") -match 'old-config') 'old config untouched'
  Ok ((Backups $c).Count -eq 0) 'no half-made backup'
}

Test 'hard-link fallback is idempotent' {
  $rc = New-RepoCopy 'hard'; $inst = Join-Path $rc 'install.ps1'
  $c = Join-Path (Split-Path (Split-Path $rc)) 'yasb'; Seed-Config $c
  Run-Install $c 'HardLink' $Root $inst | Out-Null
  Ok (Is-Linked "$c\config.yaml" (Join-Path $rc 'config.yaml')) 'hard-linked'
  Run-Install $c 'HardLink' $Root $inst | Out-Null; Run-Install $c 'HardLink' $Root $inst | Out-Null
  Ok ((Backups $c).Count -eq 1) 'one backup after three runs'
  Ok ((Run-Install $c 'HardLink' $Root $inst).Out -match 'Already installed') 'recognised as installed'
}

Test 'a link that cannot be made leaves the old config in place' {
  # Hard links cannot cross drives; when the temp folder and the repo are on different drives this is a real failure.
  $other = [IO.Path]::GetPathRoot($Root) -ne [IO.Path]::GetPathRoot($Repo)
  if (-not $other) { Write-Host '  skip (repo and temp share a drive)'; return }
  $c = Join-Path (New-Case 'xdrive') 'yasb'; Seed-Config $c
  $r = Run-Install $c 'HardLink'
  Ok ($r.Code -ne 0) 'fails loudly'
  Ok ((Read "$c\config.yaml") -match 'old-config' -and (Read "$c\styles.css") -match 'old-config') 'old config and stylesheet still in place'
  Ok ((Backups $c).Count -eq 1) 'and backed up'
  Ok (-not (Test-Path "$c\config.yaml.pine-old")) 'no leftovers'
}
Test 'a hard link broken by git or an editor is healed without a pointless backup' {
  $rc = New-RepoCopy 'broken'; $inst = Join-Path $rc 'install.ps1'
  $c = Join-Path (Split-Path (Split-Path $rc)) 'yasb'; Seed-Config $c
  Run-Install $c 'HardLink' $Root $inst | Out-Null
  # Replace the linked file with an identical independent copy, as a git checkout would.
  $bytes = [IO.File]::ReadAllBytes("$c\config.yaml"); Remove-Item "$c\config.yaml" -Force; [IO.File]::WriteAllBytes("$c\config.yaml", $bytes)
  Ok (-not (Is-Linked "$c\config.yaml" (Join-Path $rc 'config.yaml'))) 'link is broken'
  $r = Run-Install $c 'HardLink' $Root $inst
  Ok ($r.Code -eq 0 -and (Is-Linked "$c\config.yaml" (Join-Path $rc 'config.yaml'))) 'link restored'
  Ok ((Backups $c).Count -eq 1) 'no extra backup of an identical copy'
}

# ---------------------------------------------------------------- name and city
Test 'personal: .env gains the name and the city from the old config, nothing is printed' {
  $c = Join-Path (New-Case 'personal') 'yasb'; Seed-Personal $c
  $r = Run-Install $c $Mode
  Ok ($r.Code -eq 0) 'exits 0'
  Ok ((Env-Text $c 'PINE_ISLAND_NAME') -ceq "'Testname'") '.env holds the name'
  Ok ((Env-Text $c 'YASB_WEATHER_LOCATION') -ceq "'Testville, Nowhereland'") '.env holds the city, quoted'
  Ok ((Env-Text $c) -eq $FakeKey) 'and the key as before'
  Ok ($r.Out -notmatch "Testname|Testville|Nowhereland|$FakeKey") 'no value is printed'
  Ok ($r.Out -match 'Wrote PINE_ISLAND_NAME' -and $r.Out -match 'Wrote YASB_WEATHER_LOCATION') 'names what it wrote'
  $before = Read "$c\.env"
  $r2 = Run-Install $c $Mode
  Ok ((Read "$c\.env") -ceq $before -and $r2.Out -notmatch 'Wrote |WARNING') 're-running writes and warns nothing'
  if ($HasDotenv) {
    $d = Read-Dotenv $c
    Ok ($d.PINE_ISLAND_NAME -ceq 'Testname' -and $d.YASB_WEATHER_LOCATION -ceq 'Testville, Nowhereland') 'dotenv reads them back'
  }
}

Test 'personal: values already in .env are kept' {
  $c = Join-Path (New-Case 'personalkept') 'yasb'; Seed-Personal $c
  $mine = "OTHER=1`r`nPINE_ISLAND_NAME=Keptname`r`nexport YASB_WEATHER_LOCATION=`"Kept City`"`r`n"
  [IO.File]::WriteAllText("$c\.env", $mine)
  $r = Run-Install $c $Mode
  Ok ((Read "$c\.env").StartsWith($mine)) 'every existing line is untouched'
  Ok ((Env-Text $c) -eq $FakeKey) 'the missing key is still added'
  Ok ($r.Out -notmatch 'Keptname|Kept City|Testname|Testville') 'no value is printed'
}

Test 'personal: an empty value in .env counts as missing' {
  $c = Join-Path (New-Case 'personalempty') 'yasb'; Seed-Personal $c
  [IO.File]::WriteAllText("$c\.env", "PINE_ISLAND_NAME=`r`nYASB_WEATHER_LOCATION=''`r`n")
  Run-Install $c $Mode | Out-Null
  Ok ((Env-Text $c 'PINE_ISLAND_NAME') -ceq "'Testname'" -and (Env-Text $c 'YASB_WEATHER_LOCATION') -ceq "'Testville, Nowhereland'") 'both filled'
  Ok ([regex]::Matches((Read "$c\.env"), 'PINE_ISLAND_NAME|YASB_WEATHER_LOCATION').Count -eq 2) 'in place, no duplicate lines'
}

Test 'personal: recovered from a backup when the live config already reads the environment' {
  # The owner's case: config.yaml is linked into the checkout and a pull brought the new content.
  $rc = New-RepoCopy 'pulled'; $inst = Join-Path $rc 'install.ps1'
  $c = Join-Path (Split-Path (Split-Path $rc)) 'yasb'; Seed-Personal "$c.backup-20260101-000000"; New-Item -ItemType Directory -Path $c | Out-Null
  $how = if ($CanSymlink) { 'SymbolicLink' } else { 'HardLink' }
  foreach ($n in 'config.yaml', 'styles.css') { New-Item -ItemType $how -Path (Join-Path $c $n) -Target (Join-Path $rc $n) | Out-Null }
  $r = Run-Install $c $Mode $Root $inst
  Ok ($r.Code -eq 0) 'exits 0'
  Ok ((Env-Text $c 'PINE_ISLAND_NAME') -ceq "'Testname'" -and (Env-Text $c 'YASB_WEATHER_LOCATION') -ceq "'Testville, Nowhereland'") 'taken from the backup'
  Ok ($r.Out -match 'backup-20260101-000000') 'says which file it came from'
}

Test 'personal: a backup of another config gives no city (it may not be what the Bar showed)' {
  $rc = New-RepoCopy 'foreign-backup'; $inst = Join-Path $rc 'install.ps1'
  $c = Join-Path (Split-Path (Split-Path $rc)) 'yasb'
  New-Item -ItemType Directory -Path $c | Out-Null; Copy-Item "$rc\config.yaml", "$rc\styles.css" $c
  Seed-Personal "$c.backup-20260101-000000" '"\uf011"' '"Othertown"'
  $r = Run-Install $c 'HardLink' $Root $inst
  Ok ($r.Code -eq 0 -and (Read "$c\.env") -notmatch 'YASB_WEATHER_LOCATION') 'city not written'
  Ok ($r.Out -match 'YASB_WEATHER_LOCATION=') 'warns instead'
  Ok ((Env-Text $c) -eq $FakeKey) 'the key is still recovered from it, as before'
}

Test 'personal: an earlier power button does not hide the name chip' {
  $c = Join-Path (New-Case 'twobuttons') 'yasb'; Seed-Personal $c
  $f = "$c\config.yaml"
  [IO.File]::WriteAllText($f, "widgets:`r`n  power:`r`n    type: `"yasb.power_menu.PowerMenuWidget`"`r`n    options:`r`n      label: `"\uf011`"`r`n" + ((Read $f) -replace '(?m)^widgets:\r\n', ''))
  Run-Install $c $Mode | Out-Null
  Ok ((Env-Text $c 'PINE_ISLAND_NAME') -ceq "'Testname'") 'the name is found'
}

Test 'personal: the last assignment in .env is the one that counts, as for dotenv' {
  $c = Join-Path (New-Case 'lastwins') 'yasb'; Seed-Personal $c
  [IO.File]::WriteAllText("$c\.env", "PINE_ISLAND_NAME=Earlier`r`nPINE_ISLAND_NAME=`r`n")
  Run-Install $c $Mode | Out-Null
  Ok ((Env-Text $c 'PINE_ISLAND_NAME') -ceq "'Testname'") 'the effectively empty name is filled'
  Ok ([regex]::Matches((Read "$c\.env"), 'PINE_ISLAND_NAME').Count -eq 1) 'one line remains'
}

Test 'personal: a line dotenv reads as empty is filled, one it reads as a value is kept' {
  $lines = @(
    @{ Id = 'comment'; Text = ' # unset'; Empty = $true }
    @{ Id = 'quoted-comment'; Text = "'' # unset"; Empty = $true }
    @{ Id = 'dquoted-comment'; Text = '""  #x'; Empty = $true }
    @{ Id = 'hash-value'; Text = '#x'; Empty = $false }
    @{ Id = 'value-comment'; Text = 'Kept # home'; Empty = $false }
    @{ Id = 'quoted-hash'; Text = "'a # b' # c"; Empty = $false }
  )
  foreach ($l in $lines) {
    $c = Join-Path (New-Case "dotenv-$($l.Id)") 'yasb'; Seed-Personal $c
    [IO.File]::WriteAllText("$c\.env", "PINE_ISLAND_NAME=$($l.Text)`r`n")
    if ($HasDotenv) { Ok ([string]::IsNullOrEmpty((Read-Dotenv $c).PINE_ISLAND_NAME) -eq $l.Empty) "$($l.Id): dotenv agrees" }
    Run-Install $c $Mode | Out-Null
    $want = if ($l.Empty) { "'Testname'" } else { $l.Text }
    Ok ((Env-Text $c 'PINE_ISLAND_NAME') -ceq $want) "$($l.Id): $(if ($l.Empty) { 'filled' } else { 'kept' })"
  }
}

Test 'personal: nothing to recover warns by variable name and writes no value' {
  $rc = New-RepoCopy 'nothing'; $inst = Join-Path $rc 'install.ps1'
  $c = Join-Path (Split-Path (Split-Path $rc)) 'yasb'
  # The new config itself, and a stock-style backup: placeholders and a label that is not Pine Island's.
  New-Item -ItemType Directory -Path $c | Out-Null; Copy-Item "$rc\config.yaml", "$rc\styles.css" $c
  Seed-Personal "$c.backup-20260101-000000" '"\uf011 Power"' '"env"'
  $r = Run-Install $c 'HardLink' $Root $inst
  Ok ($r.Code -eq 0) 'exits 0'
  Ok ($r.Out -match 'PINE_ISLAND_NAME=' -and $r.Out -match 'YASB_WEATHER_LOCATION=') 'warns, naming both variables'
  Ok ((Read "$c\.env") -notmatch 'PINE_ISLAND_NAME|YASB_WEATHER_LOCATION') 'neither is written'
}

Test 'personal: awkward values survive dotenv, unreadable ones are not written' {
  $e = [string][char]0xE3
  $cases = @(
    @{ Id = 'apostrophe'; Label = '"<span class=''dot''>\uf111</span> O''Testy # 1"'; City = "'N''Testville, Nowhereland'"
       Name = "O'Testy # 1"; Place = "N'Testville, Nowhereland" }
    @{ Id = 'escapes'; Label = '"<span class=''dot''>\uf111</span> Jo\u00e3o \"T\""'; City = 'Testville City   # home'
       Name = "Jo${e}o `"T`""; Place = 'Testville City' }
    @{ Id = 'dollar'; Label = '''<span class="dot">x</span>  A$B  '''; City = '"Back\\slash, $5"'; Name = 'A$B'; Place = 'Back\slash, $5' }
    @{ Id = 'unclosed'; Label = '"<span class=''dot''>\uf111</span> Broken'; City = '"Broken'; Name = $null; Place = $null }
    @{ Id = 'unknown'; Label = '"<span class=''dot''>\uf111</span> A\x41"'; City = '${TEST_CITY}'; Name = $null; Place = $null }
    @{ Id = 'trailing'; Label = '''<span class="dot">x</span> Testname\'''; City = '''Testville\'''; Name = $null; Place = $null }
    @{ Id = 'markup'; Label = '"<span class=''dot''>\uf111</span> <b>Bold</b>"'; City = '"$env:OTHER"'; Name = $null; Place = $null }
    @{ Id = 'blank'; Label = '"<span class=''dot''>\uf111</span> "'; City = '""'; Name = $null; Place = $null }
  )
  foreach ($k in $cases) {
    $c = Join-Path (New-Case "awkward-$($k.Id)") 'yasb'; Seed-Personal $c $k.Label $k.City
    $r = Run-Install $c $Mode
    Ok ($r.Code -eq 0) "$($k.Id): exits 0"
    if ($null -eq $k.Name) {
      Ok ((Read "$c\.env") -notmatch 'PINE_ISLAND_NAME|YASB_WEATHER_LOCATION') "$($k.Id): nothing written"
      Ok ($r.Out -match 'PINE_ISLAND_NAME=' -and $r.Out -match 'YASB_WEATHER_LOCATION=') "$($k.Id): warns"
    } elseif ($HasDotenv) {
      $d = Read-Dotenv $c
      Ok ($d.PINE_ISLAND_NAME -ceq $k.Name) "$($k.Id): dotenv reads the name back exactly"
      Ok ($d.YASB_WEATHER_LOCATION -ceq $k.Place) "$($k.Id): dotenv reads the city back exactly"
    }
  }
}

# ---------------------------------------------------------------- Island app + Run key
# Never the real Run key: a throw-away key under HKCU, removed at the end.
$RealRun = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
function Run-Value([string]$key) {
  $p = Get-ItemProperty -LiteralPath $key -Name PineIsland -ErrorAction SilentlyContinue
  if ($p) { $p.PineIsland } else { $null }
}
$RealBefore = Run-Value $RealRun
$TestHive = 'HKCU:\Software\PineIslandTests-' + [Guid]::NewGuid().ToString('N').Substring(0, 8)
function New-IslandCase([string]$name, [string]$content = 'fake island v1') {
  $d = New-Case "isl-$name"
  $exe = Join-Path $d 'built island.exe'; [IO.File]::WriteAllText($exe, $content)
  @{ Cfg = (Join-Path $d 'yasb'); Exe = $exe; Dir = (Join-Path $d 'installed here'); Key = "$TestHive\$name\Run"
     Extra = $null }
}
function Island-Args($c) { "-IslandExe `"$($c.Exe)`" -IslandDir `"$($c.Dir)`" -RunKey `"$($c.Key)`" -NoStart" }
function Install-Island($c, [string]$more = '') { Run-Install $c.Cfg 'Auto' $Root $Install ((Island-Args $c) + " $more") }

Test 'island: install registers the app in the Run key and copies it' {
  $c = New-IslandCase 'run1'
  $r = Install-Island $c
  Ok ($r.Code -eq 0) "exit 0"
  Ok ((Run-Value $c.Key) -eq ('"' + (Join-Path $c.Dir 'island.exe') + '"')) 'Run value is the quoted installed path (spaces survive)'
  Ok ((Read (Join-Path $c.Dir 'island.exe')) -eq 'fake island v1') 'binary copied next to the data'
  Ok ((Test-Path (Join-Path $c.Cfg 'config.yaml'))) 'the Bar was installed too'
  Ok (-not (Test-Path "$($c.Dir)\island.exe.new")) 'no temp copy left'
}

Test 'island: re-running three times changes nothing' {
  $c = New-IslandCase 'run3'
  $r1 = Install-Island $c; $stamp = (Get-Item (Join-Path $c.Dir 'island.exe')).LastWriteTimeUtc
  $r2 = Install-Island $c; $r3 = Install-Island $c
  Ok ($r1.Code -eq 0 -and $r2.Code -eq 0 -and $r3.Code -eq 0) 'all three exit 0'
  Ok ($r3.Out -match 'already registered') 'the third run says it is already registered'
  Ok ((Get-Item (Join-Path $c.Dir 'island.exe')).LastWriteTimeUtc -eq $stamp) 'the identical binary is not copied again'
  Ok (@((Get-Item -LiteralPath $c.Key).Property).Count -eq 1) 'one Run value, not three'
  Ok ((Backups $c.Cfg).Count -eq 0) 'no backups from re-runs'
}

Test 'island: a stale path in the Run key is replaced' {
  $c = New-IslandCase 'stale'
  New-Item -Path $c.Key -Force | Out-Null
  Set-ItemProperty -LiteralPath $c.Key -Name PineIsland -Value 'C:\gone\old worktree\target\release\island.exe'
  Set-ItemProperty -LiteralPath $c.Key -Name Other -Value 'keep me'
  $r = Install-Island $c
  Ok ($r.Code -eq 0 -and (Run-Value $c.Key) -eq ('"' + (Join-Path $c.Dir 'island.exe') + '"')) 'stale entry overwritten'
  Ok ((Get-ItemProperty -LiteralPath $c.Key -Name Other).Other -eq 'keep me') 'a neighbour entry is not touched'
}

Test 'island: a newer build replaces the installed one' {
  $c = New-IslandCase 'newer'
  [void](Install-Island $c)
  [IO.File]::WriteAllText($c.Exe, 'fake island v2')
  $r = Install-Island $c
  Ok ($r.Code -eq 0 -and (Read (Join-Path $c.Dir 'island.exe')) -eq 'fake island v2') 'binary updated'
  Ok (@((Get-Item -LiteralPath $c.Key).Property).Count -eq 1) 'still one Run value'
}

Test 'island: no binary means a clear failure and no Run entry' {
  $c = New-IslandCase 'nobin'
  Remove-Item $c.Exe
  $r = Install-Island $c
  Ok ($r.Code -ne 0 -and $r.Out -match 'No Island app') 'fails and says why'
  Ok (-not (Test-Path -LiteralPath $c.Key)) 'nothing registered'
}

Test 'island: -SkipIsland leaves the Island app and the Run key alone' {
  $c = New-IslandCase 'skip'
  $r = Run-Install $c.Cfg 'Auto' $Root $Install ((Island-Args $c) + ' -SkipIsland')
  Ok ($r.Code -eq 0 -and -not (Test-Path -LiteralPath $c.Key) -and -not (Test-Path $c.Dir)) 'nothing registered or copied'
}

Test 'island: -Uninstall removes the entry and the app, twice is fine, the Bar stays' {
  $c = New-IslandCase 'un'
  [void](Install-Island $c)
  Set-ItemProperty -LiteralPath $c.Key -Name Other -Value 'keep me'
  $r = Install-Island $c '-Uninstall'
  Ok ($r.Code -eq 0 -and $null -eq (Run-Value $c.Key)) 'Run entry gone'
  Ok (-not (Test-Path (Join-Path $c.Dir 'island.exe'))) 'installed app gone'
  Ok ((Get-ItemProperty -LiteralPath $c.Key -Name Other).Other -eq 'keep me') 'neighbour entry kept'
  Ok (Test-Path (Join-Path $c.Cfg 'config.yaml')) 'the Bar files are untouched'
  $again = Install-Island $c '-Uninstall'
  Ok ($again.Code -eq 0) 'uninstalling when nothing is installed is fine'
  $back = Install-Island $c
  Ok ($back.Code -eq 0 -and $null -ne (Run-Value $c.Key)) 'install after uninstall works'
}

Test 'island: a running copy of the app is stopped before it is replaced' {
  $c = New-IslandCase 'running'
  New-Item -ItemType Directory -Path $c.Dir | Out-Null
  # A real program under the install name, so the script has a process to find and stop.
  $dst = Join-Path $c.Dir 'island.exe'
  Copy-Item "$env:WINDIR\System32\timeout.exe" $dst
  $p = Start-Process -FilePath $dst -ArgumentList '/t','60','/nobreak' -PassThru -WindowStyle Hidden
  Start-Sleep -Milliseconds 500
  [IO.File]::WriteAllText($c.Exe, 'fake island v3')
  $r = Install-Island $c
  $p.Refresh()
  Ok ($r.Code -eq 0 -and $p.HasExited) 'the old process was stopped'
  Ok ((Read $dst) -eq 'fake island v3') 'and the file replaced'
  if (-not $p.HasExited) { $p.Kill() }
}

Test 'island: the real Run key was never touched by the tests' {
  Ok ((Run-Value $RealRun) -eq $RealBefore) 'HKCU Run\PineIsland is what it was'
}

Test 'repo holds no secret' {
  $tracked = & git -C $Repo ls-files --cached --others --exclude-standard
  $hits = @()
  foreach ($f in $tracked) {
    $p = Join-Path $Repo $f
    if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { continue }
    if ($f -match '\.(png|jpg|gif|ico|woff2?)$' -or $f -like 'bar/tests/*') { continue }
    $t = [IO.File]::ReadAllText($p)
    if ($t -match $FakeKey) { $hits += $f }
    if ($f -like 'bar/*.yaml' -and $t -match '(?m)^\s*api_key:\s*(?!"\$env:)\S') { $hits += "$f (literal api_key)" }
  }
  Ok ($hits.Count -eq 0) ('no literal API key in tracked files' + $(if ($hits) { ': ' + ($hits -join ', ') }))
  $ignored = & git -C $Repo check-ignore 'bar/.env' '.env'
  Ok (@($ignored).Count -eq 2) '.env is gitignored'
}

Test "the tests left the repo files untouched" {
  Ok ((Get-FileHash $SrcCfg).Hash -eq $HashCfg -and (Get-FileHash $SrcCss).Hash -eq $HashCss) "config.yaml and styles.css unchanged (hard links must never be written through)"
}

Remove-Item -LiteralPath $Root -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $TestHive -Recurse -Force -ErrorAction SilentlyContinue
Write-Host ""
Write-Host "$script:pass passed, $script:fail failed"
if ($script:fail -gt 0) { exit 1 }
