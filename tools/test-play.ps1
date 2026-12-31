# Checks snow on app windows, snowballs and snowmen with real mouse input over its own test windows.
# Shows the desktop for a moment and moves the mouse, for about a minute and a half. Do not touch anything meanwhile.
# Waits until the app has run for two minutes. With less snow at the bottom, a ball is no higher than the heap it leaves.
param([string]$Shot)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\common.ps1"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Drawing; using System.Drawing.Imaging; using System.Runtime.InteropServices;
public static class Eye {
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out Rectangle r, int n);
  // The visible frame of a window: X, Y are left and top, Width and Height are right and bottom.
  public static Rectangle Frame(IntPtr h) { Rectangle r; DwmGetWindowAttribute(h, 9, out r, 16); return r; }
  // Average height of the snow above this edge: bright pixels. The test windows and their shadows are dark.
  public static double Snow(int x0, int x1, int edge) {
    int n = 0, w = x1 - x0, reach = 90;
    using (var b = new Bitmap(w, reach, PixelFormat.Format32bppRgb)) {
      using (var g = Graphics.FromImage(b)) g.CopyFromScreen(x0, edge - reach, 0, 0, b.Size);
      for (int x = 0; x < w; x += 4) for (int y = reach - 1; y >= 0; y--) { if (b.GetPixel(x, y).R < 140) break; n++; }
    } return n / (w / 4.0); }
}
'@
$script:bad = 0
function Check($name, $ok, $detail) { if (-not $ok) { $script:bad++ }; '{0}  {1}  {2}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail }
$snow = [W]::Find('SnowDesktop.Snow'); $w = [W]::GetSystemMetrics(0); $h = [W]::GetSystemMetrics(1); $s = [W]::GetDpiForWindow($snow) / 96
$script:mouse = $null
function Go($x, $y) {
  if ($script:mouse) { $c = New-Object W+POINT; [void][W]::GetCursorPos([ref]$c); if ([math]::Abs($c.X - $script:mouse[0]) + [math]::Abs($c.Y - $script:mouse[1]) -gt 12) { throw 'STOPPED: someone else moved the mouse.' } }
  [W]::Move([int]$x, [int]$y); $script:mouse = @([int]$x, [int]$y)
}
function Grabs($x, $y) { Go $x $y; [W]::Pump(110); [W]::Class([W]::At([int]$x, [int]$y)) -eq 'SnowDesktop.Grab' }
# The top of the taskbar while it is up, else the bottom of the screen.
function Ground { $q = New-Object W+RECT; [void][W]::GetWindowRect([W]::Find('Shell_TrayWnd'), [ref]$q); [math]::Min($q.T, $h - 1) }
function Down { [W]::Button($true) }
function Up { [W]::Button($false) }
function Drag($x, $y, $ms) { $a = $script:mouse; $n = [math]::Max(1, [int]($ms / 15)); for ($i = 1; $i -le $n; $i++) { Go ($a[0] + ($x - $a[0]) * $i / $n) ($a[1] + ($y - $a[1]) * $i / $n); [W]::Pump(10) } }
function Rest { [W]::Pump(400) }
# Highest row at this column where a ball can be grabbed.
function Top($x, $from, $to) { for ($y = $from; $y -lt $to; $y += [int](6 * $s)) { if (Grabs $x $y) { return $y } }; return $null }
function Save($name) { if ($Shot) { $b = New-Object Drawing.Bitmap $w, $h; $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen(0, 0, 0, 0, $b.Size); $b.Save(($Shot -replace '\.png$', "-$name.png")); $g.Dispose(); $b.Dispose() } }
function Window($name, $color, $x, $y, $cx, $cy) {
  $f = New-Object Windows.Forms.Form; $f.Text = $name; $f.ShowInTaskbar = $false; $f.StartPosition = 'Manual'; $f.BackColor = [Drawing.Color]::FromArgb($color)
  $f.Bounds = New-Object Drawing.Rectangle ([int]$x), ([int]$y), ([int]$cx), ([int]$cy); $f.Tag = 0; $f.add_MouseDown({ $this.Tag++ }); $f
}
while (((Get-Date) - (Get-Process SnowDesktop).StartTime).TotalSeconds -lt 120) { Start-Sleep 1 }
$give = [Environment]::TickCount + 60000
while ([W]::IdleMs() -lt 4000) { if ([Environment]::TickCount -gt $give) { 'SKIPPED: the PC was in use.'; exit 99 }; Start-Sleep -Milliseconds 200 }
$old = New-Object W+POINT; [void][W]::GetCursorPos([ref]$old)
# The snow at the bottom, with only the desktop behind it.
$apps = [W]::Apps(); [W]::Desktop($apps)
try {
  $g = Ground; $y = $g - [int](5 * $s); $x = 0; for ($i = 0.3; $i -lt 0.6 -and -not $x; $i += 0.02) { if (Grabs ($w * $i) $y) { $x = [int]($w * $i) } }
  Check 'taskbar snow can be grabbed on the desktop' ($x -gt 0) ''
  if ($x) {
    Go $x $y; [W]::Pump(120); Down; [W]::Pump(60); Drag ($x + $w * 0.3) $y 1500; Rest; $x = $script:mouse[0]; Save 'ground'; Up; Rest
    $t = Top $x ($g - 100 * $s) ($g - 4 * $s); Check 'rolling along it makes a ball' ($t -and ($g - $t) -gt 17 * $s) "$([math]::Round(($g - $t) / $s)) px high at 100% scaling"
    if ($t) { $y = $t + 6 * $s; Go $x $y; [W]::Pump(120); Down; Up; [W]::Pump(80); Down; Up; [W]::Pump(600); Check 'a double-click removes it' (-not (Grabs $x ($t + 2))) '' }
  }
} catch { "$_"; $script:bad++ } finally { Up; [W]::PutBack($apps); $script:mouse = $null }
$back = Window 'Snow Desktop test' 0xFF204080 0 0 800 600; $back.WindowState = 'Maximized'
$a = Window 'Front' 0xFF805020 ($w * 0.08) ($h * 0.35) ($w * 0.42) ($h * 0.3)
$b = Window 'Behind' 0xFF206020 ($w * 0.35) ($h * 0.5) ($w * 0.55) ($h * 0.3)
try {
  $back.Show(); $back.TopMost = $true; [W]::Pump(150); $back.TopMost = $false
  $b.Show($back); $a.Show($back); $a.Activate(); [W]::Pump(400); [W]::Click([int]($w * 0.2), [int]($h * 0.55)); $script:mouse = @([int]($w * 0.2), [int]($h * 0.55))
  $front = [W]::GetForegroundWindow(); [W]::Pump(35000)
  $fa = [Eye]::Frame($a.Handle); $fb = [Eye]::Frame($b.Handle); $seen = $fa.Width + 40; $end = $fb.Width - [int](60 * $s)
  $da = [Eye]::Snow($fa.X + 200, $fa.Width - 200, $fa.Y); $db = [Eye]::Snow($seen, $end, $fb.Y); $hid = [Eye]::Snow($fb.X + 20, $fa.Width - 20, $fb.Y)
  Check 'snow gathers on both windows' ($da -gt 2 -and $db -gt 2) "front $([math]::Round($da,1)) px, behind $([math]::Round($db,1)) px"
  Check 'none where another window hides the edge' ($hid -lt 1.5) "$([math]::Round($hid,2)) px (passing flakes)"
  Save 'windows'
  $mid = ($fa.X + $fa.Width) / 2
  Check 'the pile can be grabbed, 60 px above it cannot' ((Grabs $mid ($fa.Y - 2)) -and -not (Grabs $mid ($fa.Y - 60 * $s))) ''
  $n = $back.Tag; [W]::Click([int]$mid, [int]($fa.Y - 60 * $s)); $m = $a.Tag; [W]::Click([int]$mid, [int](($fa.Y + $fa.Height) / 2)); $script:mouse = @([int]$mid, [int](($fa.Y + $fa.Height) / 2))
  Check 'clicks beside the snow reach the windows' ($back.Tag -eq $n + 1 -and $a.Tag -eq $m + 1) ''

  # Roll a big ball on the front window and a small one behind it, then stack them.
  [W]::Click([int]($w * 0.2), [int]($h * 0.55)); $script:mouse = @([int]($w * 0.2), [int]($h * 0.55)); $front = [W]::GetForegroundWindow()
  $x1 = $fa.X + 150; $x2 = $fa.Width - 220
  Go $x1 ($fa.Y - 2); [W]::Pump(120); Down; [W]::Pump(60); Drag $x2 ($fa.Y - 2) 1500; Rest; Up; Rest
  $t1 = Top $x2 ($fa.Y - 100 * $s) $fa.Y
  Check 'dragging along a pile rolls a ball' ($t1 -and ($fa.Y - $t1) -gt 17 * $s) "$([math]::Round(($fa.Y - $t1) / $s)) px high at 100% scaling"
  $path = [Eye]::Snow($x1 + 100, $x2 - [int](60 * $s), $fa.Y); Check 'its path is cleared' ($path -lt $da * 0.7) "$([math]::Round($path,1)) px left of $([math]::Round($da,1))"
  $x3 = $seen + 100; $x4 = $x3 + ($x2 - $x1) * 0.4
  Go $x3 ($fb.Y - 2); [W]::Pump(120); Down; [W]::Pump(60); Drag $x4 ($fb.Y - 2) 900; Drag $x4 ($t1 - 120 * $s) 500; Drag ($x2 + 3) ($t1 - 60 * $s) 700; Rest; Up; [W]::Pump(1200)
  $t2 = Top $x2 ($fa.Y - 140 * $s) $fa.Y
  Check 'a smaller ball dropped on it sticks' ($t2 -and $t2 -lt $t1 - 10 * $s) "$([math]::Round(($fa.Y - $t2) / $s)) px high now"
  Check 'the app keeps the keyboard focus' ([W]::GetForegroundWindow() -eq $front) ''
  Save 'snowman'

  # Things that must not disturb the snowman, or be disturbed by it.
  $body = $fa.Y - 20 * $s; $script:wheel = 0; $script:right = 0
  $back.add_MouseWheel({ $script:wheel++ }); $back.add_MouseUp({ if ($_.Button -eq 'Right') { $script:right++ } }); $back.Activate(); [W]::Pump(200)
  $on = Grabs $x2 $body; [W]::Wheel(1); [W]::Pump(250); [W]::Wheel(1); [W]::Pump(250); [W]::Wheel(1); [W]::Pump(300)
  Check 'scrolling over a snowman reaches the app behind' ($on -and $script:wheel -eq 3) "$($script:wheel) of 3"
  Go ($x2 + 20) $body; [W]::Pump(150); [W]::RightClick([int]($x2 + 20), [int]$body); $script:mouse = @([int]($x2 + 20), [int]$body)
  Check 'a right-click on it does not leak through' ($script:right -eq 0) ''
  # The right button goes down before the left one is let go, and comes up somewhere else.
  Go $x2 $body; [W]::Pump(150); Down; [W]::Pump(60); Drag $x2 ($body - 15 * $s) 100; [W]::RightButton($true); [W]::Pump(60); Up; [W]::Pump(60)
  Drag ($x2 - 200 * $s) ($body - 80 * $s) 200; [W]::RightButton($false); [W]::Pump(500)
  $stuck = [W]::Class([W]::At($script:mouse[0], $script:mouse[1])) -eq 'SnowDesktop.Grab'; $n = $back.Tag; [W]::Click($script:mouse[0], $script:mouse[1])
  Check 'mixing up both buttons leaves nothing in the way' (-not $stuck -and $back.Tag -eq $n + 1 -and (Grabs $x2 $body)) ''
  $a.Activate(); [W]::Pump(300); [W]::AltTab(900)
  Check 'it stays on the window during Alt+Tab' ([W]::Seen -and (Grabs $x2 $body) -and (Grabs $x2 ($t2 + 8 * $s))) "Alt+Tab screen seen: $([W]::Seen)"

  # Move the window up quickly with the snowman on it.
  for ($i = 0; $i -lt 8; $i++) { $a.Top -= [int](12 * $s); [W]::Pump(25) }; [W]::Pump(500)
  $up = $fa.Y; $fa = [Eye]::Frame($a.Handle); $up -= $fa.Y; $t2 -= $up; Save 'lifted'
  Check 'it rides along when the window moves up' ($up -gt 80 * $s -and (Grabs $x2 ($t2 + 8 * $s))) "$([math]::Round($up / $s)) px up"

  # Throw the snowman to the right, off the window, onto the one behind.
  $grip = $fa.Y - 8 * $s; Go $x2 $grip; [W]::Pump(120); Down; [W]::Pump(60); Drag ($x2 - 60) ($grip - 60 * $s) 200; Drag ($x2 + 160 * $s) ($grip - 90 * $s) 160; Up; [W]::Pump(1800)
  Save 'thrown'; $gone = -not (Grabs $x2 ($t2 + 8 * $s))
  Check 'it can be thrown' $gone ''

  # Move a window with snow on it, then close it.
  $before = [Eye]::Snow($seen, $end, $fb.Y); $b.Top += [int](50 * $s); [W]::Pump(120); Save 'falling'; $fb = [Eye]::Frame($b.Handle); [W]::Pump(1500)
  $after = [Eye]::Snow($seen, $end, $fb.Y); Check 'moving a window shakes its snow off' ($before -gt 2 -or $after -gt 0) "$([math]::Round($before,1)) px before, $([math]::Round($after,1)) px landed again"
  $b.Hide(); [W]::Pump(1800); Save 'closed'
  $left = 0; for ($x = $seen; $x -lt $end; $x += 60) { if (Grabs $x ($fb.Y - 3)) { $left++ } }
  Check 'closing a window leaves nothing floating' ($left -eq 0) "$left spots can still be grabbed there"

  # Find the snowman on the ground and double-click it.
  [W]::Pump(300); $g = Ground; $found = $null; for ($x = $fa.Width + 10; $x -lt $w - 20 -and -not $found; $x += [int](14 * $s)) { if (Grabs $x ($g - 14 * $s)) { $found = $x } }
  if (-not $found) { for ($x = 20; $x -lt $fa.Width -and -not $found; $x += [int](14 * $s)) { if (Grabs $x ($g - 14 * $s)) { $found = $x } } }
  Check 'it fell to the bottom of the screen' ([bool]$found) "at x = $found"
  if ($found) { $y = $g - 14 * $s; Go $found $y; [W]::Pump(120); Down; Up; [W]::Pump(80); Down; Up; [W]::Pump(150); Save 'collapse'; [W]::Pump(1500)
    Check 'a double-click makes it fall apart' (-not (Grabs $found $y)) '' }
  Check 'nothing took the keyboard focus' ([W]::Class([W]::GetForegroundWindow()) -notlike 'SnowDesktop*') ''
} catch { "$_"; $script:bad++ } finally { Up; $a.Close(); $b.Close(); $back.Close(); [W]::PutBack($apps); $a.Dispose(); $b.Dispose(); $back.Dispose(); [void][W]::SetCursorPos($old.X, $old.Y) }
"$script:bad failed"; exit $script:bad
