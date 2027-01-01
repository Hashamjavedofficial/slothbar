# Ninth SlothBar test, about one minute once nobody uses the mouse or keyboard: the edges of overlays, and how fast the first ones open.
# The installed copy is quit first and started again at the end. It is not changed, and neither are its settings.
# The test works in its own folder and changes no setting of Windows. It moves the mouse, clicks only on SlothBar's own
# windows, and presses Escape only while SlothBar is in front. A plain green window covers the desktop meanwhile, so
# that no other program is in the pictures.
param([string]$Exe = (Join-Path $PSScriptRoot 'slothbar-9.exe'), [string]$Installed = (Join-Path $env:LOCALAPPDATA 'Programs\SlothBar\slothbar.exe'))
$ErrorActionPreference = 'Stop'
$out = Join-Path $PSScriptRoot ('results-9-' + (Get-Date -Format 'HHmmss')); [void](New-Item -ItemType Directory $out)
$report = Join-Path $out 'report.txt'; Set-Content $report "SlothBar ninth test, $(Get-Date -Format s), Windows $([Environment]::OSVersion.Version)"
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
function Hex($picture, $xs, $y) { (($xs | ForEach-Object { $picture.GetPixel($_, $y).ToArgb().ToString('x8').Substring(2) }) -join ' ') }
function Edges($window, $name) {
  if (-not (Alive $window)) { Say "$name`: the overlay is gone"; return $false }
  $r = Bounds $window; $c = New-Object Win+RECT; [void][Win]::GetClientRect($window, [ref]$c); $p = New-Object Win+POINT; [void][Win]::ClientToScreen($window, [ref]$p); $f = [Win]::Frame($window)
  Say "$name`: window $($r.L),$($r.T) to $($r.R),$($r.B), content at $($p.X),$($p.Y) size $($c.R)x$($c.B), frame $($f.L),$($f.T) to $($f.R),$($f.B), scale $([Win]::GetDpiForWindow($window))"
  $width = $r.R - $r.L + 20; $height = $r.B - $r.T + 20
  $picture = New-Object Drawing.Bitmap $width, $height; $graphics = [Drawing.Graphics]::FromImage($picture)
  $graphics.CopyFromScreen($r.L - 10, $r.T - 10, 0, 0, $picture.Size); $graphics.Dispose(); 
  if (-not (Alive $window)) { Say "$name`: the overlay went away during the picture"; $picture.Dispose(); return $false }
  $picture.Save((Join-Path $out "$name.png"))
  $red = 0; foreach ($y in 0..13 + ($height - 14)..($height - 1)) { foreach ($x in 0..($width - 1)) { $q = $picture.GetPixel($x, $y); if ($q.R -gt 150 -and $q.G -lt 110 -and $q.B -lt 110) { $red++ } } }
  Say "$name`: red pixels at the top and bottom edges: $red (0 expected)"
  $middle = [int]($width / 2)
  Say "$name`: down through the top edge    $((6..14 | ForEach-Object { Hex $picture @($middle) $_ }) -join ' ')"
  Say "$name`: down through the bottom edge $((($height - 15)..($height - 7) | ForEach-Object { Hex $picture @($middle) $_ }) -join ' ')"
  Say "$name`: across the left edge  $(Hex $picture (6..14) ([int]($height / 2)))"
  Say "$name`: across the right edge $(Hex $picture (($width - 15)..($width - 7)) ([int]($height / 2)))"
  Say "$name`: top left corner"; foreach ($y in 8..19) { Say "  $(Hex $picture (8..21) $y)" }
  Say "$name`: top right corner"; foreach ($y in 8..19) { Say "  $(Hex $picture (($width - 22)..($width - 9)) $y)" }
  $picture.Dispose(); $true
}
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

