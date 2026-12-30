$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class W {
  public delegate bool Each(IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr w, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr w, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref POINT p);
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr w, int a, out RECT r, int size);
  public static IntPtr Find(string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((w, l) => { var s = new StringBuilder(200); GetWindowText(w, s, 200); if (s.ToString() == title && IsWindowVisible(w)) found = w; return true; }, IntPtr.Zero);
    return found;
  }
}
'@
[void][W]::SetProcessDpiAwarenessContext([IntPtr]::new(-4))
"Windows $([Environment]::OSVersion.Version)"
$back = New-Object Windows.Forms.Form
$back.FormBorderStyle = 'None'; $back.WindowState = 'Maximized'; $back.BackColor = [Drawing.Color]::FromArgb(0x17, 0x35, 0x2B); $back.Show()
$demo = Start-Process target/release/examples/overlays.exe 'dark', 'cpu', 'still' -PassThru
foreach ($i in 1..80) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 100 }
$window = [W]::Find('SlothBar CPU')
if ($window -eq [IntPtr]::Zero) { throw 'no overlay' }
$r = New-Object W+RECT; [void][W]::GetWindowRect($window, [ref]$r)
$c = New-Object W+RECT; [void][W]::GetClientRect($window, [ref]$c)
$p = New-Object W+POINT; [void][W]::ClientToScreen($window, [ref]$p)
$f = New-Object W+RECT; [void][W]::DwmGetWindowAttribute($window, 9, [ref]$f, 16)
"window $($r.L),$($r.T) to $($r.R),$($r.B), content at $($p.X),$($p.Y) size $($c.R)x$($c.B), frame $($f.L),$($f.T) to $($f.R),$($f.B)"
$width = $r.R - $r.L + 20; $height = $r.B - $r.T + 20
$picture = New-Object Drawing.Bitmap $width, $height
$graphics = [Drawing.Graphics]::FromImage($picture)
$graphics.CopyFromScreen($r.L - 10, $r.T - 10, 0, 0, $picture.Size)
function Rows($name, $xs, $ys) {
  $name
  foreach ($y in $ys) { "{0,4}: {1}" -f ($y - 10), (($xs | ForEach-Object { $picture.GetPixel($_, $y).ToArgb().ToString('x8').Substring(2) }) -join ' ') }
}
Rows 'top, at the middle and above the X' (@(200) + (($width - 44)..($width - 6))) (6..16)
Rows 'bottom, at the left' (6..22) (($height - 17)..($height - 6))
$red = 0
foreach ($y in 0..($height - 1)) { foreach ($x in 0..($width - 1)) { $q = $picture.GetPixel($x, $y); if ($q.R -gt 150 -and $q.G -lt 100 -and $q.B -lt 100) { $red++ } } }
"red pixels: $red"
$memory = New-Object IO.MemoryStream; $picture.Save($memory, [Drawing.Imaging.ImageFormat]::Png)
"PICTURE $([Convert]::ToBase64String($memory.ToArray()))"
Stop-Process $demo; $back.Close()
