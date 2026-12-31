# Checks that the snow never gets in the way. Moves the mouse for about 35 seconds.
param([switch]$NoMouse, [string]$Shot)
$ErrorActionPreference = 'Stop' # a broken test must not look like a pass
. "$PSScriptRoot\common.ps1"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
$script:bad = 0
function Check($name, $ok, $detail) { if (-not $ok) { $script:bad++ }; '{0}  {1}  {2}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail }
$p = Get-Process SnowDesktop -ErrorAction Stop | Select-Object -First 1
$snow = [W]::Find('SnowDesktop.Snow'); $ctl = [W]::Find('SnowDesktop.Control'); $tray = [W]::Find('Shell_TrayWnd')
$w = [W]::GetSystemMetrics(0); $h = [W]::GetSystemMetrics(1)
$ex = [W]::GetWindowLongPtrW($snow, -20).ToInt64(); $r = New-Object W+RECT; [void][W]::GetWindowRect($snow, [ref]$r)

Check 'snow window is visible' ([W]::IsWindowVisible($snow)) "$($r.R - $r.L)x$($r.B - $r.T) on a ${w}x$h screen"
Check 'click-through, no focus, not in Alt+Tab, on top' (($ex -band 0x080800A8) -eq 0x080800A8) ('0x{0:X}' -f $ex)
Check 'control window exists and is hidden' ($ctl -ne [IntPtr]::Zero -and -not [W]::IsWindowVisible($ctl)) ''
Check 'marked as not a fullscreen app' ([W]::GetPropW($snow, 'NonRudeHWND') -ne [IntPtr]::Zero) ''
Check 'app does not have the keyboard focus' ([W]::Pid([W]::GetForegroundWindow()) -ne $p.Id) ([W]::Class([W]::GetForegroundWindow()))
Check 'taskbar is still a top window' (([W]::GetWindowLongPtrW($tray, -20).ToInt64() -band 8) -eq 8) ''
"INFO  Windows notification state: $([W]::Notify()) (5 = normal, 2 = thinks a fullscreen app is running)"
$hits = 0; $n = 0
for ($x = 20; $x -lt $w; $x += 90) { for ($y = 5; $y -lt $h; $y += 60) { $n++; if ([W]::Pid([W]::At($x, $y)) -eq $p.Id) { $hits++ } } }
Check 'mouse never lands on our windows' ($hits -eq 0) "$hits of $n points"
if ($NoMouse) { "$script:bad failed"; exit $script:bad }

$give = [Environment]::TickCount + 40000
while ([W]::IdleMs() -lt 4000) { if ([Environment]::TickCount -gt $give) { 'SKIPPED mouse tests: the PC was in use.'; exit 99 }; Start-Sleep -Milliseconds 200 }
$script:nudged = 0
function Go($x, $y, $ms) { [W]::Move($x, $y); [W]::Pump($ms); $c = New-Object W+POINT; [void][W]::GetCursorPos([ref]$c)
  if ([math]::Abs($c.X - $x) + [math]::Abs($c.Y - $y) -gt 6) { $script:nudged++ } }
function TrayTop { $q = New-Object W+RECT; [void][W]::GetWindowRect($tray, [ref]$q); $q.T }
$old = New-Object W+POINT; [void][W]::GetCursorPos([ref]$old)
$form = New-Object Windows.Forms.Form; $form.Text = 'Snow Desktop click test'; $form.WindowState = 'Maximized'; $form.ShowInTaskbar = $false
# Half white, half dark, to see the flakes on both.
$form.BackColor = 'White'; $form.add_Paint({ param($s, $e) $e.Graphics.FillRectangle([Drawing.Brushes]::MidnightBlue, 0, 0, [int]($form.Width / 2), $form.Height) })
$script:clicks = 0; $form.add_MouseDown({ $script:clicks++ })
try {
  $form.Show(); $form.TopMost = $true; [W]::Pump(200); $form.TopMost = $false; [W]::Pump(500)
  $sent = 0; $covered = 0
  foreach ($fx in 0.15, 0.4, 0.65, 0.9) { foreach ($fy in 0.2, 0.5, 0.8) {
    $x = [int]($w * $fx); $y = [int]($h * $fy)
    if ([W]::At($x, $y) -ne $form.Handle) { $covered++; continue }
    $sent++; [W]::Click($x, $y) } }
  Check 'real clicks reach an app under the snow' ($sent -gt 0 -and $script:clicks -eq $sent) "$($script:clicks) of $sent ($covered points were behind another window)"
  Check 'app under the snow keeps the focus' ([W]::GetForegroundWindow() -eq $form.Handle) ([W]::Class([W]::GetForegroundWindow()))
  # Only our own test window and the snow are on screen here, so nothing private is captured.
  if ($Shot -and $covered -eq 0) {
    $bmp = New-Object Drawing.Bitmap $w, $h; $g = [Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen(0, 0, 0, 0, $bmp.Size); $bmp.Save($Shot); $g.Dispose(); $bmp.Dispose()
  }
  "INFO  Windows notification state with a maximised app: $([W]::Notify())"
  $up = 0; $down = 0
  for ($i = 0; $i -lt 6; $i++) {
    $x = [int]($w * (0.12 + 0.05 * $i))
    Go $x ($h - 200) 150; Go $x ($h - 1) 900; if ((TrayTop) -le $h - 60) { $up++ }
    Go $x ([int]($h / 2)) 1300; if ((TrayTop) -ge $h - 10) { $down++ }
  }
  Check 'auto-hide taskbar comes up over a maximised app' ($up -eq 6) "$up of 6"
  Check 'auto-hide taskbar goes away again' ($down -eq 6) "$down of 6"

  Go ([int]($w / 2)) ($h - 1) 900
  $id = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::AutomationIdProperty), 'StartButton'
  $btn = [Windows.Automation.AutomationElement]::FromHandle($tray).FindFirst('Descendants', $id)
  if ($btn) {
    $b = $btn.Current.BoundingRectangle; [W]::Click([int]($b.X + $b.Width / 2), [int]($b.Y + $b.Height / 2)); [W]::Pump(900)
    $who = (Get-Process -Id ([W]::Pid([W]::GetForegroundWindow()))).ProcessName
    Check 'clicking Start on the taskbar works' ($who -match 'StartMenu|SearchHost|ShellExperience') $who
    [W]::Escape(); [W]::Pump(400)
  } else { 'SKIPPED clicking Start: button not found.' }
} finally { $form.Close(); $form.Dispose() }
# Show the desktop, click it, bring the windows back.
$apps = [W]::Apps()
try {
  [W]::Desktop($apps); [W]::Click([int]($w * 0.6), [int]($h * 0.45))
  $c = [W]::Class([W]::GetForegroundWindow())
  Check 'clicking the desktop works' ($c -match 'Progman|WorkerW') $c
  Check 'snow is still visible over the desktop' ([W]::IsWindowVisible($snow) -and -not [W]::Above($snow, 'Progman') -and -not [W]::Above($snow, 'WorkerW')) "notification state $([W]::Notify())"
} finally { [W]::PutBack($apps); [void][W]::SetCursorPos($old.X, $old.Y) }
if ($script:nudged) { "INFO  The mouse was moved by someone else $script:nudged times, so failures above may not be real." }
"$script:bad failed"; exit $script:bad
