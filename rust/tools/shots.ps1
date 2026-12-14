# Pictures of a process's windows without touching the mouse or the front window.
param([int]$Id, [string]$Out, [string]$Tag = "w")
Add-Type -ReferencedAssemblies System.Drawing @"
using System; using System.Collections.Generic; using System.Drawing; using System.Runtime.InteropServices;
public static class Shots {
 [StructLayout(LayoutKind.Sequential)] public struct R { public int L,T,Rt,B; }
 delegate bool P(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr v);
 public static List<string> Take(uint pid, string path) {
  SetProcessDpiAwarenessContext((IntPtr)(-4)); var list = new List<string>(); int n = 0;
  EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); R r;
   if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r) && r.Rt - r.L > 20 && r.B - r.T > 20) {
    using (var b = new Bitmap(r.Rt - r.L, r.B - r.T)) { using (var g = Graphics.FromImage(b)) { g.Clear(Color.FromArgb(0x5E,0x6E,0x7E)); using (var t = new Bitmap(b.Width, b.Height, System.Drawing.Imaging.PixelFormat.Format32bppPArgb)) { using (var tg = Graphics.FromImage(t)) { var dc = tg.GetHdc(); PrintWindow(h, dc, 2); tg.ReleaseHdc(dc); } g.DrawImage(t, 0, 0); } }
     string f = path + "-" + (n++) + ".png"; b.Save(f); list.Add(f + " " + r.L + "," + r.T + " " + b.Width + "x" + b.Height); } }
   return true; }, IntPtr.Zero); return list; } }
"@
[Shots]::Take($Id, "$Out\$Tag")
