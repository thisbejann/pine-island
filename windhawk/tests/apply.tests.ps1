# Integration + regression tests for windhawk\apply.ps1 and the settings files.
# Runs the real script as a child process against a throw-away key under HKCU (never Windhawk's own key).
# Usage: powershell -NoProfile -File windhawk\tests\apply.tests.ps1
$ErrorActionPreference = 'Stop'
$Repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..'))
$Apply = Join-Path $Repo 'windhawk\apply.ps1'
$SettingsDir = Join-Path $Repo 'windhawk\settings'
$Root = Join-Path ([IO.Path]::GetTempPath()) ('pine windhawk tests ' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $Root | Out-Null
$Hive = 'HKCU:\Software\PineIslandWindhawkTest-' + [Guid]::NewGuid().ToString('N').Substring(0, 8)

$script:fail = 0; $script:pass = 0
function Ok([bool]$cond, [string]$msg) {
  if ($cond) { $script:pass++; Write-Host "  ok   $msg" }
  else { $script:fail++; Write-Host "  FAIL $msg" -ForegroundColor Red }
}
function Test([string]$name, [scriptblock]$body) {
  Write-Host $name
  try { & $body } catch { $script:fail++; Write-Host "  FAIL threw: $($_.Exception.Message)" -ForegroundColor Red }
}
function Read-Json([string]$mod) { Get-Content -LiteralPath (Join-Path $SettingsDir "$mod.json") -Raw -Encoding UTF8 | ConvertFrom-Json }
function Run-Apply([string[]]$more) {
  $ErrorActionPreference = 'Continue'
  $out = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $Apply -ModsKey $Hive @more 2>&1 | Out-String
  @{ Code = $LASTEXITCODE; Out = $out }
}
# Everything under one mod key, as sorted "path|name|kind|value" lines.
function Snapshot([string]$mod) {
  $k = Join-Path $Hive $mod
  if (-not (Test-Path -LiteralPath $k)) { return 'absent' }
  $lines = foreach ($key in @(Get-Item -LiteralPath $k) + @(Get-ChildItem -LiteralPath $k -Recurse)) {
    foreach ($n in $key.GetValueNames()) { "$($key.Name)|$n|$($key.GetValueKind($n))|$($key.GetValue($n))" }
  }
  ($lines | Sort-Object) -join "`n"
}
function Get-Value([string]$mod, [string]$name, [string]$sub = '') {
  $k = Join-Path $Hive $mod; if ($sub) { $k = Join-Path $k $sub }
  (Get-Item -LiteralPath $k).GetValue($name, $null)
}
function Seed-Mod([string]$mod, [hashtable]$settings, [int]$disabled = 0) {
  $k = Join-Path $Hive $mod
  New-Item -Path (Join-Path $k 'Settings') -Force | Out-Null
  New-ItemProperty -LiteralPath $k -Name LibraryFileName -PropertyType String -Value "$mod.dll" | Out-Null
  New-ItemProperty -LiteralPath $k -Name Disabled -PropertyType DWord -Value $disabled | Out-Null
  New-ItemProperty -LiteralPath $k -Name SettingsChangeTime -PropertyType DWord -Value 1000 | Out-Null
  foreach ($n in $settings.Keys) {
    $t = if ($settings[$n] -is [string]) { 'String' } else { 'DWord' }
    New-ItemProperty -LiteralPath (Join-Path $k 'Settings') -Name $n -PropertyType $t -Value $settings[$n] | Out-Null
  }
}
function Seed-Hive([bool]$withHelper = $true) {
  if (Test-Path -LiteralPath $Hive) { Remove-Item -LiteralPath $Hive -Recurse -Force }
  New-Item -Path $Hive -Force | Out-Null
  # The user's old RosePine setup: stale styler entries with indexes the new file does not have.
  $old = @{ 'theme' = ''; 'controlStyles[0].target' = 'Taskbar.TaskListButton'; 'controlStyles[0].styles[0]' = 'CornerRadius=3'; 'controlStyles[30].target' = 'Stale.Entry'; 'controlStyles[30].styles[0]' = 'Visibility=Visible' }
  Seed-Mod 'windows-11-taskbar-styler' $old
  Seed-Mod 'taskbar-clock-customization' @{ 'TimeFormat' = "hh':'mm"; 'Width' = 180 }
  if ($withHelper) { Seed-Mod 'taskbar-background-helper' @{ 'backgroundStyle' = 'blur'; 'color.red' = 255 } -disabled 1 }
  Seed-Mod 'taskbar-icon-size' @{ 'IconSize' = 18; 'TaskbarHeight' = 44 }
  Seed-Mod 'windows-animations' @{ 'minimize_restore.effect_style' = 'windows10'; 'minimize_restore.duration_ms' = 360 }
}
$Others = 'taskbar-icon-size', 'windows-animations'

try {
  Test 'repo settings files parse and name their mod' {
    $files = @(Get-ChildItem $SettingsDir -Filter '*.json')
    Ok ($files.Count -eq 3) 'one file each for the styler, the background helper and the clock mod'
    foreach ($f in $files) {
      $j = Read-Json ([IO.Path]::GetFileNameWithoutExtension($f.Name))
      Ok ($j.mod -eq [IO.Path]::GetFileNameWithoutExtension($f.Name)) "$($f.Name): mod id matches the file name"
      Ok ($j.PSObject.Properties['disabled'] -and $j.disabled -is [bool]) "$($f.Name): has an explicit disabled flag"
    }
    $others = @($files | Where-Object { $_.BaseName -notin 'windows-11-taskbar-styler', 'taskbar-background-helper', 'taskbar-clock-customization' })
    Ok ($others.Count -eq 0) 'no file for any other mod (they stay untouched)'
  }

  Test 'regression: the styler settings pin the apps-only look' {
    $s = (Read-Json 'windows-11-taskbar-styler').settings
    $n = 0; while ($s.PSObject.Properties["controlStyles[$n].target"]) { $n++ }
    Ok ($n -ge 10) "controlStyles are contiguous from 0 ($n entries)"
    $entries = foreach ($i in 0..($n - 1)) {
      $styles = @(); $j = 0; while ($s.PSObject.Properties["controlStyles[$i].styles[$j]"]) { $styles += $s."controlStyles[$i].styles[$j]"; $j++ }
      [pscustomobject]@{ Target = $s."controlStyles[$i].target"; Styles = $styles }
    }
    Ok (@($entries | Where-Object { $_.Styles.Count -eq 0 }).Count -eq 0) 'every entry has at least one style'
    $collapsed = @($entries | Where-Object { $_.Styles -contains 'Visibility=Collapsed' } | ForEach-Object { $_.Target })
    Ok (@($collapsed | Where-Object { $_ -match 'SystemTray\.SystemTrayFrame$' }).Count -eq 1) 'the whole system tray frame (tray and clock) is collapsed'
    Ok (@($collapsed | Where-Object { $_ -match 'SystemTrayFrameGrid' }).Count -eq 1) 'the tray frame grid is collapsed too (older shell layouts)'
    Ok (@($collapsed | Where-Object { $_ -match 'StartButton' }).Count -eq 1) 'the Start button is collapsed'
    $pill = @($entries | Where-Object { $_.Target -match 'TaskListLabeledButtonPanel' -and $_.Styles -contains 'Background:=#302d47' -and $_.Styles -contains 'CornerRadius=6' })
    Ok ($pill.Count -eq 1) 'app buttons are #302d47 pills with radius 6'
    Ok (@($entries | Where-Object { $_.Target -match 'RunningIndicator' -and $_.Styles -contains 'Stroke@ActiveNormal=#ebbcba' }).Count -eq 1) 'running indicator is rose'
    Ok (@($entries | Where-Object { $_.Target -match 'TaskbarBackground > Grid > Rectangle#BackgroundFill' -and $_.Styles -contains 'Fill=Transparent' }).Count -eq 1) 'the taskbar floats: its own fill is transparent'
    Ok ($s.theme -eq '') 'no built-in theme underneath'
  }

  Test 'regression: the background helper is solid #191724 only while maximized' {
    $j = Read-Json 'taskbar-background-helper'
    Ok (-not $j.disabled) 'enabled'
    $s = $j.settings
    Ok ($s.backgroundStyle -eq 'color') 'solid colour, not blur'
    Ok ($s.'color.red' -eq 0x19 -and $s.'color.green' -eq 0x17 -and $s.'color.blue' -eq 0x24) 'colour is #191724'
    Ok ($s.'color.transparency' -eq 255 -and $s.'color.accentColor' -eq 0) 'fully opaque, not the accent colour'
    Ok ($s.onlyWhenMaximized -eq 1) 'only when a window is maximized'
    Ok ($s.'styleForDarkMode.use' -eq 0) 'no separate dark-mode style'
  }

  Test 'regression: the clock mod is disabled and its settings are not rewritten' {
    $j = Read-Json 'taskbar-clock-customization'
    Ok ($j.disabled -eq $true) 'disabled'
    Ok (-not $j.PSObject.Properties['settings']) 'no settings section, so apply keeps the user values'
  }

  Test 'apply writes exactly the expected settings and leaves other mods alone' {
    Seed-Hive
    $before = @{}; foreach ($m in $Others) { $before[$m] = Snapshot $m }
    $clockSettingsBefore = Snapshot 'taskbar-clock-customization'
    $bk = Join-Path $Root 'backup1'
    $r = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', $bk)
    Ok ($r.Code -eq 0) "exit 0 ($($r.Out.Trim()))"
    foreach ($mod in 'windows-11-taskbar-styler', 'taskbar-background-helper') {
      $want = (Read-Json $mod).settings
      $k = Get-Item -LiteralPath (Join-Path (Join-Path $Hive $mod) 'Settings')
      $names = @($k.GetValueNames())
      $props = @($want.PSObject.Properties)
      Ok ($names.Count -eq $props.Count) "$mod`: has exactly the $($props.Count) settings of the file (found $($names.Count))"
      $bad = @($props | Where-Object {
          $kind = $k.GetValueKind($_.Name); $val = $k.GetValue($_.Name)
          if ($_.Value -is [string]) { $kind -ne 'String' -or $val -cne $_.Value } else { $kind -ne 'DWord' -or [int]$val -ne [int]$_.Value }
        })
      Ok ($bad.Count -eq 0) "$mod`: every value has the right type and content"
      Ok ((Get-Value $mod 'Disabled') -eq 0) "$mod`: enabled"
      Ok ((Get-Value $mod 'SettingsChangeTime') -gt 1000) "$mod`: change time bumped so Windhawk reloads"
    }
    Ok ($null -eq (Get-Value 'windows-11-taskbar-styler' 'controlStyles[30].target' 'Settings')) 'stale entries of the old theme are gone'
    Ok ((Get-Value 'windows-11-taskbar-styler' 'LibraryFileName') -eq 'windows-11-taskbar-styler.dll') 'the mod key itself (library, version) is not disturbed'
    Ok ((Get-Value 'taskbar-clock-customization' 'Disabled') -eq 1) 'taskbar clock customization is disabled'
    $clockNow = (Snapshot 'taskbar-clock-customization') -split "`n" | Where-Object { $_ -notmatch '\|(Disabled|SettingsChangeTime)\|' }
    $clockWas = $clockSettingsBefore -split "`n" | Where-Object { $_ -notmatch '\|(Disabled|SettingsChangeTime)\|' }
    Ok (($clockNow -join "`n") -ceq ($clockWas -join "`n")) 'the clock mod keeps its own settings'
    foreach ($m in $Others) { Ok ((Snapshot $m) -ceq $before[$m]) "$m is byte-for-byte untouched" }
    foreach ($m in 'windows-11-taskbar-styler', 'taskbar-background-helper', 'taskbar-clock-customization') {
      Ok (Test-Path (Join-Path $bk "$m.reg")) "backup holds $m.reg"
    }
    foreach ($m in $Others) { Ok (-not (Test-Path (Join-Path $bk "$m.reg"))) "no backup of $m (not touched)" }
    Ok ($r.Out -match 'Restore with') 'prints the restore command'
  }

  Test 'apply is idempotent: a second run changes and backs up nothing' {
    Seed-Hive
    $bk1 = Join-Path $Root 'idem1'; $bk2 = Join-Path $Root 'idem2'
    $null = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', $bk1)
    $snap = @{}; foreach ($m in 'windows-11-taskbar-styler', 'taskbar-background-helper', 'taskbar-clock-customization') { $snap[$m] = Snapshot $m }
    $r = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', $bk2)
    Ok ($r.Code -eq 0) 'exit 0'
    Ok (-not (Test-Path $bk2)) 'no second backup'
    foreach ($m in $snap.Keys) { Ok ((Snapshot $m) -ceq $snap[$m]) "$m unchanged (including change time)" }
    Ok (([regex]::Matches($r.Out, 'already applied')).Count -eq 3) 'reports all three mods as already applied'
  }

  Test 'a mod that is not installed aborts before anything is written' {
    Seed-Hive -withHelper $false
    $snap = @{}; foreach ($m in (@('windows-11-taskbar-styler', 'taskbar-clock-customization') + $Others)) { $snap[$m] = Snapshot $m }
    $bk = Join-Path $Root 'missing'
    $r = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', $bk)
    Ok ($r.Code -ne 0) 'non-zero exit'
    Ok ($r.Out -match 'taskbar-background-helper' -and $r.Out -match 'not installed') 'names the missing mod'
    foreach ($m in $snap.Keys) { Ok ((Snapshot $m) -ceq $snap[$m]) "$m unchanged" }
    Ok (-not (Test-Path $bk)) 'no backup made'
  }

  Test 'a missing mod that would only be disabled is skipped and the rest applies' {
    Seed-Hive
    Remove-Item -LiteralPath (Join-Path $Hive 'taskbar-clock-customization') -Recurse -Force
    $bk = Join-Path $Root 'noclock'
    $r = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', $bk)
    Ok ($r.Code -eq 0) "exit 0 ($($r.Out.Trim()))"
    Ok ($r.Out -match 'taskbar-clock-customization: not installed.*skipped') 'says it skipped the clock mod'
    Ok ((Snapshot 'taskbar-clock-customization') -eq 'absent') 'no key is made for the missing mod'
    foreach ($mod in 'windows-11-taskbar-styler', 'taskbar-background-helper') {
      Ok ((Get-Value $mod 'SettingsChangeTime') -gt 1000) "$mod is applied"
      Ok (Test-Path (Join-Path $bk "$mod.reg")) "$mod is backed up"
    }
    Ok (-not (Test-Path (Join-Path $bk 'taskbar-clock-customization.reg'))) 'no backup of the missing mod'
    $again = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', (Join-Path $Root 'noclock2'))
    Ok ($again.Code -eq 0 -and ([regex]::Matches($again.Out, 'already applied')).Count -eq 2) 'a second run changes nothing'
  }

  Test 'adversarial: a skipped mod does not excuse a missing mod with settings' {
    Seed-Hive -withHelper $false
    Remove-Item -LiteralPath (Join-Path $Hive 'taskbar-clock-customization') -Recurse -Force
    $snap = Snapshot 'windows-11-taskbar-styler'
    $bk = Join-Path $Root 'both'
    $r = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', $bk)
    Ok ($r.Code -ne 0 -and $r.Out -match "'taskbar-background-helper' is not installed") 'aborts, naming the mod with settings'
    Ok ((Snapshot 'windows-11-taskbar-styler') -ceq $snap -and -not (Test-Path $bk)) 'nothing written'
  }

  Test 'adversarial: only disabling is skippable; a missing mod to be enabled aborts' {
    Seed-Hive
    $dir = Join-Path $Root 'enable only'; New-Item -ItemType Directory -Path $dir | Out-Null
    [IO.File]::WriteAllText((Join-Path $dir 'not-there.json'), '{ "mod": "not-there", "disabled": false }')
    $r = Run-Apply @('-SettingsDir', $dir, '-BackupDir', (Join-Path $Root 'enable-bk'))
    Ok ($r.Code -ne 0 -and $r.Out -match 'not installed') 'aborts'
    [IO.File]::WriteAllText((Join-Path $dir 'not-there.json'), '{ "mod": "not-there", "disabled": true }')
    $r = Run-Apply @('-SettingsDir', $dir, '-BackupDir', (Join-Path $Root 'enable-bk'))
    Ok ($r.Code -eq 0 -and -not (Test-Path (Join-Path $Root 'enable-bk'))) 'with every mod skipped it succeeds and backs up nothing'
  }

  Test '-Check reports without writing: missing mods, changes pending, applied' {
    Seed-Hive -withHelper $false
    $snap = Snapshot 'windows-11-taskbar-styler'
    $r = Run-Apply @('-SettingsDir', $SettingsDir, '-Check')
    Ok ($r.Code -eq 4 -and $r.Out.Trim() -eq 'taskbar-background-helper') "4, naming only the required mod ($($r.Code): $($r.Out.Trim()))"
    Seed-Hive
    $r = Run-Apply @('-SettingsDir', $SettingsDir, '-Check')
    Ok ($r.Code -eq 3 -and (Snapshot 'windows-11-taskbar-styler') -ceq $snap) '3 when apply would change something, nothing written'
    $null = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', (Join-Path $Root 'check'))
    $r = Run-Apply @('-SettingsDir', $SettingsDir, '-Check')
    Ok ($r.Code -eq 0) '0 once applied'
  }

  Test 'restore from several backups: the first that has a mod wins; an uninstalled mod is not brought back' {
    Seed-Hive
    $first = Join-Path $Root 'multi1'; $later = Join-Path $Root 'multi2'
    $null = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', $first)
    Set-ItemProperty -LiteralPath (Join-Path $Hive 'windows-11-taskbar-styler\Settings') -Name theme -Value 'tweak'
    $null = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', $later)
    Remove-Item -LiteralPath (Join-Path $Hive 'taskbar-clock-customization') -Recurse -Force
    $ErrorActionPreference = 'Continue'
    $out = & $Apply -ModsKey $Hive -Restore $first, $later 6>&1 | Out-String
    $ErrorActionPreference = 'Stop'
    Ok ((Get-Value 'windows-11-taskbar-styler' 'controlStyles[30].target' 'Settings') -eq 'Stale.Entry') 'the styler comes from the first backup'
    Ok ((Snapshot 'taskbar-clock-customization') -eq 'absent' -and $out -match 'no longer installed') 'the removed mod stays removed'
  }

  Test 'restore brings the old settings back' {
    Seed-Hive
    $mods = 'windows-11-taskbar-styler', 'taskbar-background-helper', 'taskbar-clock-customization'
    $snap = @{}; foreach ($m in $mods) { $snap[$m] = Snapshot $m }
    $bk = Join-Path $Root 'restore'
    $null = Run-Apply @('-SettingsDir', $SettingsDir, '-BackupDir', $bk)
    Ok ((Snapshot 'windows-11-taskbar-styler') -cne $snap['windows-11-taskbar-styler']) 'precondition: apply changed the styler'
    $r = Run-Apply @('-Restore', $bk)
    Ok ($r.Code -eq 0) "exit 0 ($($r.Out.Trim()))"
    foreach ($m in $mods) {
      $now = (Snapshot $m) -split "`n" | Where-Object { $_ -notmatch '\|SettingsChangeTime\|' }
      $was = $snap[$m] -split "`n" | Where-Object { $_ -notmatch '\|SettingsChangeTime\|' }
      Ok (($now -join "`n") -ceq ($was -join "`n")) "$m is back as before (stale entries included)"
    }
  }
} finally {
  Remove-Item -LiteralPath $Root -Recurse -Force -ErrorAction SilentlyContinue
  Remove-Item -LiteralPath $Hive -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host ""
Write-Host "$script:pass passed, $script:fail failed"
if ($script:fail -gt 0) { exit 1 }
