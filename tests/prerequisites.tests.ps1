# Integration and adversarial tests for Setup's Prerequisites and Taskbar: the real setup.ps1 and the
# real elevated child (prerequisites.ps1, run unelevated). winget, the elevation, Windhawk and yasbc are
# stubs; the Windhawk store, the installed-programs list and the Run key are throw-away HKCU keys.
# Never the real winget, Windhawk, YASB or a UAC prompt.
# Usage: powershell -NoProfile -File tests\prerequisites.tests.ps1
$ErrorActionPreference = 'Stop'
$Repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$Id = [Guid]::NewGuid().ToString('N').Substring(0, 8)
# A space and an apostrophe: the child gets every path on a command line.
$Root = Join-Path ([IO.Path]::GetTempPath()) "pine o'brien tests $Id"
New-Item -ItemType Directory -Path $Root | Out-Null
$Hive = "HKCU:\Software\PineIslandPrereqTests-$Id"
$Styler = 'windows-11-taskbar-styler'; $Helper = 'taskbar-background-helper'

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
function Lines([string]$p) { @((Read $p) -split "`r?`n" | Where-Object { $_ }) }
function Write-File([string]$p, [string]$text) {
  New-Item -ItemType Directory -Path (Split-Path $p) -Force | Out-Null
  [IO.File]::WriteAllText($p, $text)
}

$WingetStub = @'
$dir = $PSScriptRoot
Add-Content -LiteralPath "$dir\winget.txt" -Value "$env:PINE_CHILD|$($args -join ' ')"
if ($args[0] -eq 'pin') {
  if ($args[1] -eq 'list') { if (Test-Path -LiteralPath "$dir\pinned") { 'YASB Reborn AmN.yasb 2.0.9 winget' } else { 'There are no pins configured.' } }
  else { Set-Content -LiteralPath "$dir\pinned" -Value x }
  exit 0
}
$id = $args[2]
if (Test-Path -LiteralPath "$dir\fail-$id") { exit ([int](Get-Content -LiteralPath "$dir\fail-$id")) }
$hive = Get-Content -LiteralPath "$dir\hive.txt"
function Add-Entry($key, $name, $version) {
  New-Item -Path "$hive\$key" -Force | Out-Null
  Set-ItemProperty -LiteralPath "$hive\$key" -Name DisplayName -Value $name
  Set-ItemProperty -LiteralPath "$hive\$key" -Name DisplayVersion -Value $version
}
if ($id -eq 'AmN.yasb') { Add-Entry yasb 'YASB Reborn' '2.0.9'; Copy-Item -LiteralPath "$dir\yasbc.template" -Destination "$dir\yasbc.cmd" }
if ($id -eq 'RamenSoftware.Windhawk') { Add-Entry Windhawk 'Windhawk v1.7.3' '1.7.3'; Copy-Item -LiteralPath "$dir\windhawk.template" -Destination "$dir\windhawk.cmd" }
exit 0
'@

# Stands in for Start-Process -Verb RunAs: counts the prompts, can decline, and marks what runs inside.
$ElevatorStub = @'
param([string]$Arguments)
Add-Content -LiteralPath "$PSScriptRoot\elevations.txt" -Value $Arguments
if (Test-Path -LiteralPath "$PSScriptRoot\decline") { throw 'The operation was canceled by the user.' }
$env:PINE_CHILD = '1'
try {
  if (Test-Path -LiteralPath "$PSScriptRoot\junk") {
    [IO.File]::WriteAllText([regex]::Match($Arguments, '-ResultFile "([^"]+)"').Groups[1].Value, 'not json {')
    $Arguments = '-NoProfile -Command exit'
  }
  Start-Process -FilePath "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" -ArgumentList $Arguments -NoNewWindow -PassThru
} finally { $env:PINE_CHILD = $null }
'@

