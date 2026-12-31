# Uses the tray icon the way a person does: opens the menu, cancels it, pauses, resumes and (with -Quit) quits.
# Moves the mouse for about 50 seconds.
param([switch]$Quit)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\common.ps1"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
$script:bad = 0; $script:nudged = 0
function Check($name, $ok, $detail) { if (-not $ok) { $script:bad++ }; '{0}  {1}  {2}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail }
$AE = [Windows.Automation.AutomationElement]
$p = Get-Process SnowDesktop | Select-Object -First 1
$snow = [W]::Find('SnowDesktop.Snow'); $ctl = [W]::Find('SnowDesktop.Control'); $panel = [W]::Find('TopLevelWindowForOverflowXamlIsland'); $tray = [W]::Find('Shell_TrayWnd')
$w = [W]::GetSystemMetrics(0); $h = [W]::GetSystemMetrics(1)
function TrayTop { $q = New-Object W+RECT; [void][W]::GetWindowRect($tray, [ref]$q); $q.T }
function Named($hwnd, $pattern) {
  if ($hwnd -eq [IntPtr]::Zero) { return }
  $AE::FromHandle($hwnd).FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) |
    Where-Object { $_.Current.Name -match $pattern -and $_.Current.BoundingRectangle.Width -gt 0 } | Select-Object -First 1
}
function Mid($e) { $b = $e.Current.BoundingRectangle; [int]($b.X + $b.Width / 2); [int]($b.Y + $b.Height / 2) }
# Brings up the taskbar, finds our icon (also behind the ^ arrow) and right-clicks it.
function Open-Menu {
  [W]::Move([int]($w * 0.2), $h - 1); [W]::Pump(900)
  if (-not (Named $tray '^Snow Desktop') -and -not [W]::IsWindowVisible($panel)) {
    $arrow = Named $tray 'hidden icons'
    if (-not $arrow) { throw 'Neither the tray icon nor the arrow was found.' }
    $x, $y = Mid $arrow; [W]::Click($x, $y); [W]::Pump(900)
    if (-not [W]::IsWindowVisible($panel)) { throw 'The hidden icons panel did not open.' }
  }
  # Never right-click someone else's icon: the rectangle must be icon-sized and inside the panel or taskbar.
  $i = [W]::IconRect($ctl); $x = [int](($i.L + $i.R) / 2); $y = [int](($i.T + $i.B) / 2)
  if ($i.R - $i.L -gt 130 -or $i.B - $i.T -gt 130 -or ([W]::At($x, $y) -ne $panel -and [W]::Pid([W]::At($x, $y)) -ne [W]::Pid($tray))) { throw "Unexpected icon position $($i.L),$($i.T)-$($i.R),$($i.B)." }
  [W]::RightClick($x, $y); [W]::Pump(600)
  $c = New-Object W+POINT; [void][W]::GetCursorPos([ref]$c)
  if ([math]::Abs($c.X - $x) + [math]::Abs($c.Y - $y) -gt 6) { $script:nudged++ }
  $m = [W]::FindOf('#32768', $p.Id)
  if ($m -ne [IntPtr]::Zero) { $m }
}
function Choose($menu, $pattern) {
  if (-not $menu) { throw 'The menu did not open.' }
  $names = [W]::Items($menu); $i = 0..($names.Count - 1) | Where-Object { $names[$_] -match $pattern } | Select-Object -First 1
  $c = [W]::ItemAt($menu, $i); [W]::Click($c.X, $c.Y); [W]::Pump(600)
}
# Clicks an entry and returns what the settings file then says about it.
function Saved($pattern, $sub, $key) {
  $m = Open-Menu; Choose $m $pattern
  if ($sub) { $s = [W]::FindOf('#32768', $p.Id); if ($s -eq $m) { throw 'The submenu did not open.' }; Choose $s $sub }
  (Get-Content "$env:APPDATA\SnowDesktop\settings.txt" | Where-Object { $_ -like "$key=*" }) -replace '.*=' }
function Leave($what) {
  [W]::Move([int]($w / 2), [int]($h / 2)); [W]::Pump(2500)
  Check "taskbar hides again after $what" ((TrayTop) -ge $h - 10) "top $(TrayTop)"
  Check "focus is back on the app after $what" ([W]::GetForegroundWindow() -eq $form.Handle) ([W]::Class([W]::GetForegroundWindow()))
}
$give = [Environment]::TickCount + 40000
while ([W]::IdleMs() -lt 4000) { if ([Environment]::TickCount -gt $give) { 'SKIPPED: the PC was in use.'; exit 99 }; Start-Sleep -Milliseconds 200 }
$old = New-Object W+POINT; [void][W]::GetCursorPos([ref]$old)
$form = New-Object Windows.Forms.Form; $form.Text = 'Snow Desktop tray test'; $form.WindowState = 'Maximized'; $form.ShowInTaskbar = $false
try {
  $form.Show(); $form.TopMost = $true; [W]::Pump(200); $form.TopMost = $false; [W]::Pump(300); [W]::Click([int]($w / 2), [int]($h / 2))
  $m = Open-Menu
  Check 'right-clicking the tray icon opens the menu' ($null -ne $m) ''
  if ($m) {
    "INFO  menu items: $([W]::Items($m) -join ' | ')"
    [W]::Escape(); Leave 'Esc'
    Choose (Open-Menu) '^Pause'; Check 'Pause hides the snow' (-not [W]::IsWindowVisible($snow)) ''; Leave 'Pause'
    Choose (Open-Menu) '^Pause'; Check 'Pause again brings it back' ([W]::IsWindowVisible($snow)) ''; Leave 'resuming'
    $file = "$env:APPDATA\SnowDesktop\settings.txt"; $before = if (Test-Path $file) { [IO.File]::ReadAllText($file) }
    $seen = @((Saved '^Wind' '' 'wind'), (Saved '^Wind' '' 'wind'), (Saved '^Snowballs' '' 'snowmen'), (Saved '^Snowballs' '' 'snowmen'))
    $now = if ($before -match 'amount=(\w+)') { $Matches[1] } else { 'medium' }
    $seen += (Saved '^Snow amount' '^Heavy' 'amount'), (Saved '^Snow amount' '^Light' 'amount'), (Saved '^Snow amount' "^$now" 'amount')
    Check 'clicking the choices in the menu works' ($seen[0] -ne $seen[1] -and $seen[2] -ne $seen[3] -and ($seen[4..6] -join ' ') -eq "heavy light $now") ($seen -join ', ')
    if ($null -eq $before) { Remove-Item $file; Remove-Item (Split-Path $file) }
    Choose (Open-Menu) '^Clear'; Leave 'clearing'
    if ($Quit) { Choose (Open-Menu) '^Quit'; [W]::Pump(800); Check 'Quit ends the app' ($p.HasExited) "copies running: $(@(Get-Process SnowDesktop -ErrorAction SilentlyContinue).Count)"; Leave 'Quit' }
  }
} finally { $form.Close(); $form.Dispose(); [void][W]::SetCursorPos($old.X, $old.Y) }
if ($script:nudged) { "INFO  The mouse was moved by someone else $script:nudged times, so failures above may not be real." }
"$script:bad failed"; exit $script:bad
