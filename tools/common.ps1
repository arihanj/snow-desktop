# Shared Win32 helpers for the measuring and testing scripts.
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing @'
using System; using System.Text; using System.Threading; using System.Runtime.InteropServices;
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] struct MEM { public uint cb, faults; public UIntPtr peakWs, ws, a, b, c, d, pagefile, peakPagefile, priv, privWs; public ulong shared; }
  [StructLayout(LayoutKind.Sequential)] struct LII { public uint cb, time; }
  [StructLayout(LayoutKind.Explicit, Size = 40)] struct INPUT { [FieldOffset(0)] public uint type; [FieldOffset(8)] public int dx; [FieldOffset(12)] public int dy; [FieldOffset(16)] public int data; [FieldOffset(20)] public uint flags; }
  [DllImport("kernel32.dll")] static extern bool K32GetProcessMemoryInfo(IntPtr p, ref MEM m, uint cb);
  [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LII l);
  [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] i, int cb);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  // PowerShell turns $null into an empty title, so the null has to be passed from here.
  public static IntPtr Find(string c) { return FindWindowW(c, null); }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string c, string t);
  // First visible window of this class that belongs to this process. Other programs keep hidden menus around.
  public static IntPtr FindOf(string c, uint pid) { var h = IntPtr.Zero; while ((h = FindWindowExW(IntPtr.Zero, h, c, null)) != IntPtr.Zero) if (IsWindowVisible(h) && Pid(h) == pid) return h; return h; }
  [DllImport("user32.dll")] public static extern IntPtr GetWindowLongPtrW(IntPtr h, int i);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr GetPropW(IntPtr h, string s);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h, uint cmd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr p, uint f);
  [DllImport("shell32.dll")] public static extern int SHQueryUserNotificationState(out int s);
  public static double PrivateMB(IntPtr p) { var m = new MEM(); m.cb = (uint)Marshal.SizeOf(typeof(MEM)); K32GetProcessMemoryInfo(p, ref m, m.cb); return m.privWs.ToUInt64() / 1048576.0; }
  public static uint IdleMs() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (uint)Environment.TickCount - l.time; }
  [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr m);
  [DllImport("user32.dll")] static extern bool GetMenuItemRect(IntPtr h, IntPtr m, uint i, out RECT r);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetMenuStringW(IntPtr m, uint i, StringBuilder s, int n, uint f);
  // Item texts of an open popup menu (0x1E1 = MN_GETHMENU).
  public static string[] Items(IntPtr h) { var m = SendMessageW(h, 0x1E1, IntPtr.Zero, IntPtr.Zero); var a = new string[Math.Max(0, GetMenuItemCount(m))];
    for (uint i = 0; i < a.Length; i++) { var s = new StringBuilder(200); GetMenuStringW(m, i, s, 200, 0x400); a[i] = s.ToString().Replace("&", ""); } return a; }
  public static POINT ItemAt(IntPtr h, int i) { RECT r; GetMenuItemRect(IntPtr.Zero, SendMessageW(h, 0x1E1, IntPtr.Zero, IntPtr.Zero), (uint)i, out r); return new POINT { X = (r.L + r.R) / 2, Y = (r.T + r.B) / 2 }; }
  [StructLayout(LayoutKind.Sequential)] struct NID { public uint cb; public IntPtr h; public uint id; public Guid g; }
  [DllImport("shell32.dll")] static extern int Shell_NotifyIconGetRect(ref NID n, out RECT r);
  // Where Explorer draws our tray icon, or the ^ arrow while the icon is hidden behind it.
  public static RECT IconRect(IntPtr h) { var n = new NID { h = h, id = 1 }; n.cb = (uint)Marshal.SizeOf(typeof(NID)); RECT r; int hr = Shell_NotifyIconGetRect(ref n, out r); if (hr != 0) throw new Exception("No tray icon, code " + hr); return r; }
  public static string Class(IntPtr h) { var s = new StringBuilder(200); GetClassNameW(h, s, 200); return s.ToString(); }
  public static uint Pid(IntPtr h) { uint p; GetWindowThreadProcessId(h, out p); return p; }
  public static IntPtr At(int x, int y) { return WindowFromPoint(new POINT { X = x, Y = y }); }
  // True if a visible window of this class is stacked above h.
  public static bool Above(IntPtr h, string cls) { for (h = GetWindow(h, 3); h != IntPtr.Zero; h = GetWindow(h, 3)) if (IsWindowVisible(h) && Class(h) == cls) return true; return false; }
  public static int Notify() { int s; SHQueryUserNotificationState(out s); return s; }
  // A real mouse event, the same path a physical mouse takes.
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int n);
  // The user's open windows, front to back.
  public static IntPtr[] Apps() { var a = new System.Collections.Generic.List<IntPtr>(); int c;
    for (var h = FindWindowExW(IntPtr.Zero, IntPtr.Zero, null, null); h != IntPtr.Zero; h = GetWindow(h, 2)) {
      if (!IsWindowVisible(h) || IsIconic(h) || (GetWindowLongPtrW(h, -20).ToInt64() & 0x8000088) != 0) continue;
      DwmGetWindowAttribute(h, 14, out c, 4); if (c == 0 && Class(h) != "Progman") a.Add(h); }
    return a.ToArray(); }
  [DllImport("user32.dll")] static extern bool ShowWindowAsync(IntPtr h, int c);
  // Minimises exactly these windows. The "show desktop" command is a toggle, so it can do the opposite.
  public static void Desktop(IntPtr[] apps) { foreach (var h in apps) ShowWindowAsync(h, 7); Pump(1200); }
  // Opens them again and puts them back in that order. Minimising mixes them up and leaves taskbar buttons flashing, which keeps
  // an auto-hide taskbar open. Windows only allows this right after a click on a window of ours, so there is one click for each.
  public static void PutBack(IntPtr[] apps) {
    foreach (var h in apps) if (IsIconic(h)) { ShowWindowAsync(h, 9); Pump(300); }
    using (var f = new System.Windows.Forms.Form { ShowInTaskbar = false, TopMost = true, StartPosition = System.Windows.Forms.FormStartPosition.Manual, Bounds = new System.Drawing.Rectangle(300, 300, 400, 300) }) {
      f.Show(); Pump(200); for (int i = apps.Length - 1; i >= 0; i--) { Click(500, 500); SetForegroundWindow(apps[i]); Pump(150); } } }
  static void Mouse(int x, int y, uint flags) {
    int w = GetSystemMetrics(0), h = GetSystemMetrics(1);
    var i = new INPUT { type = 0, dx = (int)((x * 65536L + w / 2) / w), dy = (int)((y * 65536L + h / 2) / h), flags = 0x8001 | flags };
    if (SendInput(1, new[] { i }, Marshal.SizeOf(typeof(INPUT))) != 1) throw new Exception("Windows refused the test mouse event.");
  }
  public static void Move(int x, int y) { Mouse(x, y, 0); }
  public static void Button(bool down) { Press(down ? 2u : 4u); }
  public static void RightButton(bool down) { Press(down ? 8u : 16u); }
  static void Press(uint flags) { var i = new INPUT { flags = flags }; if (SendInput(1, new[] { i }, Marshal.SizeOf(typeof(INPUT))) != 1) throw new Exception("Windows refused the test mouse event."); }
  public static void Wheel(int notches) { var i = new INPUT { flags = 0x800 }; i.data = notches * 120; if (SendInput(1, new[] { i }, Marshal.SizeOf(typeof(INPUT))) != 1) throw new Exception("Windows refused the test mouse event."); }
  // Holds Alt+Tab open for a while, then cancels it.
  public static void AltTab(int ms) { keybd_event(0x12, 0, 0, UIntPtr.Zero); keybd_event(9, 0, 0, UIntPtr.Zero); keybd_event(9, 0, 2, UIntPtr.Zero); Pump(ms); Seen = FindOf("XamlExplorerHostIslandWindow", Pid(Find("Shell_TrayWnd"))) != IntPtr.Zero; Escape(); keybd_event(0x12, 0, 2, UIntPtr.Zero); Pump(500); }
  public static bool Seen;
  public static void Click(int x, int y) { Mouse(x, y, 0); Pump(60); Mouse(x, y, 2); Pump(40); Mouse(x, y, 4); Pump(120); }
  public static void RightClick(int x, int y) { Mouse(x, y, 0); Pump(60); Mouse(x, y, 8); Pump(40); Mouse(x, y, 16); Pump(120); }
  public static void Escape() { keybd_event(27, 0, 0, UIntPtr.Zero); keybd_event(27, 0, 2, UIntPtr.Zero); Pump(200); }
  public static void Pump(int ms) { var end = Environment.TickCount + ms; do { System.Windows.Forms.Application.DoEvents(); Thread.Sleep(5); } while (Environment.TickCount - end < 0); }
}
'@
[void][W]::SetThreadDpiAwarenessContext([IntPtr](-4))
