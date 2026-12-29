# ARC's windows on Windows, from outside, as a person sees and presses them:
# for crates/backend-arc/examples/arc_windows.rs (smoke-arc-windows.yml).
#
#   list  -ProcessId N                       a JSON line per visible window
#   shot  -ProcessId N -Kind setup|popup -Out file.png
#   shot  -Out file.png                      the whole screen
#   click -ProcessId N -Kind … -X x -Y y     the left button, in the window's own pixels
#   close -ProcessId N -Kind …               what its X does
#   icon                                     presses ARC's icon in the taskbar
param([string]$Do, [int]$ProcessId, [string]$Kind, [string]$Out, [int]$X, [int]$Y)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  public delegate bool Each(IntPtr window, IntPtr param);
  [DllImport("user32.dll")] public static extern bool EnumWindows(Each each, IntPtr param);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr window, StringBuilder text, int max);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out RECT rect);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out RECT rect);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref POINT point);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int w, int h, uint flags);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window, int what, out RECT rect, int size);
  public static List<IntPtr> Of(uint pid) {
    var found = new List<IntPtr>();
    EnumWindows((window, _) => {
      uint of; GetWindowThreadProcessId(window, out of);
      RECT r; GetClientRect(window, out r);
      if (of == pid && IsWindowVisible(window) && r.R > 50 && r.B > 50) found.Add(window);
      return true;
    }, IntPtr.Zero);
    return found;
  }
  public static string Title(IntPtr window) { var text = new StringBuilder(256); GetWindowText(window, text, 256); return text.ToString(); }
}
'@
[void][Win]::SetProcessDpiAwarenessContext([IntPtr](-4))

# Both are called ARC. The setup window is 400 wide, the popup 360 (window.rs).
function KindOf($window) {
  $client = New-Object Win+RECT; [void][Win]::GetClientRect($window, [ref]$client)
  if ($client.R * 96 / [Win]::GetDpiForWindow($window) -gt 380) { 'setup' } else { 'popup' }
}

function Find {
  $found = [Win]::Of($ProcessId) | Where-Object { (KindOf $_) -eq $Kind } | Select-Object -First 1
  if (-not $found) { Write-Output "no $Kind window"; exit 3 }
  $found
}

# How many colours a picture has: one = nothing was painted.
function Colours($bitmap) {
  $seen = @{}
  for ($x = 0; $x -lt $bitmap.Width; $x += 5) { for ($y = 0; $y -lt $bitmap.Height; $y += 5) { $seen[$bitmap.GetPixel($x, $y).ToArgb()] = 1 } }
  $seen.Count
}

function Screen($left, $top, $width, $height, $file) {
  $bitmap = New-Object System.Drawing.Bitmap $width, $height
  $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
  $graphics.CopyFromScreen($left, $top, 0, 0, $bitmap.Size)
  $bitmap.Save($file, [System.Drawing.Imaging.ImageFormat]::Png)
  "$([IO.Path]::GetFileName($file)) ${width}x$height, $(Colours $bitmap) colours"
}

function Press($x, $y) {
  [void][Win]::SetCursorPos($x - 3, $y - 2); Start-Sleep -Milliseconds 150
  [void][Win]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 250
  [Win]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80
  [Win]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}

switch ($Do) {
  'list' {
    foreach ($window in [Win]::Of($ProcessId)) {
      $client = New-Object Win+RECT; $outer = New-Object Win+RECT
      [void][Win]::GetClientRect($window, [ref]$client); [void][Win]::GetWindowRect($window, [ref]$outer)
      [ordered]@{ kind = KindOf $window; title = [Win]::Title($window); client = "$($client.R)x$($client.B)"; at = "$($outer.L),$($outer.T)"; outer = "$($outer.R - $outer.L)x$($outer.B - $outer.T)"; dpi = [Win]::GetDpiForWindow($window); front = ([Win]::GetForegroundWindow() -eq $window) } | ConvertTo-Json -Compress
    }
    "screen $([System.Windows.Forms.SystemInformation]::VirtualScreen), work area $([System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea)"
  }
  'shot' {
    if (-not $ProcessId) {
      $all = [System.Windows.Forms.SystemInformation]::VirtualScreen
      Screen $all.Left $all.Top $all.Width $all.Height $Out
      return
    }
    $window = Find
    # Above everything else, without becoming the active one.
    [void][Win]::SetWindowPos($window, [IntPtr](-1), 0, 0, 0, 0, 0x13); Start-Sleep -Milliseconds 400
    $r = New-Object Win+RECT
    if ([Win]::DwmGetWindowAttribute($window, 9, [ref]$r, 16) -ne 0) { [void][Win]::GetWindowRect($window, [ref]$r) }
    Screen $r.L $r.T ($r.R - $r.L) ($r.B - $r.T) $Out
    # The same from the window itself, should something lie above it.
    [void][Win]::GetWindowRect($window, [ref]$r)
    $bitmap = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap); $dc = $graphics.GetHdc()
    $printed = [Win]::PrintWindow($window, $dc, 2); $graphics.ReleaseHdc($dc)
    $file = $Out -replace '\.png$', '.printed.png'
    $bitmap.Save($file, [System.Drawing.Imaging.ImageFormat]::Png)
    "$([IO.Path]::GetFileName($file)) printed: $printed, $(Colours $bitmap) colours"
  }
  'click' {
    $window = Find
    $scale = [Win]::GetDpiForWindow($window) / 96
    $at = New-Object Win+POINT; $at.X = [int]($X * $scale); $at.Y = [int]($Y * $scale)
    [void][Win]::ClientToScreen($window, [ref]$at)
    Press $at.X $at.Y
    "pressed $X,$Y ($($at.X),$($at.Y) on the screen)"
  }
  'close' { [void][Win]::PostMessage((Find), 0x10, [IntPtr]::Zero, [IntPtr]::Zero); 'closed' }
  'icon' {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $all = [System.Windows.Automation.Condition]::TrueCondition
    # The taskbar, and the panel with the hidden icons.
    function Icons {
      foreach ($bar in $root.FindAll('Children', $all)) {
        if ($bar.Current.ClassName -notmatch 'Shell_TrayWnd|NotifyIconOverflow|XamlExplorerHost|TopLevelWindowForOverflow') { continue }
        foreach ($item in $bar.FindAll('Descendants', $all)) { if ($item.Current.Name) { $item } }
      }
    }
    function Centre($item) { $r = $item.Current.BoundingRectangle; Press ([int]($r.X + $r.Width / 2)) ([int]($r.Y + $r.Height / 2)) }
    $icon = Icons | Where-Object { $_.Current.Name -match '^ARC\b' } | Select-Object -First 1
    if (-not $icon) {
      $more = Icons | Where-Object { $_.Current.Name -match 'hidden icons' } | Select-Object -First 1
      if ($more) { Centre $more; Start-Sleep -Seconds 2; $icon = Icons | Where-Object { $_.Current.Name -match '^ARC\b' } | Select-Object -First 1 }
    }
    if (-not $icon) { "ARC's icon isn't in: $((Icons | ForEach-Object { $_.Current.Name }) -join ' | ')"; exit 3 }
    $r = $icon.Current.BoundingRectangle
    Centre $icon
    "pressed the icon '$($icon.Current.Name)' at $r"
  }
  default { throw "unknown: $Do" }
}
