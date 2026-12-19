if (-not ('W' -as [type])) { Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsHungAppWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  public struct RECT { public int L, T, R, B; }
}
"@ }
$rows = New-Object System.Collections.ArrayList
[W]::EnumWindows({ param($h, $l)
  $c = New-Object Text.StringBuilder 256; [void][W]::GetClassName($h, $c, 256)
  $t = New-Object Text.StringBuilder 512; [void][W]::GetWindowText($h, $t, 512)
  $procId = 0; [void][W]::GetWindowThreadProcessId($h, [ref]$procId)
  $hung = [W]::IsHungAppWindow($h)
  if ($c.ToString() -eq 'Ghost' -or $hung) {
    $r = New-Object W+RECT; [void][W]::GetWindowRect($h, [ref]$r)
    $p = Get-Process -Id $procId -ErrorAction SilentlyContinue
    [void]$rows.Add(('{0} class={1} hung={2} visible={3} pid={4} ({5}) rect=({6},{7},{8},{9}) title="{10}"' -f $h, $c, $hung, [W]::IsWindowVisible($h), $procId, $p.ProcessName, $r.L, $r.T, $r.R, $r.B, $t))
  }
  $true }, [IntPtr]::Zero) | Out-Null
$rows
