# FORGE E2E: real Win32 window probe (ASCII only inside C# block).
#   powershell -ExecutionPolicy Bypass -File win32.ps1 -Action probe
#   powershell -ExecutionPolicy Bypass -File win32.ps1 -Action click
param([string]$Action = 'probe', [int]$ProcId = 0, [int]$X = 0, [int]$Y = 0, [int]$W = 0, [int]$H = 0, [long]$Hwnd = 0)

Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public class ForgeWin {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }

  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint a, uint b, ref RECT r, uint c);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint flags);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);

  // Escape every non-ASCII char so stdout stays pure ASCII (PS 5.1 pipes use OEM encoding).
  static string J(string s) {
    if (s == null) s = "";
    StringBuilder b = new StringBuilder("\"");
    foreach (char ch in s) {
      if (ch == '\\') b.Append("\\\\");
      else if (ch == '"') b.Append("\\\"");
      else if (ch == '\r' || ch == '\n') { }
      else if (ch < 32 || ch > 126) b.Append("\\u" + ((int)ch).ToString("x4"));
      else b.Append(ch);
    }
    return b.Append("\"").ToString();
  }

  static List<string> rows = new List<string>();
  static bool Collect(IntPtr h, IntPtr l) {
    uint pid; GetWindowThreadProcessId(h, out pid);
    StringBuilder t = new StringBuilder(512); GetWindowText(h, t, 512);
    string title = t.ToString();
    if (title.StartsWith("Sparky")) {
      StringBuilder c = new StringBuilder(256); GetClassName(h, c, 256);
      RECT r; GetWindowRect(h, out r);
      rows.Add("{\"title\":" + J(title) + ",\"class\":" + J(c.ToString()) +
        ",\"pid\":" + pid + ",\"hwnd\":" + h.ToInt64() +
        ",\"visible\":" + (IsWindowVisible(h) ? "true" : "false") +
        ",\"x\":" + r.Left + ",\"y\":" + r.Top +
        ",\"w\":" + (r.Right - r.Left) + ",\"h\":" + (r.Bottom - r.Top) + "}");
    }
    return true;
  }

  public static string Rows() {
    rows.Clear();
    EnumWindows(new EnumProc(Collect), IntPtr.Zero);
    return string.Join(",", rows.ToArray());
  }

  public static string WorkArea() {
    RECT r = new RECT();
    SystemParametersInfo(0x0030, 0, ref r, 0);
    return "{\"x\":" + r.Left + ",\"y\":" + r.Top + ",\"w\":" + (r.Right - r.Left) +
      ",\"h\":" + (r.Bottom - r.Top) + ",\"screenW\":" + GetSystemMetrics(0) +
      ",\"screenH\":" + GetSystemMetrics(1) + "}";
  }

  static IntPtr target = IntPtr.Zero;
  static RECT petRect = new RECT();
  static int targetPid = 0;
  static bool FindPet(IntPtr h, IntPtr l) {
    StringBuilder t = new StringBuilder(512); GetWindowText(h, t, 512);
    uint pid; GetWindowThreadProcessId(h, out pid);
    if (t.ToString() == "Sparky Learn Anything" && (targetPid == 0 || (int)pid == targetPid)) {
      // Prefer visible pet window; keep looking for another if hidden.
      if (target == IntPtr.Zero || IsWindowVisible(h)) { target = h; GetWindowRect(h, out petRect); }
    }
    return true;
  }

  public static string MovePet(int pid, int x, int y) {
    target = IntPtr.Zero; targetPid = pid;
    EnumWindows(new EnumProc(FindPet), IntPtr.Zero);
    targetPid = 0;
    if (target == IntPtr.Zero) return "{\"moved\":false,\"reason\":\"pet window not found\"}";
    bool ok = SetWindowPos(target, IntPtr.Zero, x, y, 0, 0, 0x0001 | 0x0004 | 0x0010);
    return "{\"moved\":" + (ok ? "true" : "false") + ",\"hwnd\":" + target.ToInt64() + ",\"pid\":" + pid + "}";
  }

  public static string FocusOther(int pid) {
    // Focus the always-on-top pet window (not the board) to genuinely blur the board.
    target = IntPtr.Zero; targetPid = pid;
    EnumWindows(new EnumProc(FindPet), IntPtr.Zero);
    targetPid = 0;
    if (target == IntPtr.Zero) return "{\"focused\":false,\"reason\":\"pet window not found\"}";
    bool ok = SetForegroundWindow(target);
    return "{\"focused\":" + (ok ? "true" : "false") + ",\"hwnd\":" + target.ToInt64() + "}";
  }

  public static string ClickPet(int pid) {
    target = IntPtr.Zero; targetPid = pid;
    EnumWindows(new EnumProc(FindPet), IntPtr.Zero);
    targetPid = 0;
    if (target == IntPtr.Zero) return "{\"clicked\":false,\"reason\":\"pet window not found\"}";
    int x = (petRect.Left + petRect.Right) / 2, y = (petRect.Top + petRect.Bottom) / 2;
    SetCursorPos(x, y);
    System.Threading.Thread.Sleep(120);
    mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
    System.Threading.Thread.Sleep(60);
    mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
    return "{\"clicked\":true,\"x\":" + x + ",\"y\":" + y + ",\"hwnd\":" + target.ToInt64() + "}";
  }

  public static string Foreground() {
    IntPtr h = GetForegroundWindow();
    StringBuilder t = new StringBuilder(512); GetWindowText(h, t, 512);
    uint pid; GetWindowThreadProcessId(h, out pid);
    POINT pt; GetCursorPos(out pt);
    return "{\"hwnd\":" + h.ToInt64() + ",\"title\":" + J(t.ToString()) + ",\"pid\":" + pid + ",\"cursorX\":" + pt.X + ",\"cursorY\":" + pt.Y + "}";
  }

  public static string HitTest(int x, int y) {
    POINT pt; pt.X = x; pt.Y = y;
    IntPtr h = WindowFromPoint(pt);
    IntPtr root = GetAncestor(h, 2);
    StringBuilder t = new StringBuilder(512); GetWindowText(root != IntPtr.Zero ? root : h, t, 512);
    uint pid; GetWindowThreadProcessId(h, out pid);
    return "{\"hwnd\":" + h.ToInt64() + ",\"root\":" + root.ToInt64() + ",\"title\":" + J(t.ToString()) + ",\"pid\":" + pid + "}";
  }

  public static string SetRect(long hwnd, int x, int y, int w, int h) {
    bool ok = SetWindowPos((IntPtr)hwnd, IntPtr.Zero, x, y, w, h, 0x0004 | 0x0010);
    RECT r; GetWindowRect((IntPtr)hwnd, out r);
    return "{\"ok\":" + (ok ? "true" : "false") + ",\"x\":" + r.Left + ",\"y\":" + r.Top +
      ",\"w\":" + (r.Right - r.Left) + ",\"h\":" + (r.Bottom - r.Top) + "}";
  }

  public static string ClickOutside() {
    // Board is anchored bottom-right (x >= ~580 on 1920x1080); click the desktop at left.
    int x = 80, y = 300;
    SetCursorPos(x, y);
    System.Threading.Thread.Sleep(120);
    mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
    System.Threading.Thread.Sleep(50);
    mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
    return "{\"clicked\":true,\"x\":" + x + ",\"y\":" + y + "}";
  }
}
'@ -ErrorAction Stop

switch ($Action) {
  'click' { [ForgeWin]::ClickPet($ProcId) }
  'move-pet' { [ForgeWin]::MovePet($ProcId, $X, $Y) }
  'click-outside' { [ForgeWin]::ClickOutside() }
  'hit-test' { [ForgeWin]::HitTest($X, $Y) }
  'fg' { [ForgeWin]::Foreground() }
  'focus-pet' { [ForgeWin]::FocusOther($ProcId) }
  'set-rect' { [ForgeWin]::SetRect($Hwnd, $X, $Y, $W, $H) }
  default {
    $wa = [ForgeWin]::WorkArea()
    $rows = [ForgeWin]::Rows()
    '{"workArea":' + $wa + ',"windows":[' + $rows + ']}'
  }
}
