# FORGE E2E: real Win32 window probe (ASCII only inside C# block).
#   powershell -ExecutionPolicy Bypass -File win32.ps1 -Action probe
#   powershell -ExecutionPolicy Bypass -File win32.ps1 -Action click
param([string]$Action = 'probe')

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
  static bool FindPet(IntPtr h, IntPtr l) {
    StringBuilder t = new StringBuilder(512); GetWindowText(h, t, 512);
    if (t.ToString() == "Sparky Learn Anything" && IsWindowVisible(h)) {
      target = h; GetWindowRect(h, out petRect);
    }
    return true;
  }

  // WebView only accepts real input, not PostMessage.
  public static string ClickPet() {
    target = IntPtr.Zero;
    EnumWindows(new EnumProc(FindPet), IntPtr.Zero);
    if (target == IntPtr.Zero) return "{\"clicked\":false,\"reason\":\"pet window not found\"}";
    int x = (petRect.Left + petRect.Right) / 2, y = (petRect.Top + petRect.Bottom) / 2;
    SetCursorPos(x, y);
    System.Threading.Thread.Sleep(120);
    mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
    System.Threading.Thread.Sleep(60);
    mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
    return "{\"clicked\":true,\"x\":" + x + ",\"y\":" + y + ",\"hwnd\":" + target.ToInt64() + "}";
  }
}
'@ -ErrorAction Stop

switch ($Action) {
  'click' { [ForgeWin]::ClickPet() }
  default {
    $wa = [ForgeWin]::WorkArea()
    $rows = [ForgeWin]::Rows()
    '{"workArea":' + $wa + ',"windows":[' + $rows + ']}'
  }
}
