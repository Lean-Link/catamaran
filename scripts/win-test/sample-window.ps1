# Captures a window by title (PrintWindow, no input sent) and prints the colour at named points.
# sample-window.ps1 -Title "Total Commander*" -Out tc.png -Points "menubar=60,52" "pathActive=200,128" ...
param([string]$Title, [string]$Out, [string[]]$Points)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class C {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
  public struct RECT { public int L, T, R, B; }
}
"@
[C]::SetProcessDPIAware() | Out-Null
$p = Get-Process | Where-Object { $_.MainWindowTitle -like $Title -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $p) { throw "No window like '$Title'" }
$r = New-Object C+RECT; [C]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
$bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
$g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc(); [C]::PrintWindow($p.MainWindowHandle, $hdc, 2) | Out-Null; $g.ReleaseHdc($hdc); $g.Dispose()
if ($Out) { $bmp.Save($Out) }
"window $($bmp.Width)x$($bmp.Height)"
foreach ($pt in $Points) {
  $name, $xy = $pt -split "=", 2; $x, $y = $xy -split ","
  $c = $bmp.GetPixel([int]$x, [int]$y)
  "{0,-14} ({1},{2}) #{3:x2}{4:x2}{5:x2}" -f $name, $x, $y, $c.R, $c.G, $c.B
}
$bmp.Dispose()
