# Checks the snow on the taskbar by looking at real screen pixels over a plain test window.
# Start the app a few minutes earlier, so there is snow to look at. Moves the mouse for about 25 seconds.
param([string]$Shot)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\common.ps1"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Drawing; using System.Drawing.Imaging; using System.Runtime.InteropServices;
public static class Look {
  // Snow depth in every 8th column: pixels from this row upwards that are not the test window's plain colour.
  public static int[] Depths(int width, int floor, int reach, int plain, string save) {
    using (var b = new Bitmap(width, reach, PixelFormat.Format32bppRgb)) {
      using (var g = Graphics.FromImage(b)) g.CopyFromScreen(0, floor - reach, 0, 0, b.Size);
      if (!string.IsNullOrEmpty(save)) b.Save(save);
      var d = b.LockBits(new Rectangle(0, 0, width, reach), ImageLockMode.ReadOnly, b.PixelFormat); var px = new int[width * reach];
      Marshal.Copy(d.Scan0, px, 0, px.Length); b.UnlockBits(d);
      var r = new int[width / 8];
      for (int i = 0; i < r.Length; i++) for (int y = reach - 1; y >= 0 && (px[y * width + i * 8] & 0xFFFFFF) != (plain & 0xFFFFFF); y--) r[i]++;
      return r; } }
}
'@
$script:bad = 0
function Check($name, $ok, $detail) { if (-not $ok) { $script:bad++ }; '{0}  {1}  {2}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail }
$p = Get-Process SnowDesktop | Select-Object -First 1; $tray = [W]::Find('Shell_TrayWnd')
$w = [W]::GetSystemMetrics(0); $h = [W]::GetSystemMetrics(1)
function TrayTop { $q = New-Object W+RECT; [void][W]::GetWindowRect($tray, [ref]$q); $q.T }
function Depth($floor, $save) {
  $d = [Look]::Depths($w, $floor, 200, 0x204080, $save); $s = $d | Measure-Object -Average -Maximum
  [pscustomobject]@{ Avg = [math]::Round($s.Average, 1); Max = $s.Maximum; Bare = @($d | Where-Object { $_ -eq 0 }).Count; Columns = $d.Count }
}
$give = [Environment]::TickCount + 60000
while ([W]::IdleMs() -lt 4000) { if ([Environment]::TickCount -gt $give) { 'SKIPPED: the PC was in use.'; exit 99 }; Start-Sleep -Milliseconds 200 }
$old = New-Object W+POINT; [void][W]::GetCursorPos([ref]$old)
$form = New-Object Windows.Forms.Form; $form.Text = 'Snow Desktop pile test'; $form.WindowState = 'Maximized'; $form.ShowInTaskbar = $false
$form.BackColor = [Drawing.Color]::FromArgb(0x20, 0x40, 0x80); $script:clicks = 0; $form.add_MouseDown({ $script:clicks++ })
try {
  $form.Show(); $form.TopMost = $true; [W]::Pump(200); $form.TopMost = $false; [W]::Pump(300); [W]::Click([int]($w / 2), [int]($h / 2)); [W]::Pump(1500)
  $low = TrayTop; $a = Depth ([math]::Min($low, $h - 2)) $(if ($Shot) { $Shot -replace '\.png$', '-hidden.png' })
  Check 'taskbar hidden: snow lies on the bottom of the screen' ($a.Avg -ge 3 -and $a.Bare -lt $a.Columns * 0.2) "average $($a.Avg) px, deepest $($a.Max) px"
  $n = $script:clicks; [W]::Click([int]($w * 0.3), $h - 8); [W]::Click([int]($w * 0.7), $h - 8)
  Check 'clicks go through the pile to the app' ($script:clicks -eq $n + 2) "$($script:clicks - $n) of 2"
  [W]::Move([int]($w / 2), [int]($h / 2)); [W]::Pump(1500)
  $up = 0; $match = 0; $nudged = 0
  for ($i = 0; $i -lt 4; $i++) {
    $x = [int]($w * (0.1 + 0.04 * $i)); [W]::Move($x, $h - 1); [W]::Pump(900); $top = TrayTop
    $c = New-Object W+POINT; [void][W]::GetCursorPos([ref]$c); if ([math]::Abs($c.X - $x) + [math]::Abs($c.Y - $h) -gt 6) { $nudged++ }
    if ($top -le $h - 60) { $up++ }
    $b = Depth $top $(if ($Shot -and $i -eq 0) { $Shot -replace '\.png$', '-shown.png' })
    if ($b.Avg -ge 3 -and [math]::Abs($b.Avg - $a.Avg) -lt 6) { $match++ }
    [W]::Move([int]($w / 2), [int]($h / 2)); [W]::Pump(1500)
  }
  Check 'taskbar still comes up with snow on it' ($up -eq 4) "$up of 4$(if ($nudged) { ", but someone else moved the mouse $nudged times, so run this again" })"
  Check 'snow rides up with the taskbar' ($match -eq 4) "$match of 4, average $($b.Avg) px above it"
  $c = Depth ([math]::Min((TrayTop), $h - 2)) $null
  Check 'snow goes back down with it' ($c.Avg -ge 3 -and [math]::Abs($c.Avg - $a.Avg) -lt 6) "average $($c.Avg) px"
  $limit = 40 * [W]::GetDpiForWindow($tray) / 96
  Check 'never deeper than 40 px at 100% scaling' ($b.Max -le $limit + 16) "deepest $($b.Max) px, limit $limit on this screen (a flake touching the top can add a few)"
} finally { $form.Close(); $form.Dispose(); [void][W]::SetCursorPos($old.X, $old.Y) }
"$script:bad failed"; exit $script:bad
