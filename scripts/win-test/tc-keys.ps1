# Sends navigation keys to a window chosen by title, only while that window is in front.
# tc-keys.ps1 -Title "Total Commander*" -Keys "{HOME}","{DOWN 23}"
param([string]$Title, [string[]]$Keys, [switch]$Restore)
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public class K { [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, IntPtr p);
[DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
[DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool f);
[DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h); }
"@
$p = Get-Process | Where-Object { $_.MainWindowTitle -like $Title -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $p) { throw "No window like '$Title'" }
$h = $p.MainWindowHandle
$prev = [K]::GetForegroundWindow()
$fg = $prev; $a = [K]::GetWindowThreadProcessId($fg, [IntPtr]::Zero); $b = [K]::GetCurrentThreadId()
[K]::AttachThreadInput($b, $a, $true) | Out-Null; [K]::BringWindowToTop($h) | Out-Null; [K]::SetForegroundWindow($h) | Out-Null; [K]::AttachThreadInput($b, $a, $false) | Out-Null
Start-Sleep -Milliseconds 400
foreach ($k in $Keys) {
  if ([K]::GetForegroundWindow() -ne $h) { throw "'$Title' is not in front; stopped before sending $k" }
  [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep -Milliseconds 250
}
"sent $($Keys -join ' ') to '$($p.MainWindowTitle)'"