$covers = @(); $slothbar = $null; $wasRunning = $false; $pointer = [Win]::Pointer()
try {
  Write-Host 'waiting until nobody has used the mouse or keyboard for 8 seconds'
  $calm = WaitFor 120 { ([int64][Win]::Now() - [int64][Win]::LastInput()) -gt 8000 }
  if ($calm -lt 0) { throw 'the mouse or keyboard was in use for two minutes, so nothing was tested' }
  Say "nobody used the mouse or keyboard after $calm ms"
  $running = @(Get-Process 'slothbar*' -ErrorAction SilentlyContinue | Where-Object { $_.Name -notlike 'slothbar-cli*' })
  if (@($running | Where-Object { $_.Path -ne $Installed }).Count) { throw 'a copy of SlothBar runs that is not the installed one, so nothing was tested' }
  if ($running.Count) { $wasRunning = $true; if (-not (Quit $running[0])) { throw 'the installed copy did not quit, so nothing was tested' }; Say 'the installed copy has quit' }

  # It leaves the taskbar free, because SlothBar hides its strips beside a window that fills the screen.
  foreach ($screen in [Windows.Forms.Screen]::AllScreens) {
    $cover = New-Object Windows.Forms.Form; $cover.Text = 'SlothBar test'; $cover.FormBorderStyle = 'None'; $cover.StartPosition = 'Manual'; $cover.ShowInTaskbar = $false
    $area = $screen.WorkingArea; $cover.BackColor = [Drawing.Color]::FromArgb(0x17, 0x35, 0x2B); 
    $note = New-Object Windows.Forms.Label; $note.Text = 'SlothBar test, about one minute. Please leave the mouse and keyboard alone.'; $note.ForeColor = [Drawing.Color]::White
    $note.Font = New-Object Drawing.Font 'Segoe UI', 20; $note.Dock = 'Top'; $note.Height = 90; $note.TextAlign = 'MiddleRight'; $cover.Controls.Add($note); $cover.Show()
    $cover.SetBounds($area.X, $area.Y, $area.Width, $area.Height - 1); $covers += $cover
  }
  Pump 300

  $data = Join-Path $out 'data'; [void](New-Item -ItemType Directory $data)
  $items = @(@('cpu', 'far_left'), @('gpu', 'far_left'), @('memory', 'secondary_monitor'))
  [IO.File]::WriteAllText((Join-Path $data 'settings.toml'), "onboarded = true`n[layout]`n" + (($items | ForEach-Object { "[[layout.items]]`nmetric = `"$($_[0])`"`nplacement = `"$($_[1])`"`n" }) -join ''))
  $env:SLOTHBAR_DATA_DIR = $data; $env:SLOTHBAR_LOG = 'info,slothbar::timing=trace'
  $slothbar = Start-Process $Exe '--background' -PassThru -RedirectStandardError (Join-Path $out 'log.txt') -RedirectStandardOutput (Join-Path $out 'out.txt'); [void]$slothbar.Handle
  Remove-Item Env:SLOTHBAR_DATA_DIR, Env:SLOTHBAR_LOG
  Away; $first = WaitFor 15 { @(Strips).Count -gt 0 }; Pump 6000
  $strips = @(Strips | Sort-Object { $r = Bounds $_; ($r.R - $r.L) } -Descending)
  Say "first strip after $first ms, now $($strips.Count): $(($strips | ForEach-Object { $r = Bounds $_; "$($r.L),$($r.T) $($r.R - $r.L)x$($r.B - $r.T)" }) -join ' | ')"
  if (-not $strips.Count) { throw 'no strip appeared' }

  Used 'before pointing'
  $r = Bounds $strips[0]; [void][Win]::SetCursorPos($r.L + 22, [int](($r.T + $r.B) / 2)); Pump 1200; Away; Pump 2000
  Used 'after pointing without clicking'

  foreach ($round in 1..3) {
    $window = OpenPatiently $strips[0] "overlay $round"; if (-not $window) { continue }
    if ($round -eq 1) {
      Away; Pump 300
      if (-not (Edges $window 'overlay-1')) { $window = OpenPatiently $strips[0] 'overlay 1 again'; if (-not $window) { continue }; Away; Pump 300; [void](Edges $window 'overlay-1') }
    }
    if ($round -eq 2) {
      # The upper edge was the row that belonged to Windows. It has to resize the overlay like the others.
      $r = Bounds $window; [void][Win]::SetCursorPos([int](($r.L + $r.R) / 2), $r.T + 1); Pump 200
      if ([Win]::PointerOver($slothbar.Id)) {
        [Win]::Button($true, $swapped); Pump 60
        foreach ($step in 1..8) { [void][Win]::SetCursorPos([int](($r.L + $r.R) / 2), $r.T + 1 - 5 * $step); Pump 30 }
        [Win]::Button($false, $swapped); Pump 500; $n = Bounds $window
        Say "dragging the upper edge up by 40: top moved by $($n.T - $r.T), bottom by $($n.B - $r.B)"
      }
      Away; Pump 300; [void](Edges $window 'overlay-2-resized')
    }
    if ($round -lt 3) {
      if (InFront $window) { [Win]::Escape(); Say "Escape: closed after $(WaitFor 3 { -not (Overlay) }) ms" } else { Say 'Escape not pressed, the overlay is not in front' }
      if (Overlay) { [void][Win]::PostMessage((Overlay), 0x10, [IntPtr]0, [IntPtr]0); Pump 500 }
      Away; Pump 700
    } else {
      $r = Bounds $strips[0]; [void][Win]::SetCursorPos([int]($r.L + 22 * [Win]::GetDpiForWindow($strips[0]) / 96), [int](($r.T + $r.B) / 2)); Pump 300
      if (ClickHere) { Say "second click on the metric: closed after $(WaitFor 3 { -not (Overlay) }) ms" }
    }
  }
  $main = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $other = $strips | Where-Object { $r = Bounds $_; -not $main.Contains($r.L, $r.T) } | Select-Object -First 1
  if ($other) { Away; Pump 700; $window = OpenPatiently $other 'overlay on the second display'; if ($window) { Away; Pump 300; [void](Edges $window 'overlay-second-display'); if (InFront $window) { [Win]::Escape(); Say "Escape: closed after $(WaitFor 3 { -not (Overlay) }) ms" } } }
  else { Say 'no strip on a second display' }
  Away; Pump 3000; Used 'after the overlays'
}
catch { Say "the test stopped: $_ $($_.InvocationInfo.PositionMessage)" }
finally {
  foreach ($cover in $covers) { $cover.Close() }
  [void][Win]::SetCursorPos($pointer[0], $pointer[1])
  if ($slothbar -and -not $slothbar.HasExited) { $left = Quit $slothbar; Say "the test copy quit by itself: $left"; if (-not $left) { Stop-Process -Id $slothbar.Id } }
  if ($wasRunning) { if (-not (Get-Process slothbar -ErrorAction SilentlyContinue)) { [void](Start-Process $Installed '--background') }; Start-Sleep -Seconds 3; Say "the installed copy runs again: $([bool](Get-Process slothbar -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Installed }))" }
}
Say "`n[timing]"; Get-Content (Join-Path $out 'log.txt') -ErrorAction SilentlyContinue | Where-Object { $_ -match 'slothbar::timing|WARN|ERROR|panicked' } | Select-Object -First 80 | ForEach-Object { Say $_ }
Say 'Finished'
