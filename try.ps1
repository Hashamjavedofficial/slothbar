# Ends programs from overlays and opens the disk overlay, on a machine of GitHub.
param([string]$Exe, [string]$Steps = 'steps.ps1')
$ErrorActionPreference = 'Stop'
$out = Join-Path $PSScriptRoot 'results'; [void](New-Item -ItemType Directory $out -Force)
$report = Join-Path $out 'report.txt'; Set-Content $report 'start'
function Say($text) { Write-Host $text; Add-Content $report $text }
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Win {
  delegate bool Each(IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr w, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr w, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint p);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out RECT r);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr w);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr w, int i);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr w);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref POINT p);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, uint m, IntPtr a, IntPtr b);
  [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr w, uint m, IntPtr a, IntPtr b, uint f, uint ms, out IntPtr r);
  [DllImport("user32.dll")] static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr w);
  [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr w, IntPtr c);
  [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr c, int x, int y);
  [StructLayout(LayoutKind.Sequential)] struct APPBAR { public int Size; public IntPtr Window; public uint Message, Edge; public RECT Area; public IntPtr Value; }
  [DllImport("shell32.dll")] static extern IntPtr SHAppBarMessage(uint m, ref APPBAR d);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string c, string n);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint f);
  // Lifts a window above the others without activating it, and lets it go again.
  public static void Above(IntPtr w, bool on) { SetWindowPos(w, new IntPtr(on ? -1 : -2), 0, 0, 0, 0, 0x13); }
  public static void Button(bool down, bool swapped) { mouse_event(down ? (swapped ? 8u : 2u) : (swapped ? 16u : 4u), 0, 0, 0, UIntPtr.Zero); }
  public static void Wheel(int by) { mouse_event(0x800, 0, 0, unchecked((uint)by), UIntPtr.Zero); }
  public static bool HasIcon(IntPtr w, int kind) { IntPtr i; return SendMessageTimeout(w, 0x7F, new IntPtr(kind), IntPtr.Zero, 0, 2000, out i) != IntPtr.Zero && i != IntPtr.Zero; }
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr w, int a, out RECT r, int size);
  // The part of a window that is really visible, without the shadow around it.
  public static RECT Frame(IntPtr w) { RECT r; if (DwmGetWindowAttribute(w, 9, out r, 16) != 0) GetWindowRect(w, out r); return r; }
  public static void MouseClick(bool swapped) { mouse_event(swapped ? 8u : 2u, 0, 0, 0, UIntPtr.Zero); mouse_event(swapped ? 16u : 4u, 0, 0, 0, UIntPtr.Zero); }
  public static int[] Pointer() { POINT p; GetCursorPos(out p); return new[] { p.X, p.Y }; }
  // Presses keys together. Only call it while the window that should get them is in front.
  public static void Chord(byte[] keys) { foreach (var k in keys) keybd_event(k, 0, 0, UIntPtr.Zero); for (int i = keys.Length - 1; i >= 0; i--) keybd_event(keys[i], 0, 2, UIntPtr.Zero); }
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr w, out RECT r);
  [StructLayout(LayoutKind.Sequential)] struct LAST { public uint Size; public uint Time; }
  [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LAST l);
  // The time of the last input of any kind, and the time now, both in ms since Windows started.
  public static uint LastInput() { LAST l; l.Size = 8; l.Time = 0; GetLastInputInfo(ref l); return l.Time; }
  public static uint Now() { return unchecked((uint)Environment.TickCount); }
  public static string Under() { POINT p; uint owner; GetCursorPos(out p); var w = WindowFromPoint(p); GetWindowThreadProcessId(w, out owner); return "window class '" + Class(w) + "' of process " + owner + " at " + p.X + "," + p.Y; }
  public static void Escape() { keybd_event(27, 1, 0, UIntPtr.Zero); keybd_event(27, 1, 2, UIntPtr.Zero); }
  public static string Pixel(int x, int y) { var c = GetDC(IntPtr.Zero); var p = GetPixel(c, x, y); ReleaseDC(IntPtr.Zero, c); return p.ToString("x6"); }
  public static void PhysicalPixels() { SetProcessDpiAwarenessContext(new IntPtr(-4)); }
  public static string Class(IntPtr w) { var s = new StringBuilder(99); GetClassName(w, s, 99); return s.ToString(); }
  public static string Title(IntPtr w) { var s = new StringBuilder(99); GetWindowText(w, s, 99); return s.ToString(); }
  public static int Style(IntPtr w) { return GetWindowLong(w, -20); }
  public static IntPtr[] Of(uint process) {
    var found = new List<IntPtr>();
    EnumWindows((w, l) => { uint p; GetWindowThreadProcessId(w, out p); if (p == process) found.Add(w); return true; }, IntPtr.Zero);
    return found.ToArray();
  }
  public static IntPtr[] Taskbars() {
    var found = new List<IntPtr>();
    EnumWindows((w, l) => { var c = Class(w); if ((c == "Shell_TrayWnd" || c == "Shell_SecondaryTrayWnd") && IsWindowVisible(w)) found.Add(w); return true; }, IntPtr.Zero);
    return found.ToArray();
  }
  public static uint Owner(IntPtr w) { uint p; GetWindowThreadProcessId(w, out p); return p; }
  public static bool PointerOver(uint process) { POINT p; uint owner; GetCursorPos(out p); GetWindowThreadProcessId(WindowFromPoint(p), out owner); return owner == process; }
  // Sends a message that does nothing, and waits at most two seconds for the answer.
  public static bool Answers(IntPtr w) { IntPtr r; return SendMessageTimeout(w, 0, IntPtr.Zero, IntPtr.Zero, 0, 2000, out r) != IntPtr.Zero; }
}
'@
[Win]::PhysicalPixels()
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$swapped = [Windows.Forms.SystemInformation]::MouseButtonsSwapped
function Bounds($w) { $r = New-Object Win+RECT; [void][Win]::GetWindowRect($w, [ref]$r); $r }
function Mine { [Win]::Of($slothbar.Id) }
function Strips { Mine | Where-Object { [Win]::Class($_) -eq 'SlothBarStrip' -and [Win]::IsWindowVisible($_) } }
function Overlay { Mine | Where-Object { [Win]::Title($_) -like 'SlothBar ?*' -and [Win]::Class($_) -eq 'Window Class' -and [Win]::IsWindowVisible($_) } | Select-Object -First 1 }
function Pump($ms) { $w = [Diagnostics.Stopwatch]::StartNew(); do { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 5 } while ($w.ElapsedMilliseconds -lt $ms) }
function WaitFor($seconds, $test) { $w = [Diagnostics.Stopwatch]::StartNew(); while ($w.Elapsed.TotalSeconds -lt $seconds) { if (& $test) { return $w.ElapsedMilliseconds }; Pump 5 }; -1 }
function InFront($w) { [Win]::GetForegroundWindow() -eq $w }
function Used($title) { $slothbar.Refresh(); Say ("{0}: private bytes {1:n1} MB, threads {2}, handles {3}" -f $title, ($slothbar.PrivateMemorySize64 / 1MB), $slothbar.Threads.Count, $slothbar.HandleCount) }
# Quits like Windows does at sign-out, so that SlothBar saves its data and leaves.
function Quit($process) {
  foreach ($w in [Win]::Of($process.Id) | Where-Object { [Win]::Class($_) -eq 'SlothBarController' }) { [void][Win]::PostMessage($w, 0x16, [IntPtr]1, [IntPtr]0) }
  $process.WaitForExit(10000)
}
# Clicks only if the window under the pointer is SlothBar's.
function ClickHere { if ([Win]::PointerOver($slothbar.Id)) { [Win]::MouseClick($swapped); $script:clicked = [Win]::Now(); $true } else { Say "not clicked, under the pointer is $([Win]::Under())"; $false } }
# Whether somebody used the mouse or keyboard since the script's last click.
function Disturbed { $late = [int64][Win]::LastInput() - [int64]$script:clicked; if ($late -gt 60) { Say "mouse or keyboard used $late ms after the script's click"; $true } else { $false } }
function Alive($window) { $r = Bounds $window; [Win]::IsWindowVisible($window) -and ($r.R - $r.L) -gt 50 }
function Away { $a = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea; [void][Win]::SetCursorPos($a.Left + 60, $a.Top + 60) }
# Points at the first metric of a strip, waits, clicks, and says how long the overlay took.
function Open($strip, $name) {
  $r = Bounds $strip; $scale = [Win]::GetDpiForWindow($strip) / 96
  [void][Win]::SetCursorPos([int]($r.L + 22 * $scale), [int](($r.T + $r.B) / 2)); Pump 900
  $w = [Diagnostics.Stopwatch]::StartNew(); if (-not (ClickHere)) { return $null }
  [void](WaitFor 5 { $script:found = Overlay; $null -ne $script:found }); $ms = $w.ElapsedMilliseconds
  if (-not $script:found) { Say "$name`: no overlay"; return $null }
  $title = [Win]::Title($script:found); Pump 500
  if (-not (Alive $script:found)) { Say "$name`: seen about $ms ms after the click, then it closed. Used by a person: $(Disturbed)"; return $null }
  Say "$name`: '$title' seen about $ms ms after the click, in front: $(InFront $script:found)"
  $script:found
}

