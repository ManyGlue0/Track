# Dot-sourced by the input scripts: brings Track Dev forward and stops the
# calling script unless Track Dev really is the foreground window, so keys,
# clicks and wheel never land in another app (or the installed Track).
param([IntPtr]$Handle)
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Guard {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
}
"@
if ($Handle -eq [IntPtr]::Zero) { Write-Output "Track Dev window not found; nothing sent"; exit 1 }
if ([Guard]::GetForegroundWindow() -ne $Handle) {
  # An Alt tap lets this process move the foreground.
  if ($env:TRACK_ALT) { [Guard]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero); [Guard]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero) }
  [Guard]::SetForegroundWindow($Handle) | Out-Null
  Start-Sleep -Milliseconds 250
}
if ([Guard]::GetForegroundWindow() -ne $Handle) { Write-Output "Track Dev is not in front; nothing sent"; exit 1 }
