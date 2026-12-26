# Drives the Catamaran window: drive.ps1 "KEYS:{F10}" "CLICK:x,y" "TYPE:text" "WAIT:500" "SHOT:name"
# Coordinates are relative to the window's top-left corner. $env:CATAMARAN_WINDOW picks another window.
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$Steps)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, IntPtr p);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool f);
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  public struct RECT { public int L, T, R, B; }
}
"@
[W]::SetProcessDPIAware() | Out-Null
$shots = if ($env:CATAMARAN_SHOTS) { $env:CATAMARAN_SHOTS } else { Join-Path $env:TEMP "catamaran-shots" }
New-Item -ItemType Directory -Force $shots | Out-Null
# The window to drive: the main window "Catamaran" unless $env:CATAMARAN_WINDOW gives another title
# (a -like pattern, e.g. "*README.md*" for an F3 window). Top-level windows are enumerated, since a
# process's MainWindowTitle follows whichever of its windows was active last (an open Lister).
$want = if ($env:CATAMARAN_WINDOW) { $env:CATAMARAN_WINDOW } else { "Catamaran" }
$found = New-Object System.Collections.Generic.List[IntPtr]
[W]::EnumWindows({ param($wh, $l)
  if ([W]::IsWindowVisible($wh)) {
    $sb = New-Object System.Text.StringBuilder 512; [W]::GetWindowText($wh, $sb, 512) | Out-Null
    if ($sb.ToString() -like $want) { $found.Add($wh) }
  }
  $true }, [IntPtr]::Zero) | Out-Null
if ($found.Count -eq 0) { throw "No window titled '$want' found" }
if ($found.Count -gt 1) { throw "$($found.Count) windows titled '$want': give a narrower CATAMARAN_WINDOW" }
$h = $found[0]
function Front {
  $fg = [W]::GetForegroundWindow()
  if ($fg -eq $h) { return }
  $a = [W]::GetWindowThreadProcessId($fg, [IntPtr]::Zero); $b = [W]::GetCurrentThreadId()
  [W]::AttachThreadInput($b, $a, $true) | Out-Null
  [W]::ShowWindow($h, 9) | Out-Null; [W]::BringWindowToTop($h) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null
  [W]::AttachThreadInput($b, $a, $false) | Out-Null
  Start-Sleep -Milliseconds 250
  if ([W]::GetForegroundWindow() -ne $h) { throw "Couldn't bring Catamaran to the front" }
}
$r = New-Object W+RECT
foreach ($s in $Steps) {
  $kind, $arg = $s -split ":", 2
  [W]::GetWindowRect($h, [ref]$r) | Out-Null
  switch ($kind) {
    "KEYS" { Front; [System.Windows.Forms.SendKeys]::SendWait($arg); Start-Sleep -Milliseconds 200 }
    "TYPE" { Front; $t = $arg -replace '([+^%~(){}\[\]])', '{$1}'; [System.Windows.Forms.SendKeys]::SendWait($t); Start-Sleep -Milliseconds 150 }
    "CLICK" { Front; $x, $y = $arg -split ","; [W]::SetCursorPos($r.L + [int]$x, $r.T + [int]$y) | Out-Null; Start-Sleep -Milliseconds 60
              [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 200 }
    "WAIT" { Start-Sleep -Milliseconds ([int]$arg) }
    "ALTTAP" { Front; [W]::keybd_event(0x12, 0x38, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [W]::keybd_event(0x12, 0x38, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 200 }
    "SHOT" { Front; Start-Sleep -Milliseconds 150
             $w = $r.R - $r.L; $hh = $r.B - $r.T
             $bmp = New-Object System.Drawing.Bitmap $w, $hh; $g = [System.Drawing.Graphics]::FromImage($bmp)
             # PrintWindow with PW_RENDERFULLCONTENT: the window's own pixels, even if another window overlaps it.
             $hdc = $g.GetHdc(); [W]::PrintWindow($h, $hdc, 2) | Out-Null; $g.ReleaseHdc($hdc); $bmp.Save("$shots\$arg.png"); $g.Dispose(); $bmp.Dispose()
             "shot $shots\$arg.png ($w x $hh)" }
  }
}