function OpenPatiently($strip, $name) {
  foreach ($try in 1..3) {
    $window = Open $strip "$name, try $try"; if ($window) { return $window }
    if (Overlay) { [void][Win]::PostMessage((Overlay), 0x10, [IntPtr]0, [IntPtr]0) }
    Away; Pump 1500
  }
}

$slothbar = $null; $clicked = 0
function Program($name, $kind, $code) { $file = Join-Path $out "$name.exe"; Add-Type -TypeDefinition $code -OutputAssembly $file -OutputType $kind -ReferencedAssemblies System.Windows.Forms, System.Drawing; $file }
$busy = 'for (int i = 0; i < BUSY; i++) { var t = new System.Threading.Thread(() => { while (true) { } }); t.IsBackground = true; t.Priority = System.Threading.ThreadPriority.BelowNormal; t.Start(); }'
$form = 'using System; using System.Windows.Forms; static class P { [STAThread] static void Main() { BUSYCODE var f = new Form(); f.Text = "NAME"; f.Width = 300; f.Height = 200; f.StartPosition = FormStartPosition.Manual; f.Left = 700; f.Top = 40; f.FormClosing += (s, e) => { System.IO.File.AppendAllText(@"LOG", "NAME was asked: " + e.CloseReason + "\n"); e.Cancel = CANCEL; }; Application.Run(f); } }'
$asked = Join-Path $out 'asked.txt'; Set-Content $asked ''
$polite = Program 'aapolite' 'WindowsApplication' ($form.Replace('BUSYCODE', $busy).Replace('BUSY', '1').Replace('NAME', 'aapolite').Replace('LOG', $asked).Replace('CANCEL', 'false'))
$stubborn = Program 'aastubborn' 'WindowsApplication' ($form.Replace('BUSYCODE', $busy).Replace('BUSY', '1').Replace('NAME', 'aastubborn').Replace('LOG', $asked).Replace('CANCEL', 'true'))
$writer = Program 'aawriter' 'WindowsApplication' ('static class P { static void Main() { var b = new byte[4000000]; while (true) { System.IO.File.WriteAllBytes(@"FILE", b); System.IO.File.ReadAllBytes(@"FILE"); System.Threading.Thread.Sleep(100); } } }'.Replace('FILE', (Join-Path $out 'written.bin')))
function Picture($name) { $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $p = New-Object Drawing.Bitmap $b.Width, $b.Height; $g = [Drawing.Graphics]::FromImage($p); $g.CopyFromScreen(0, 0, 0, 0, $p.Size); $g.Dispose(); $p.Save((Join-Path $out "$name.png")); $p.Dispose() }
# Points at a place inside the overlay and clicks it. Only SlothBar's own windows are clicked.
function At($x, $y, $click = $true) { $r = Bounds (Overlay); [void][Win]::SetCursorPos($r.L + $x - 2, $r.T + $y); Pump 150; [void][Win]::SetCursorPos($r.L + $x, $r.T + $y); Pump 500; if ($click) { [void](ClickHere); Pump 600 } }
function CloseOverlay { if (Overlay) { [void][Win]::PostMessage((Overlay), 0x10, [IntPtr]0, [IntPtr]0); [void](WaitFor 3 { -not (Overlay) }) }; Away; Pump 800 }
function Size($name) { $r = Bounds (Overlay); Say "$name`: overlay $($r.L),$($r.T) $($r.R - $r.L)x$($r.B - $r.T), scale $([Win]::GetDpiForWindow((Overlay)))" }
try {
  $data = Join-Path $out 'data'; [void](New-Item -ItemType Directory $data -Force)
  $items = @(@('cpu', 'far_left'), @('disk', 'near_notifications'))
  [IO.File]::WriteAllText((Join-Path $data 'settings.toml'), "onboarded = true`n[usage]`nrecord_disk_use = true`n[layout]`n" + (($items | ForEach-Object { "[[layout.items]]`nmetric = `"$($_[0])`"`nplacement = `"$($_[1])`"`n" }) -join ''))
  $env:SLOTHBAR_DATA_DIR = $data
  $slothbar = Start-Process $Exe '--background' -PassThru -RedirectStandardError (Join-Path $out 'log.txt') -RedirectStandardOutput (Join-Path $out 'out.txt'); [void]$slothbar.Handle
  Away; $first = WaitFor 20 { @(Strips).Count -gt 1 }; Pump 4000
  $strips = @(Strips | Sort-Object { (Bounds $_).L }); Say "strips: $($strips.Count) after $first ms"
  if ($strips.Count -lt 2) { Picture 'no-strips'; throw 'too few strips' }
  $cpu = $strips[0]; $disk = $strips[1]
  . (Join-Path $PSScriptRoot $Steps)
}
catch { Say "the test stopped: $_ $($_.InvocationInfo.PositionMessage)"; Picture 'stopped' }
finally {
  Get-Process aapolite, aastubborn, aawriter -ErrorAction SilentlyContinue | Stop-Process -Force
  if ($slothbar -and -not $slothbar.HasExited) { Say "SlothBar quit by itself: $(Quit $slothbar)" } else { Say 'SlothBar had already ended' }
  Say "asked: $(Get-Content $asked -Raw)"
  Get-Content (Join-Path $out 'log.txt') | Where-Object { $_ -match 'WARN|ERROR|panicked' } | Select-Object -First 30 | ForEach-Object { Say $_ }
}