# A PC: nothing installed until Install-All, the stubs' folder, and throw-away keys.
function New-Case([string]$name) {
  $d = Join-Path $Root $name
  $src = "$d\src"; $stub = "$d\stub"; $hive = "$Hive\$name"
  New-Item -ItemType Directory -Path "$src\bar", "$src\windhawk\settings", $stub -Force | Out-Null
  Copy-Item "$Repo\setup.ps1", "$Repo\prerequisites.ps1" $src
  Copy-Item "$Repo\bar\install.ps1", "$Repo\bar\config.yaml", "$Repo\bar\styles.css" "$src\bar"
  Copy-Item "$Repo\windhawk\apply.ps1" "$src\windhawk"
  Copy-Item "$Repo\windhawk\settings\*.json" "$src\windhawk\settings"
  Write-File "$src\island.exe" 'fake island'
  Write-File "$stub\winget.ps1" $WingetStub
  Write-File "$stub\elevate.ps1" $ElevatorStub
  Write-File "$stub\hive.txt" "$hive\Uninstall"
  Write-File "$stub\yasbc.template" ("@echo off`r`nif exist `"$d\yasb\config.yaml`" (echo %1 config>>`"%~dp0yasbc.txt`") else (echo %1 noconfig>>`"%~dp0yasbc.txt`")`r`nexit /b 0`r`n")
  # "The user installs the two mods in Windhawk."
  $mods = ($hive -replace ':', '') + '\Mods'
  Write-File "$stub\windhawk.template" ("@echo off`r`necho opened>>`"%~dp0windhawk.txt`"`r`nif exist `"%~dp0idle`" exit /b 0`r`n" +
    "reg add `"$mods\$Styler`" /v Disabled /t REG_DWORD /d 0 /f >nul`r`nreg add `"$mods\$Helper`" /v Disabled /t REG_DWORD /d 0 /f >nul`r`n")
  @{ Src = $src; Stub = $stub; Cfg = "$d\yasb"; Dir = "$d\island dir"; Run = "$hive\Run"; Uninstall = "$hive\Uninstall"; Mods = "$hive\Mods"
     Font = "No Such Font $Id" }
}
function Add-Program($c, [string]$key, [string]$name, [string]$version) {
  New-Item -Path "$($c.Uninstall)\$key" -Force | Out-Null
  Set-ItemProperty -LiteralPath "$($c.Uninstall)\$key" -Name DisplayName -Value $name
  Set-ItemProperty -LiteralPath "$($c.Uninstall)\$key" -Name DisplayVersion -Value $version
}
function Add-Yasb($c, [string]$version = '2.0.9') {
  Add-Program $c yasb 'YASB Reborn' $version
  Copy-Item -LiteralPath "$($c.Stub)\yasbc.template" -Destination "$($c.Stub)\yasbc.cmd"
}
function Add-Windhawk($c) { Copy-Item -LiteralPath "$($c.Stub)\windhawk.template" -Destination "$($c.Stub)\windhawk.cmd" }
function Set-Mod($c, [string]$mod, [string]$value) {
  New-Item -Path "$($c.Mods)\$mod\Settings" -Force | Out-Null
  Set-ItemProperty -LiteralPath "$($c.Mods)\$mod" -Name Disabled -Type DWord -Value 0
  Set-ItemProperty -LiteralPath "$($c.Mods)\$mod\Settings" -Name mine -Value $value
}
function Get-Mine($c, [string]$mod) {
  $p = Get-ItemProperty -LiteralPath "$($c.Mods)\$mod\Settings" -Name mine -ErrorAction SilentlyContinue
  if ($p) { $p.mine } else { $null }
}
# A PC that has everything, with the Taskbar settings already applied.
function Install-All($c) {
  Add-Yasb $c; Add-Windhawk $c; $c.Font = 'Arial'
  Set-Content -LiteralPath "$($c.Stub)\pinned" -Value x
  Set-Mod $c $Styler 'old'; Set-Mod $c $Helper 'old'
  $global:LASTEXITCODE = 0
  & "$Repo\windhawk\apply.ps1" -ModsKey $c.Mods -BackupDir "$($c.Stub)\preapply" 6>$null
  if ($LASTEXITCODE) { throw 'could not pre-apply' }
}

# Runs setup.ps1 in its own powershell. $Stdin is text, or a script that gets the process.
function Run-Setup($c, [string]$extra = '-NonInteractive', $Stdin = '') {
  Remove-Item "$($c.Stub)\winget.txt", "$($c.Stub)\elevations.txt", "$($c.Stub)\yasbc.txt", "$($c.Stub)\windhawk.txt" -ErrorAction SilentlyContinue
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe"
  $q = { param($s) '"' + $s + '"' }
  $psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -File $(& $q "$($c.Src)\setup.ps1") -ConfigDir $(& $q $c.Cfg) -IslandDir $(& $q $c.Dir) " +
    "-RunKey $(& $q $c.Run) -NoStart -YasbProcess pinenoyasb$Id -Yasbc $(& $q "$($c.Stub)\yasbc.cmd") -Winget $(& $q "$($c.Stub)\winget.ps1") " +
    "-Elevator $(& $q "$($c.Stub)\elevate.ps1") -ModsKey $(& $q $c.Mods) -UninstallKey $(& $q $c.Uninstall) -FontFamily $(& $q $c.Font) " +
    "-Windhawk $(& $q "$($c.Stub)\windhawk.cmd") $extra"
  $psi.WorkingDirectory = $Root
  $psi.UseShellExecute = $false
  $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
  $psi.EnvironmentVariables['PATH'] = "$env:WINDIR\System32;$env:WINDIR\System32\WindowsPowerShell\v1.0"
  $psi.EnvironmentVariables['USERNAME'] = 'tester'
  $psi.EnvironmentVariables.Remove('YASB_CONFIG_HOME')
  $p = [Diagnostics.Process]::Start($psi)
  $out = $p.StandardOutput.ReadToEndAsync(); $err = $p.StandardError.ReadToEndAsync()
  if ($Stdin -is [scriptblock]) { & $Stdin $p } else { $p.StandardInput.Write([string]$Stdin) }
  $p.StandardInput.Close()
  if (-not $p.WaitForExit(60000)) { $p.Kill(); throw 'setup.ps1 did not finish in 60 s (waiting on a prompt?)' }
  $winget = Lines "$($c.Stub)\winget.txt"
  @{ Code = $p.ExitCode; Out = $out.Result + $err.Result
     Installs = @($winget | Where-Object { $_ -match '\|install ' }); Pins = @($winget | Where-Object { $_ -match '\|pin add ' })
     Elevations = @(Lines "$($c.Stub)\elevations.txt").Count
     Yasbc = @(Lines "$($c.Stub)\yasbc.txt" | ForEach-Object { $_.Trim() }) -join ', ' }
}
function Why($r) { if ($r.Code) { $r.Out } }

try {
  Test 'a PC missing everything: one prompt, winget in the child, the pause, then the Bar' {
    $c = New-Case 'fresh'
    $r = Run-Setup $c '' {
      param($p)
      # Enter only once "the user" has installed the mods.
      for ($i = 0; $i -lt 300 -and -not (Test-Path -LiteralPath "$($c.Mods)\$Helper"); $i++) { Start-Sleep -Milliseconds 100 }
      $p.StandardInput.Write("`r`n")
    }
    Ok ($r.Code -eq 0) "exits 0 $(Why $r)"
    Ok ($r.Elevations -eq 1) "exactly one elevation (got $($r.Elevations))"
    Ok ($r.Installs.Count -eq 3 -and @($r.Installs | Where-Object { $_ -like '1|*' }).Count -eq 3) 'three installs, all in the child'
    foreach ($id in 'AmN.yasb', 'RamenSoftware.Windhawk', 'DEVCOM.JetBrainsMonoNerdFont') {
      Ok (@($r.Installs | Where-Object { $_ -match "install --id $([regex]::Escape($id)) --exact --source winget .*--accept-source-agreements --accept-package-agreements" }).Count -eq 1) "installs $id exactly"
    }
    Ok (@($r.Installs | Where-Object { $_ -match 'AmN\.yasb .*--version 2\.0\.9' }).Count -eq 1) 'YASB at 2.0.9'
    Ok ($r.Pins.Count -eq 1 -and $r.Pins[0] -like '|*' -and $r.Pins[0] -match '--version 2\.0\.9') "pinned once, by the unelevated parent (got $($r.Pins))"
    Ok ($r.Out -match 'Windows 11 Taskbar Styler' -and $r.Out -match 'Taskbar Background Helper' -and (Lines "$($c.Stub)\windhawk.txt").Count -eq 1) 'names both mods and opens Windhawk'
    Ok ((Get-ItemProperty -LiteralPath "$($c.Mods)\$Styler\Settings").'controlStyles[4].styles[0]' -eq 'Fill=Transparent') 'the Taskbar settings are applied'
    $backup = @(Get-ChildItem -LiteralPath $c.Dir -Directory -Filter 'windhawk-backup-*')
    Ok ($backup.Count -eq 1 -and $r.Out.Contains($backup[0].FullName)) 'the backup is in the Island folder and printed'
    Ok ($r.Yasbc -eq 'enable-autostart config, start config') "YASB first starts with its config in place (got: $($r.Yasbc))"
    Ok ((Test-Path -LiteralPath "$($c.Dir)\island.exe") -and (Test-Path -LiteralPath "$($c.Cfg)\.env")) 'Island app and .env'

    $c.Font = 'Arial'
    $r = Run-Setup $c
    Ok ($r.Code -eq 0 -and $r.Elevations -eq 0 -and $r.Installs.Count -eq 0 -and $r.Pins.Count -eq 0) "a re-run: no prompt, no install, no pin $(Why $r)"
    Ok ($r.Out -match 'Already installed' -and $r.Out -match 'Taskbar settings already applied') 'and says so'
  }

  Test 'present but not pinned: pinned without elevating' {
    $c = New-Case 'unpinned'; Install-All $c
    Remove-Item -LiteralPath "$($c.Stub)\pinned"
    $r = Run-Setup $c
    Ok ($r.Code -eq 0 -and $r.Elevations -eq 0 -and $r.Pins.Count -eq 1) "pin only $(Why $r)"
  }

  Test 'UAC declined: the per-user parts install and the rest is listed' {
    $c = New-Case 'declined'; Set-Content -LiteralPath "$($c.Stub)\decline" -Value x
    $r = Run-Setup $c ''
    Ok ($r.Code -ne 0 -and $r.Elevations -eq 1) 'one prompt, non-zero exit'
    Ok ($r.Out -match 'Administrator rights were not given, so these were skipped: yasb, windhawk, font, the Taskbar settings') 'lists what was skipped'
    Ok ((Test-Path -LiteralPath "$($c.Cfg)\config.yaml") -and (Test-Path -LiteralPath "$($c.Dir)\island.exe")) 'Bar and Island app installed'
    Ok ($r.Installs.Count -eq 0 -and $r.Pins.Count -eq 0 -and $r.Out -match 'yasbc is not on PATH') 'nothing installed or pinned'
  }

  Test 'winget missing: says where to get it, never elevates for installs, still installs the Bar' {
    $c = New-Case 'nowinget'; Add-Yasb $c
    Remove-Item -LiteralPath "$($c.Stub)\winget.ps1"
    $r = Run-Setup $c
    Ok ($r.Code -ne 0 -and $r.Elevations -eq 0) 'non-zero, no prompt'
    Ok ($r.Out -match 'winget is missing' -and $r.Out -match 'aka\.ms/getwinget' -and $r.Out -match 'windhawk, font') 'names App Installer and what is missing'
    Ok ($r.Out -match 'not pinned' -and (Test-Path -LiteralPath "$($c.Cfg)\config.yaml")) 'warns about the pin; Bar installed'
  }

  Test 'a failed install is reported and the others still run' {
    $c = New-Case 'failed'
    Set-Content -LiteralPath "$($c.Stub)\fail-RamenSoftware.Windhawk" -Value '-1978335224'
    $r = Run-Setup $c
    Ok ($r.Code -ne 0 -and $r.Installs.Count -eq 3) "non-zero; all three tried $(if (-not $r.Code) { $r.Out })"
    Ok ($r.Out -match 'Windhawk: winget failed with exit code -1978335224 \(0x8A150008\)') 'the exit code is reported'
    Ok ($r.Out -match 'Windhawk is not installed|not installed:') 'the Taskbar is skipped'
    Ok ((Test-Path -LiteralPath "$($c.Cfg)\config.yaml") -and $r.Pins.Count -eq 1) 'Bar installed, YASB pinned'
  }

  Test 'YASB 3: left alone, the Bar skipped, the Taskbar still done' {
    $c = New-Case 'yasb3'; Install-All $c; Add-Program $c yasb 'YASB Reborn' '3.0.0'
    Remove-Item -LiteralPath "$($c.Stub)\pinned"
    Set-Mod $c $Styler 'changed'
    Write-File "$($c.Cfg)\config.qml" 'theirs'; Write-File "$($c.Cfg)\config.yaml" 'their yaml'
    $r = Run-Setup $c
    Ok ($r.Code -eq 0 -and $r.Out -match 'YASB 3\.0\.0 is installed' -and $r.Out -match 'Nothing of YASB was changed') "explains $(Why $r)"
    Ok ((Read "$($c.Cfg)\config.yaml") -eq 'their yaml' -and -not (Test-Path -LiteralPath "$($c.Cfg)\.env") -and @(Get-ChildItem -LiteralPath $c.Cfg).Count -eq 2) 'their config is untouched'
    Ok ($r.Installs.Count -eq 0 -and $r.Pins.Count -eq 0 -and $r.Yasbc -eq '') 'no install, no pin, no yasbc'
    Ok (-not (Test-Path -LiteralPath "$($c.Dir)\island.exe")) 'no Island app'
    Ok ($r.Elevations -eq 1 -and $null -eq (Get-Mine $c $Styler)) 'the Taskbar is applied'
  }

  Test 'an older YASB is kept, not replaced or pinned' {
    $c = New-Case 'older'; Install-All $c; Add-Program $c yasb 'YASB Reborn' '1.9.1'
    Remove-Item -LiteralPath "$($c.Stub)\pinned"
    $r = Run-Setup $c
    Ok ($r.Code -eq 0 -and $r.Out -match 'YASB 1\.9\.1 is installed' -and $r.Installs.Count -eq 0 -and $r.Pins.Count -eq 0) "warns only $(Why $r)"
    Ok (Test-Path -LiteralPath "$($c.Cfg)\config.yaml") 'the Bar is installed'
  }

  Test 'the pause: still missing after Enter, then skip; end of input does not hang' {
    $c = New-Case 'pause'; Add-Yasb $c; Add-Windhawk $c; $c.Font = 'Arial'
    Set-Content -LiteralPath "$($c.Stub)\idle" -Value x
    $r = Run-Setup $c '' "`r`ns`r`n"
    Ok ($r.Code -eq 0 -and $r.Out -match 'Still missing' -and $r.Out -match 'Skipped:') "asks again, then skips $(Why $r)"
    Ok (-not (Test-Path -LiteralPath $c.Mods) -and -not (Test-Path -Path "$([WildcardPattern]::Escape($c.Dir))\windhawk-backup-*")) 'nothing written'
    $r = Run-Setup $c '' ''
    Ok ($r.Code -eq 0 -and $r.Out -match 'then run setup\.ps1 again') 'end of input skips'
    $r = Run-Setup $c
    Ok ($r.Code -eq 0 -and $r.Elevations -eq 0 -and $r.Out -match 'not installed: taskbar-background-helper') '-NonInteractive: no prompt at all, names the mods'
  }

  Test 'a child that reports nothing usable is a failure' {
    $c = New-Case 'junk'; Set-Content -LiteralPath "$($c.Stub)\junk" -Value x
    $r = Run-Setup $c
    Ok ($r.Code -ne 0 -and $r.Out -match 'did not finish') "says so $(if (-not $r.Code) { $r.Out })"
    Ok (-not (Test-Path -LiteralPath ([regex]::Match((Read "$($c.Stub)\elevations.txt"), '-ResultFile "([^"]+)"').Groups[1].Value))) 'the result file is removed'
  }

  Test '-SkipPrerequisites -SkipTaskbar never touch winget or elevate' {
    $c = New-Case 'skipboth'
    $r = Run-Setup $c '-NonInteractive -SkipPrerequisites -SkipTaskbar'
    Ok ($r.Code -eq 0 -and $r.Elevations -eq 0 -and -not (Test-Path -LiteralPath "$($c.Stub)\winget.txt")) "$(Why $r)"
  }

  Test '-Uninstall restores each mod to before Pine Island, once, and keeps every backup' {
    $c = New-Case 'uninstall'; Add-Yasb $c; Add-Windhawk $c; $c.Font = 'Arial'
    Set-Mod $c $Styler 'before'; Set-Mod $c $Helper 'before'
    $r = Run-Setup $c
    Ok ($r.Code -eq 0 -and $null -eq (Get-Mine $c $Styler)) "applied $(Why $r)"
    # A later apply backs up only what it changes: Pine Island's styler plus an edit.
    Set-Mod $c $Styler 'edited later'
    Start-Sleep -Seconds 1
    Run-Setup $c | Out-Null
    $backups = @(Get-ChildItem -LiteralPath $c.Dir -Directory -Filter 'windhawk-backup-*').Count
    Ok ($backups -eq 2) "two backups (got $backups)"

    Set-Content -LiteralPath "$($c.Stub)\decline" -Value x
    $r = Run-Setup $c '-Uninstall'
    Ok ($r.Code -ne 0 -and $r.Out -match 'were not restored' -and -not (Test-Path -LiteralPath "$($c.Dir)\windhawk-restored.txt")) 'declined: says so, and can be retried'
    Remove-Item -LiteralPath "$($c.Stub)\decline"

    $r = Run-Setup $c '-Uninstall'
    Ok ($r.Code -eq 0 -and $r.Elevations -eq 1) "uninstall: one prompt $(Why $r)"
    Ok ((Get-Mine $c $Styler) -eq 'before' -and (Get-Mine $c $Helper) -eq 'before') "the settings from before (got $(Get-Mine $c $Styler), $(Get-Mine $c $Helper))"
    Ok (@(Get-ChildItem -LiteralPath $c.Dir -Directory -Filter 'windhawk-backup-*').Count -eq 2) 'no backup deleted'
    $r = Run-Setup $c '-Uninstall'
    Ok ($r.Code -eq 0 -and $r.Elevations -eq 0) 'a second -Uninstall does not elevate'

    # Installed again after the user changed things: those are now "before".
    Set-Mod $c $Styler 'mine again'
    Start-Sleep -Seconds 1
    Run-Setup $c | Out-Null
    $r = Run-Setup $c '-Uninstall'
    Ok ($r.Code -eq 0 -and (Get-Mine $c $Styler) -eq 'mine again') "restores from the latest install (got $(Get-Mine $c $Styler))"
  }
} finally {
  Remove-Item -LiteralPath $Root -Recurse -Force -ErrorAction SilentlyContinue
  Remove-Item -LiteralPath $Hive -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host ''
Write-Host "$script:pass passed, $script:fail failed"
if ($script:fail -gt 0) { exit 1 }
