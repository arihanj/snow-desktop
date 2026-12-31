# Measures Snow Desktop from outside: memory as Task Manager shows it, CPU, frame rate, leaks.
#   powershell -ExecutionPolicy Bypass -File tools\measure.ps1 -Seconds 60
param([int]$Seconds = 60, [int]$Every = 5, [string]$Log)
. "$PSScriptRoot\common.ps1"
$p = Get-Process SnowDesktop -ErrorAction Stop | Select-Object -First 1
$ctl = [W]::Find('SnowDesktop.Control')
$cpus = [Environment]::ProcessorCount
$dwmId = (Get-Process dwm | Where-Object SessionId -eq $p.SessionId).Id
function Dwm { $d = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$dwmId"
  [pscustomobject]@{ Cpu = $d.PercentProcessorTime / 1e7; Mem = $d.WorkingSetPrivate / 1MB; At = $d.Timestamp_Sys100NS / 1e7 } }
$rows = @(); $d0 = Dwm; $clock = [Diagnostics.Stopwatch]::StartNew()
$cpu0 = $lastCpu = $p.TotalProcessorTime.TotalSeconds; $f0 = [W]::GetWindowLongPtrW($ctl, -21).ToInt64(); $lastT = 0
while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
  Start-Sleep -Milliseconds ([math]::Ceiling([math]::Min($Every, $Seconds - $clock.Elapsed.TotalSeconds) * 1000) + 1)
  $p.Refresh(); if ($p.HasExited) { throw 'Snow Desktop stopped during the measurement.' }
  $t = $clock.Elapsed.TotalSeconds; $cpu = $p.TotalProcessorTime.TotalSeconds
  $row = [pscustomobject]@{ Sec = [math]::Round($t); MB = [math]::Round([W]::PrivateMB($p.Handle), 1)
    CpuPct = [math]::Round(100 * ($cpu - $lastCpu) / ($t - $lastT) / $cpus, 2); Handles = $p.HandleCount; Gdi = [W]::GetGuiResources($p.Handle, 0) }
  if ($Log) { $row | Export-Csv $Log -Append -NoTypeInformation }
  $rows += $row; $lastCpu = $cpu; $lastT = $t
}
$t = $clock.Elapsed.TotalSeconds; $f = [W]::GetWindowLongPtrW($ctl, -21).ToInt64() - $f0; $d1 = Dwm
$one = 100 * ($lastCpu - $cpu0) / $t; $mb = $rows.MB | Measure-Object -Minimum -Maximum
[pscustomobject]@{
  'Minutes measured'          = [math]::Round($t / 60, 1)
  'App age (minutes)'         = [math]::Round(((Get-Date) - $p.StartTime).TotalMinutes, 1)
  'Memory now (MB)'           = $rows[-1].MB
  'Memory min / max (MB)'     = "$($mb.Minimum) / $($mb.Maximum)"
  'CPU average (Task Manager)' = "$([math]::Round($one / $cpus, 2))%"
  'CPU highest sample'        = "$(($rows.CpuPct | Measure-Object -Maximum).Maximum)%"
  'CPU share of one core'     = "$([math]::Round($one, 1))%"
  'Frames per second'         = [math]::Round($f / $t, 1)
  'Handles / GDI first'       = "$($rows[0].Handles) / $($rows[0].Gdi)"
  'Handles / GDI last'        = "$($rows[-1].Handles) / $($rows[-1].Gdi)"
  'Windows dwm.exe CPU'       = "$([math]::Round(100 * ($d1.Cpu - $d0.Cpu) / ($d1.At - $d0.At) / $cpus, 2))%"
  'Windows dwm.exe memory (MB)' = [math]::Round($d1.Mem)
} | Format-List
