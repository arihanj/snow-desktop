# Checks the menu choices, the settings file, "Start with Windows", and hiding for fullscreen apps, a locked PC and
# battery saver. Takes about a minute and shows a few windows of its own. Restarts the app once and puts the user's
# own settings back at the end. Locking and battery saver are only pretended, with the messages Windows would send.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\common.ps1"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, PresentationFramework
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Pretend {
  [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern uint RegisterWindowMessageW(string s);
  public static void Lock(IntPtr h, bool on) { SendMessageW(h, 0x2B1, (IntPtr)(on ? 7 : 8), IntPtr.Zero); }
  public static void Power(IntPtr h, byte saver, byte battery) { Tell(h, "550E8400-E29B-41D4-A716-446655440000", saver); Tell(h, "5D3E9A59-E9D5-4B00-A6BD-FF34FF516548", battery); }
  static void Tell(IntPtr h, string setting, byte on) {
    var b = new byte[24]; new Guid(setting).ToByteArray().CopyTo(b, 0); b[16] = 4; b[20] = on;
    var a = Marshal.AllocHGlobal(24); Marshal.Copy(b, 0, a, 24); SendMessageW(h, 0x218, (IntPtr)0x8013, a); Marshal.FreeHGlobal(a); }
}
'@
$script:bad = 0
function Check($name, $ok, $detail) { if (-not $ok) { $script:bad++ }; '{0}  {1}  {2}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $detail }
$exe = (Get-Process SnowDesktop | Select-Object -First 1).Path
$file = "$env:APPDATA\SnowDesktop\settings.txt"; $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$oldFile = if (Test-Path $file) { [IO.File]::ReadAllText($file) }; $oldRun = (Get-ItemProperty $run).SnowDesktop
function Attach { $script:p = Get-Process SnowDesktop | Select-Object -First 1; $script:ctl = [W]::Find('SnowDesktop.Control'); $script:snow = [W]::Find('SnowDesktop.Snow') }
function Send($id, $ms = 300) { [void][W]::PostMessageW($ctl, 0x111, [IntPtr]$id, [IntPtr]::Zero); [W]::Pump($ms) }
function Shown { [W]::IsWindowVisible($snow) }
function Saved { if (Test-Path $file) { ((Get-Content $file) -join ' ') } else { 'no file' } }
function Fps($ms) { $f = [W]::GetWindowLongPtrW($ctl, -21).ToInt64(); $t = [Diagnostics.Stopwatch]::StartNew(); [W]::Pump($ms); [math]::Round(([W]::GetWindowLongPtrW($ctl, -21).ToInt64() - $f) / $t.Elapsed.TotalSeconds, 1) }
function Quit { Send 2 0; [void]$p.WaitForExit(5000); $p.HasExited }
function Form($style, $top) { $f = New-Object Windows.Forms.Form; $f.Text = 'Snow Desktop fullscreen test'; $f.ShowInTaskbar = $false; $f.BackColor = 'MidnightBlue'
  if ($style -eq 'full') { $f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'; $f.Bounds = New-Object Drawing.Rectangle 0, 0, ([W]::GetSystemMetrics(0)), ([W]::GetSystemMetrics(1)) }
  elseif ($style -eq 'max') { $f.WindowState = 'Maximized' } else { $f.Bounds = New-Object Drawing.Rectangle 400, 400, 700, 400 }
  $f.TopMost = $top; $f.Show(); $f.Activate(); $f }
Attach
$give = [Environment]::TickCount + 60000
while ([W]::IdleMs() -lt 4000) { if ([Environment]::TickCount -gt $give) { 'SKIPPED: the PC was in use.'; exit 99 }; Start-Sleep -Milliseconds 200 }
$apps = [W]::Apps()
try {
  # Menu choices and the file they are kept in.
  Check 'the snow is showing' (Shown) ''
  Send 9; Send 3; Send 4; $s = Saved
  Check 'choices are saved at once' ($s -match 'amount=heavy' -and $s -match 'wind=' -and $s -match 'snowmen=') $s
  Check 'the app stops and restarts' (Quit) ''
  [void](Start-Process $exe); [W]::Pump(1500); Attach; Send 7
  Check 'choices are still there after a restart' ((Saved) -eq ($s -replace 'heavy', 'light')) (Saved)
  Send 8; Send 3; Send 4

  # Start with Windows.
  [void](Remove-ItemProperty $run -Name SnowDesktop -ErrorAction SilentlyContinue)
  Send 6 1000; $on = (Get-ItemProperty $run).SnowDesktop; Send 6 1000; $off = (Get-ItemProperty $run).SnowDesktop
  Check 'Start with Windows can be switched on and off' ($on -eq "`"$exe`"" -and $null -eq $off) "on: $on  off: $off"

  # Fullscreen apps.
  $f = Form 'max' $false; [W]::Pump(1200); Check 'a maximised window does not hide the snow' (Shown) ''; $f.Close()
  foreach ($top in $false, $true) {
    $f = Form 'full' $top; [W]::Pump(1200); $mb = [W]::PrivateMB($p.Handle)
    Check "a fullscreen window hides it$(if ($top) { ' (always on top, like many games)' })" (-not (Shown)) "$([math]::Round($mb, 1)) MB meanwhile"
    if (-not $top) {
      $cpu = $p.TotalProcessorTime.TotalMilliseconds; [W]::Pump(4000); $p.Refresh()
      Check 'hidden, it uses next to no CPU' ($p.TotalProcessorTime.TotalMilliseconds - $cpu -le 47) "$([math]::Round($p.TotalProcessorTime.TotalMilliseconds - $cpu)) ms in 4 s"
      $small = Form 'small' $true; [W]::Pump(1300); Check 'a small window on top of it changes nothing' (-not (Shown)) ''; $small.Close(); $f.Activate(); [W]::Pump(300)
      $small = Form 'small' $false; [W]::Pump(1300); Check 'opening another app over it brings the snow back' (Shown) ''; $small.Close(); $f.Activate(); [W]::Pump(1300)
    }
    $f.Close(); [W]::Pump(1500); Check '  and it comes back afterwards' (Shown) ''
  }

  # Browsers make a fullscreen video one pixel shorter while something else has the focus.
  $f = Form 'full' $false; $f.Height -= 1; [W]::Pump(1200); Check 'a fullscreen window one pixel shorter hides it too' (-not (Shown)) ''
  $next = [Windows.Forms.Screen]::AllScreens | Where-Object { -not $_.Primary } | Select-Object -First 1
  if ($next) {
    $g = Form 'small' $false; $g.Bounds = New-Object Drawing.Rectangle ($next.Bounds.X + 200), ($next.Bounds.Y + 200), 700, 400; $g.WindowState = 'Maximized'; $g.Activate(); [W]::Pump(1500)
    Check 'working on the next monitor keeps it hidden' (-not (Shown)) "that window is at $($g.Bounds)"; $g.Close()
  } else { 'INFO  only one monitor, so nothing tested about a second one' }
  $f.Close()
  $x = New-Object Windows.Window; $x.WindowStyle = 'None'; $x.WindowState = 'Maximized'; $x.Background = 'MidnightBlue'; $x.ShowInTaskbar = $false; $x.Show(); [void]$x.Activate(); [W]::Pump(1500)
  Check 'a maximised window without a title bar hides it' (-not (Shown)) ''; $x.Close(); [W]::Pump(1500); Check '  and it comes back afterwards' (Shown) ''

  # What Windows itself puts over the whole screen.
  [W]::keybd_event(0x5B, 0, 0, [UIntPtr]::Zero); [W]::keybd_event(0x5B, 0, 2, [UIntPtr]::Zero); [W]::Pump(1200); $a = Shown; $who = [W]::Class([W]::GetForegroundWindow()); [W]::Escape(); [W]::Pump(500)
  Check 'the Start menu does not hide it' $a $who
  [W]::AltTab(900); Check 'Alt+Tab does not hide it' (Shown) "Alt+Tab screen seen: $([W]::Seen)"

  # Pretended lock and battery saver, and Explorer starting again.
  [Pretend]::Lock($ctl, $true); [W]::Pump(400); $a = Shown; [Pretend]::Lock($ctl, $false); [W]::Pump(600)
  Check 'locking the PC hides it, unlocking shows it' (-not $a -and (Shown)) ''
  $rate = foreach ($now in (0, 1), (1, 1), (1, 0)) { [Pretend]::Power($ctl, $now[0], $now[1]); [W]::Pump(200); Fps 2500 }
  Check 'energy saver halves the frame rate, but only on battery' ($rate[0] -gt 28 -and $rate[1] -gt 13 -and $rate[1] -lt 18 -and $rate[2] -gt 28) "on battery $($rate[0]), with energy saver $($rate[1]), plugged in with it $($rate[2]) frames a second"
  [void][W]::PostMessageW($ctl, [Pretend]::RegisterWindowMessageW('TaskbarCreated'), [IntPtr]::Zero, [IntPtr]::Zero); [W]::Pump(600)
  $r = [W]::IconRect($ctl); Check 'the tray icon is there after Explorer reports a restart' ($r.R -gt $r.L) ''
  Send 5; Check 'the app is still running after clearing the snow' (-not $p.HasExited -and (Shown)) ''
} catch { "$_"; $script:bad++ } finally {
  if ($oldRun) { Set-ItemProperty $run SnowDesktop $oldRun } else { Remove-ItemProperty $run -Name SnowDesktop -ErrorAction SilentlyContinue }
  # The app reads its settings when it starts, so start it once more with the old ones.
  Attach; [void](Quit)
  if ($null -ne $oldFile) { [IO.File]::WriteAllText($file, $oldFile) } elseif (Test-Path $file) { Remove-Item $file; Remove-Item (Split-Path $file) }
  [void](Start-Process $exe); [W]::PutBack($apps)
}
"$script:bad failed"; exit $script:bad
